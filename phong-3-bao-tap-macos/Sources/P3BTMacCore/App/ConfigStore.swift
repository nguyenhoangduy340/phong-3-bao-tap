import Foundation

public enum HkKind: String, Codable, Equatable {
    case cs
    case im
}

public struct CustomHotkey: Codable, Equatable {
    public var kind: HkKind
    public var id: Int32
    public var vk: UInt32
    public var mods: UInt32

    public init(kind: HkKind, id: Int32, vk: UInt32, mods: UInt32) {
        self.kind = kind
        self.id = id
        self.vk = vk
        self.mods = mods
    }
}

public final class HotkeySettingsStore {
    private let lock = NSLock()
    public var toggleVk: UInt32 = 0
    public var toggleMods: UInt32 = 0
    public var custom: [CustomHotkey] = []
    public var isCapturing: Bool = false

    public init() {}

    public func snapshot() -> (toggleVk: UInt32, toggleMods: UInt32, custom: [CustomHotkey]) {
        lock.lock()
        defer { lock.unlock() }
        return (toggleVk, toggleMods, custom)
    }

    public func trySnapshot() -> (toggleVk: UInt32, toggleMods: UInt32, custom: [CustomHotkey], isCapturing: Bool)? {
        guard lock.try() else { return nil }
        defer { lock.unlock() }
        return (toggleVk, toggleMods, custom, isCapturing)
    }

    public func setToggle(vk: UInt32, mods: UInt32) {
        lock.lock()
        defer { lock.unlock() }
        toggleVk = vk
        toggleMods = mods
    }

    public func setCapturing(_ capturing: Bool) {
        lock.lock()
        defer { lock.unlock() }
        isCapturing = capturing
    }

    @discardableResult
    public func addCustom(kind: HkKind, id: Int32) -> Bool {
        lock.lock()
        defer { lock.unlock() }
        if custom.contains(where: { $0.kind == kind && $0.id == id }) {
            return false
        }
        custom.append(CustomHotkey(kind: kind, id: id, vk: 0, mods: 0))
        return true
    }

    public func updateCustom(at index: Int, vk: UInt32, mods: UInt32) {
        lock.lock()
        defer { lock.unlock() }
        guard custom.indices.contains(index) else { return }
        custom[index].vk = vk
        custom[index].mods = mods
    }

    public func removeCustom(at index: Int) {
        lock.lock()
        defer { lock.unlock() }
        guard custom.indices.contains(index) else { return }
        custom.remove(at: index)
    }

    public func replaceAll(toggleVk: UInt32, toggleMods: UInt32, custom: [CustomHotkey]) {
        lock.lock()
        defer { lock.unlock() }
        self.toggleVk = toggleVk
        self.toggleMods = toggleMods
        self.custom = custom
    }
}

private struct CustomHotkeyEntryDisk: Codable {
    var k: String
    var id: Int32
    var vk: UInt32
    var mods: UInt32

    enum CodingKeys: String, CodingKey {
        case k, id, cs, vk, mods
    }

    init(k: String, id: Int32, vk: UInt32, mods: UInt32) {
        self.k = k
        self.id = id
        self.vk = vk
        self.mods = mods
    }

    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.k = (try? c.decode(String.self, forKey: .k)) ?? "cs"
        if let decodedId = try? c.decode(Int32.self, forKey: .id) {
            self.id = decodedId
        } else {
            self.id = (try? c.decode(Int32.self, forKey: .cs)) ?? 0
        }
        self.vk = (try? c.decode(UInt32.self, forKey: .vk)) ?? 0
        self.mods = (try? c.decode(UInt32.self, forKey: .mods)) ?? 0
    }

    func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(k, forKey: .k)
        try c.encode(id, forKey: .id)
        try c.encode(vk, forKey: .vk)
        try c.encode(mods, forKey: .mods)
    }
}

private struct LegacyMacroDisk: Decodable {
    var key: String = ""
    var value: String = ""
}

private struct ConfigFileDisk: Codable {
    var input_method: Int32 = 1
    var output_charset: Int32 = 1
    var viet_mode: Bool = true
    var spell_check: Bool = true
    var free_marking: Bool = true
    var modern_style: Bool = true
    var macro_enabled: Bool = false
    var toggle_vk: UInt32 = 0
    var toggle_mods: UInt32 = 0
    var custom_hotkeys: [CustomHotkeyEntryDisk] = []
    var cs_hotkeys: [CustomHotkeyEntryDisk]?
    var blacklist: [String] = []

    enum CodingKeys: String, CodingKey {
        case input_method, output_charset, viet_mode, spell_check, free_marking
        case modern_style, macro_enabled, toggle_vk, toggle_mods
        case custom_hotkeys, cs_hotkeys, blacklist
    }

    init() {}

    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        input_method = (try? c.decode(Int32.self, forKey: .input_method)) ?? 1
        output_charset = (try? c.decode(Int32.self, forKey: .output_charset)) ?? 1
        viet_mode = (try? c.decode(Bool.self, forKey: .viet_mode)) ?? true
        spell_check = (try? c.decode(Bool.self, forKey: .spell_check)) ?? true
        free_marking = (try? c.decode(Bool.self, forKey: .free_marking)) ?? true
        modern_style = (try? c.decode(Bool.self, forKey: .modern_style)) ?? true
        macro_enabled = (try? c.decode(Bool.self, forKey: .macro_enabled)) ?? false
        toggle_vk = (try? c.decode(UInt32.self, forKey: .toggle_vk)) ?? 0
        toggle_mods = (try? c.decode(UInt32.self, forKey: .toggle_mods)) ?? 0
        custom_hotkeys = (try? c.decode([CustomHotkeyEntryDisk].self, forKey: .custom_hotkeys)) ?? []
        cs_hotkeys = try? c.decode([CustomHotkeyEntryDisk].self, forKey: .cs_hotkeys)
        blacklist = (try? c.decode([String].self, forKey: .blacklist)) ?? []
    }

    func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(input_method, forKey: .input_method)
        try c.encode(output_charset, forKey: .output_charset)
        try c.encode(viet_mode, forKey: .viet_mode)
        try c.encode(spell_check, forKey: .spell_check)
        try c.encode(free_marking, forKey: .free_marking)
        try c.encode(modern_style, forKey: .modern_style)
        try c.encode(macro_enabled, forKey: .macro_enabled)
        try c.encode(toggle_vk, forKey: .toggle_vk)
        try c.encode(toggle_mods, forKey: .toggle_mods)
        try c.encode(custom_hotkeys, forKey: .custom_hotkeys)
        try c.encode(blacklist, forKey: .blacklist)
    }
}

public final class ConfigStore {
    public let configDir: URL
    private let engine: EngineBridge
    private let hotkeys: HotkeySettingsStore
    private let blacklist: BlacklistStore
    private let saveQueue = DispatchQueue(label: "io.github.phong3baotap.configsave", qos: .utility)
    private var pendingSaveWork: DispatchWorkItem?
    private let pendingLock = NSLock()
    private var hasLoaded: Bool = false

    public static func defaultConfigDir() -> URL {
        let appSupport = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask).first
            ?? URL(fileURLWithPath: NSHomeDirectory()).appendingPathComponent("Library/Application Support", isDirectory: true)
        return appSupport.appendingPathComponent("phong-3-bao-tap", isDirectory: true)
    }

    public init(
        configDir: URL = ConfigStore.defaultConfigDir(),
        engine: EngineBridge,
        hotkeys: HotkeySettingsStore,
        blacklist: BlacklistStore
    ) {
        self.configDir = configDir
        self.engine = engine
        self.hotkeys = hotkeys
        self.blacklist = blacklist
    }

    public var configFileURL: URL { configDir.appendingPathComponent("config.json") }
    public var corruptConfigBackupURL: URL { configDir.appendingPathComponent("config.json.corrupt") }
    public var macrosFileURL: URL { configDir.appendingPathComponent("macros.txt") }
    public var macrosBackupURL: URL { configDir.appendingPathComponent("macros.txt.bak") }

    public func load() {
        var needsRewrite = false

        if let data = try? Data(contentsOf: configFileURL) {
            if let rawObj = (try? JSONSerialization.jsonObject(with: data)) as? [String: Any] {
                let hasLegacyMacros = rawObj["macros"] != nil
                let hasLegacyAdmin = rawObj["run_as_admin"] != nil
                if hasLegacyMacros || hasLegacyAdmin {
                    let bakURL = configDir.appendingPathComponent("config.json.bak")
                    let bakOk = FileManager.default.fileExists(atPath: bakURL.path)
                        || (try? Self.writeAtomic(to: bakURL, data: data)) != nil
                    var migrateOk = true
                    if hasLegacyMacros && !FileManager.default.fileExists(atPath: macrosFileURL.path),
                       let rawMacros = rawObj["macros"] {
                        migrateOk = migrateLegacyMacros(rawMacros)
                    }
                    if bakOk && migrateOk {
                        needsRewrite = true
                    }
                }

                let hasCustomHk = rawObj["custom_hotkeys"] != nil
                let hasCsHk = rawObj["cs_hotkeys"] != nil
                if let cfg = try? JSONDecoder().decode(ConfigFileDisk.self, from: data) {
                    if applyConfig(cfg, applyCustomHotkeys: hasCustomHk || hasCsHk) {
                        needsRewrite = true
                    }
                }
            } else if !data.isEmpty {
                try? Self.writeAtomic(to: corruptConfigBackupURL, data: data)
            }
        }

        if let macroBytes = try? Data(contentsOf: macrosFileURL), !macroBytes.isEmpty {
            _ = engine.importEvkey(bytes: macroBytes, commit: true)
        }

        pendingLock.lock()
        hasLoaded = true
        pendingLock.unlock()

        if needsRewrite {
            saveNow()
        }
    }

    public func saveDebounced() {
        pendingLock.lock()
        guard hasLoaded else {
            pendingLock.unlock()
            return
        }
        pendingSaveWork?.cancel()
        let work = DispatchWorkItem { [weak self] in
            self?.saveNow()
        }
        pendingSaveWork = work
        pendingLock.unlock()
        saveQueue.asyncAfter(deadline: .now() + .milliseconds(200), execute: work)
    }

    public func saveNow() {
        pendingLock.lock()
        let loaded = hasLoaded
        pendingLock.unlock()
        guard loaded else { return }

        let snap = engine.snapshot()
        let hk = hotkeys.snapshot()
        var cfg = ConfigFileDisk()
        cfg.input_method = snap.inputMethod
        cfg.output_charset = snap.outputCharset
        cfg.viet_mode = snap.vietMode
        cfg.spell_check = snap.spellCheck
        cfg.free_marking = snap.freeMarking
        cfg.modern_style = snap.modernStyle
        cfg.macro_enabled = snap.macroEnabled
        cfg.toggle_vk = hk.toggleVk
        cfg.toggle_mods = hk.toggleMods
        cfg.custom_hotkeys = hk.custom.map {
            CustomHotkeyEntryDisk(k: $0.kind.rawValue, id: $0.id, vk: $0.vk, mods: $0.mods)
        }
        cfg.blacklist = blacklist.allItems()

        let encoder = JSONEncoder()
        encoder.outputFormatting = [.prettyPrinted, .sortedKeys]
        if let encoded = try? encoder.encode(cfg),
           var str = String(data: encoded, encoding: .utf8) {
            str.append("\n")
            try? Self.writeAtomic(to: configFileURL, data: Data(str.utf8))
        }
    }

    public func backupMacrosIfExists() throws {
        guard FileManager.default.fileExists(atPath: macrosFileURL.path) else { return }
        let data = try Data(contentsOf: macrosFileURL)
        try Self.writeAtomic(to: macrosBackupURL, data: data)
    }

    public func saveMacros() throws {
        let evkey = engine.exportEvkey(withHeader: true)
        try Self.writeAtomic(to: macrosFileURL, data: Data(evkey.utf8))
    }

    private func migrateLegacyMacros(_ raw: Any) -> Bool {
        var entries: [LegacyMacroDisk] = []
        if let arr = raw as? [[String: Any]],
           let data = try? JSONSerialization.data(withJSONObject: arr) {
            entries = (try? JSONDecoder().decode([LegacyMacroDisk].self, from: data)) ?? []
        } else if let str = raw as? String, let data = str.data(using: .utf8) {
            entries = (try? JSONDecoder().decode([LegacyMacroDisk].self, from: data)) ?? []
        }
        guard !entries.isEmpty else { return true }
        let temp = EngineBridge()
        for entry in entries {
            _ = temp.addMacroValidated(key: entry.key, value: entry.value)
        }
        if temp.macroCount() > 0 {
            let text = temp.exportEvkey(withHeader: true)
            return (try? Self.writeAtomic(to: macrosFileURL, data: Data(text.utf8))) != nil
        }
        return true
    }

    private func applyConfig(_ cfg: ConfigFileDisk, applyCustomHotkeys: Bool) -> Bool {
        var healed = false
        let normalizedIm = engine.setInputMethod(cfg.input_method)
        if normalizedIm != cfg.input_method {
            healed = true
        }
        engine.setOutputCharset(cfg.output_charset)
        engine.setVietMode(cfg.viet_mode)
        engine.setOptions(
            spellCheck: cfg.spell_check,
            freeMarking: cfg.free_marking,
            modernStyle: cfg.modern_style,
            macroEnabled: cfg.macro_enabled
        )

        var customList = hotkeys.snapshot().custom
        if applyCustomHotkeys {
            let source = !cfg.custom_hotkeys.isEmpty ? cfg.custom_hotkeys : (cfg.cs_hotkeys ?? [])
            customList.removeAll()
            for item in source {
                if item.k == "im" {
                    if CharsetCatalog.imName(item.id) == nil {
                        healed = true
                        continue
                    }
                    customList.append(CustomHotkey(kind: .im, id: item.id, vk: item.vk, mods: item.mods))
                } else {
                    customList.append(CustomHotkey(kind: .cs, id: item.id, vk: item.vk, mods: item.mods))
                }
            }
        }
        hotkeys.replaceAll(toggleVk: cfg.toggle_vk, toggleMods: cfg.toggle_mods, custom: customList)
        blacklist.replaceAll(cfg.blacklist.filter { !$0.isEmpty })
        return healed
    }

    public static func writeAtomic(to url: URL, data: Data) throws {
        let dir = url.deletingLastPathComponent()
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        let tmp = dir.appendingPathComponent(".\(url.lastPathComponent).\(ProcessInfo.processInfo.processIdentifier).\(UUID().uuidString).tmp")
        do {
            try data.write(to: tmp)
            if let fh = try? FileHandle(forWritingTo: tmp) {
                try? fh.synchronize()
                try? fh.close()
            }
            if FileManager.default.fileExists(atPath: url.path) {
                _ = try FileManager.default.replaceItemAt(url, withItemAt: tmp)
            } else {
                try FileManager.default.moveItem(at: tmp, to: url)
            }
        } catch {
            try? FileManager.default.removeItem(at: tmp)
            throw error
        }
    }
}
