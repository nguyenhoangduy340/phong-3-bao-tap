import ApplicationServices
import Carbon.HIToolbox
import CoreGraphics
import Foundation

public protocol EventTapDelegate: AnyObject {
    func eventTapDidToggleVietMode(_ vietMode: Bool)
    func eventTapDidSwitchCharset(_ charsetId: Int32, name: String)
    func eventTapDidSwitchInputMethod(_ imId: Int32, name: String)
    func isMacroEditorFocused() -> Bool
}

public final class EventTapManager {
    private let engine: EngineBridge
    private let configStore: ConfigStore
    private let hotkeys: HotkeySettingsStore
    private let appClassifier: AppClassifier
    private let hotkeyMatcher = HotkeyMatcher()
    private let injector = TextInjector()

    private var eventTap: CFMachPort?
    private var runLoopSource: CFRunLoopSource?
    private var blockedKeyCodes: Set<CGKeyCode> = []
    private var lastKeyTimestampMs: UInt64 = 0

    public weak var delegate: EventTapDelegate?

    public init(
        engine: EngineBridge,
        configStore: ConfigStore,
        hotkeys: HotkeySettingsStore,
        appClassifier: AppClassifier
    ) {
        self.engine = engine
        self.configStore = configStore
        self.hotkeys = hotkeys
        self.appClassifier = appClassifier
    }

    deinit {
        uninstall()
    }

    public var isInstalled: Bool {
        eventTap != nil
    }

    @discardableResult
    public func installIfTrusted() -> Bool {
        guard AXIsProcessTrusted() else { return false }
        if let tap = eventTap {
            CGEvent.tapEnable(tap: tap, enable: true)
            return true
        }

        let mask: CGEventMask =
            (1 << CGEventType.keyDown.rawValue)
            | (1 << CGEventType.keyUp.rawValue)
            | (1 << CGEventType.flagsChanged.rawValue)
            | (1 << CGEventType.leftMouseDown.rawValue)
            | (1 << CGEventType.rightMouseDown.rawValue)
            | (1 << CGEventType.otherMouseDown.rawValue)

        let userInfo = Unmanaged.passUnretained(self).toOpaque()
        guard let tap = CGEvent.tapCreate(
            tap: .cgSessionEventTap,
            place: .headInsertEventTap,
            options: .defaultTap,
            eventsOfInterest: mask,
            callback: { proxy, type, event, refcon -> Unmanaged<CGEvent>? in
                guard let refcon else { return Unmanaged.passUnretained(event) }
                let manager = Unmanaged<EventTapManager>.fromOpaque(refcon).takeUnretainedValue()
                return manager.handleEvent(proxy: proxy, type: type, event: event)
            },
            userInfo: userInfo
        ) else {
            return false
        }

        let source = CFMachPortCreateRunLoopSource(kCFAllocatorDefault, tap, 0)
        CFRunLoopAddSource(CFRunLoopGetMain(), source, .commonModes)
        CGEvent.tapEnable(tap: tap, enable: true)

        self.eventTap = tap
        self.runLoopSource = source
        return true
    }

    public func uninstall() {
        if let source = runLoopSource {
            CFRunLoopRemoveSource(CFRunLoopGetMain(), source, .commonModes)
            runLoopSource = nil
        }
        if let tap = eventTap {
            CGEvent.tapEnable(tap: tap, enable: false)
            CFMachPortInvalidate(tap)
            eventTap = nil
        }
        blockedKeyCodes.removeAll()
    }

    private func currentTimeMs() -> UInt64 {
        DispatchTime.now().uptimeNanoseconds / 1_000_000
    }

    private func blockKey(_ keyCode: CGKeyCode) -> Unmanaged<CGEvent>? {
        blockedKeyCodes.insert(keyCode)
        return nil
    }

    private func handleEvent(
        proxy _: CGEventTapProxy,
        type: CGEventType,
        event: CGEvent
    ) -> Unmanaged<CGEvent>? {
        if type == .tapDisabledByTimeout || type == .tapDisabledByUserInput {
            if let tap = eventTap {
                CGEvent.tapEnable(tap: tap, enable: true)
            }
            return Unmanaged.passUnretained(event)
        }

        if event.getIntegerValueField(.eventSourceUserData) == AppConstants.injectedEventTag
            || injector.isSending {
            return Unmanaged.passUnretained(event)
        }

        // Security: never process or buffer password/secure input fields.
        if IsSecureEventInputEnabled() {
            return Unmanaged.passUnretained(event)
        }

        if type == .leftMouseDown || type == .rightMouseDown || type == .otherMouseDown {
            hotkeyMatcher.resetPending()
            engine.tryReset()
            return Unmanaged.passUnretained(event)
        }

        let quirks = appClassifier.currentQuirks()
        if quirks.isVmOrRdp {
            return Unmanaged.passUnretained(event)
        }

        guard let hkSnap = hotkeys.trySnapshot() else {
            return Unmanaged.passUnretained(event)
        }
        if hkSnap.isCapturing {
            hotkeyMatcher.resetPending()
            return Unmanaged.passUnretained(event)
        }

        let mods = KeyCodeMap.modsFromCGFlags(event.flags)

        if type == .flagsChanged {
            let action = hotkeyMatcher.handleFlagsChanged(
                mods: mods,
                toggleVk: hkSnap.toggleVk,
                toggleMods: hkSnap.toggleMods
            )
            if action == .toggleVietMode {
                executeHotkeyAction(action)
            } else if action == .suppressMacro {
                engine.trySuppressMacro()
            }
            return Unmanaged.passUnretained(event)
        }

        let keyCode = CGKeyCode(event.getIntegerValueField(.keyboardEventKeycode))

        if type == .keyUp {
            if blockedKeyCodes.remove(keyCode) != nil {
                return nil
            }
            return Unmanaged.passUnretained(event)
        }

        guard type == .keyDown else {
            return Unmanaged.passUnretained(event)
        }

        let canonicalVk = KeyCodeMap.canonicalVk(fromMacKeyCode: UInt16(keyCode))
        let hkAction = hotkeyMatcher.handleKeyDown(
            canonicalVk: canonicalVk,
            mods: mods,
            toggleVk: hkSnap.toggleVk,
            toggleMods: hkSnap.toggleMods,
            custom: hkSnap.custom
        )
        if hkAction != .none {
            executeHotkeyAction(hkAction)
            return blockKey(keyCode)
        }

        let macroEditorActive = quirks.isSelf && (delegate?.isMacroEditorFocused() ?? false)
        if quirks.isSelf && !macroEditorActive {
            return Unmanaged.passUnretained(event)
        }
        if quirks.isBlacklisted {
            return Unmanaged.passUnretained(event)
        }

        let nowMs = currentTimeMs()
        if lastKeyTimestampMs > 0 && nowMs &- lastKeyTimestampMs > 5000 {
            engine.tryReset()
        }
        lastKeyTimestampMs = nowMs

        let hasCtrl = (mods & 2) != 0
        let hasOpt = (mods & 1) != 0
        let hasShift = (mods & 4) != 0
        let hasCmd = (mods & 8) != 0
        let justToggled = hotkeyMatcher.consumeJustToggled()

        if hasOpt || hasCmd || (hasCtrl && !justToggled) {
            engine.tryReset()
            return Unmanaged.passUnretained(event)
        }

        if keyCode == KeyCodeMap.macEscapeKeyCode {
            engine.tryReset()
            return Unmanaged.passUnretained(event)
        }

        guard let engSnap = engine.trySnapshot() else {
            return Unmanaged.passUnretained(event)
        }
        let effectiveMacroEnabled = engSnap.macroEnabled && !macroEditorActive
        let effectiveCharset: Int32 = macroEditorActive ? 0 : engSnap.outputCharset

        if keyCode == KeyCodeMap.macReturnKeyCode
            || keyCode == KeyCodeMap.macKeypadEnterKeyCode
            || keyCode == KeyCodeMap.macTabKeyCode {
            let triggerCode: UInt32 = (keyCode == KeyCodeMap.macTabKeyCode) ? 0x09 : 0x0D
            if engSnap.vietMode && effectiveMacroEnabled && !hasShift && (engine.tryMacroCount() ?? 0) > 0 {
                let res = engine.tryProcess(ascii: triggerCode)
                if res.locked && res.processed && (res.backspaces > 0 || !res.bytes.isEmpty) {
                    let (backs, payload) = engine.prepareOutput(res, charsetId: effectiveCharset)
                    let isUtf8 = effectiveCharset == 0 || effectiveCharset == 1
                    injector.sendOutput(backspaces: backs, payload: payload, isUtf8: isUtf8, quirks: quirks)
                    injector.sendKey(macKeyCode: keyCode)
                    return blockKey(keyCode)
                }
            } else {
                engine.tryReset()
            }
            return Unmanaged.passUnretained(event)
        }

        if keyCode == KeyCodeMap.macSpaceKeyCode {
            if engSnap.vietMode && effectiveMacroEnabled && (engine.tryMacroCount() ?? 0) > 0 {
                let res = engine.tryProcess(ascii: 0x20)
                if res.locked && res.processed && (res.backspaces > 0 || !res.bytes.isEmpty) {
                    let (backs, payload) = engine.prepareOutput(res, charsetId: effectiveCharset)
                    let isUtf8 = effectiveCharset == 0 || effectiveCharset == 1
                    injector.sendOutput(backspaces: backs, payload: payload, isUtf8: isUtf8, quirks: quirks)
                    return blockKey(keyCode)
                }
            } else {
                engine.trySoftReset()
            }
            return Unmanaged.passUnretained(event)
        }

        if keyCode == KeyCodeMap.macDeleteKeyCode {
            let res = engine.tryBackspace()
            if res.locked && res.processed && res.backspaces > 1 {
                let (backs, payload) = engine.prepareOutput(res, charsetId: effectiveCharset)
                let isUtf8 = effectiveCharset == 0 || effectiveCharset == 1
                injector.sendOutput(backspaces: backs, payload: payload, isUtf8: isUtf8, quirks: quirks)
                return blockKey(keyCode)
            }
            return Unmanaged.passUnretained(event)
        }

        guard let ascii = KeyCodeMap.extractPrintableAscii(from: event) else {
            engine.tryReset()
            return Unmanaged.passUnretained(event)
        }

        let res = engine.tryProcess(ascii: ascii)
        guard res.locked && res.processed else {
            return Unmanaged.passUnretained(event)
        }

        // Windows parity (hook.rs): only swallow the original key when we actually inject output.
        guard res.backspaces > 0 || !res.bytes.isEmpty else {
            return Unmanaged.passUnretained(event)
        }
        let (backs, payload) = engine.prepareOutput(res, charsetId: effectiveCharset)
        let isUtf8 = effectiveCharset == 0 || effectiveCharset == 1
        injector.sendOutput(backspaces: backs, payload: payload, isUtf8: isUtf8, quirks: quirks)
        return blockKey(keyCode)
    }

    private func executeHotkeyAction(_ action: HotkeyAction) {
        switch action {
        case .none:
            break
        case .toggleVietMode:
            let vm = engine.toggleVietMode()
            configStore.saveDebounced()
            DispatchQueue.main.async { [weak self] in
                self?.delegate?.eventTapDidToggleVietMode(vm)
            }
        case .switchCharset(let id):
            engine.setOutputCharset(id)
            configStore.saveDebounced()
            let name = CharsetCatalog.tryCsName(id) ?? "?"
            DispatchQueue.main.async { [weak self] in
                self?.delegate?.eventTapDidSwitchCharset(id, name: name)
            }
        case .switchInputMethod(let id):
            let normalized = engine.setInputMethod(id)
            configStore.saveDebounced()
            let name = CharsetCatalog.imName(normalized) ?? "?"
            DispatchQueue.main.async { [weak self] in
                self?.delegate?.eventTapDidSwitchInputMethod(normalized, name: name)
            }
        }
    }
}
