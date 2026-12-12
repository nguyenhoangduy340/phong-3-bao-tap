import CP3btEngine
import Foundation

public enum AppConstants {
    public static let version = "1.0.3"
    public static let maxEvkeyImportBytes = 4 * 1024 * 1024
    public static let injectedEventTag: Int64 = 0x5033_4254 // "P3BT"
}

public enum CharsetCatalog {
    public static let ids: [Int32] = [0, 1, 2, 3, 5, 10, 20, 21, 22, 25, 40, 43]
    public static let names: [String] = [
        "Unicode", "UTF-8", "NCR Decimal", "NCR Hex", "CP-1258",
        "VIQR", "TCVN3 (ABC)", "VPS", "VISCII", "VNU", "VNI Windows", "VNI Mac",
    ]
    public static let menuNames: [String] = [
        "Unicode", "UTF-8", "NCR Decimal", "NCR Hex", "Windows CP-1258",
        "VIQR", "TCVN3 (ABC)", "VPS", "VISCII", "VNU", "VNI Windows", "VNI Mac",
    ]
    public static let imNames: [String] = ["Telex", "Simple Telex", "VNI"]

    public static func tryCsName(_ id: Int32) -> String? {
        guard let idx = ids.firstIndex(of: id) else { return nil }
        return names[idx]
    }

    public static func csIndex(_ id: Int32) -> Int {
        ids.firstIndex(of: id) ?? 1
    }

    public static func csValue(_ index: Int) -> Int32 {
        guard ids.indices.contains(index) else { return 1 }
        return ids[index]
    }

    public static func imName(_ id: Int32) -> String? {
        let idx = Int(id)
        guard imNames.indices.contains(idx) else { return nil }
        return imNames[idx]
    }

    public static func normalizeInputMethod(_ id: Int32) -> Int32 {
        (0...2).contains(id) ? id : 1
    }
}

public struct MacroItem: Codable, Equatable {
    public let key: String
    public let value: String

    public init(key: String, value: String) {
        self.key = key
        self.value = value
    }
}

public struct EvkeyImportSummary: Equatable {
    public let imported: Int
    public let overwrittenDuplicates: Int
    public let skippedMalformed: Int
    public let skippedInvalidKey: Int
    public let droppedCapacityLimit: Int
    public let droppedKeyTooLong: Int

    init(_ raw: P3btEvkeyImportStats) {
        self.imported = Int(raw.imported)
        self.overwrittenDuplicates = Int(raw.overwritten_duplicates)
        self.skippedMalformed = Int(raw.skipped_malformed)
        self.skippedInvalidKey = Int(raw.skipped_invalid_key)
        self.droppedCapacityLimit = Int(raw.dropped_capacity_limit)
        self.droppedKeyTooLong = Int(raw.dropped_key_too_long)
    }
}

public struct ProcessOutput: Equatable {
    public let locked: Bool
    public let processed: Bool
    public let backspaces: Int
    public let backspacesBytes: Int
    public let bytes: [UInt8]
}

public struct EngineSnapshot: Equatable {
    public var inputMethod: Int32
    public var outputCharset: Int32
    public var vietMode: Bool
    public var spellCheck: Bool
    public var freeMarking: Bool
    public var modernStyle: Bool
    public var macroEnabled: Bool
}

public final class EngineBridge {
    private let lock = NSLock()
    private var handle: OpaquePointer?
    private var outBuffer = [UInt8](repeating: 0, count: 16_384)
    private var charsetBuffer = [UInt8](repeating: 0, count: 16_384)

    private var _inputMethod: Int32 = 1
    private var _outputCharset: Int32 = 1
    private var _vietMode: Bool = true
    private var _spellCheck: Bool = true
    private var _freeMarking: Bool = true
    private var _modernStyle: Bool = true
    private var _macroEnabled: Bool = false

    public init() {
        handle = p3bt_engine_new()
        if let handle {
            p3bt_engine_set_input_method(handle, _inputMethod)
            p3bt_engine_set_viet_mode(handle, 1)
            // Windows parity: auto_non_vn_restore is explicitly false (0).
            p3bt_engine_set_options(handle, 1, 1, 1, 0, 0)
        }
    }

    deinit {
        if let handle {
            p3bt_engine_free(handle)
        }
    }

    public func snapshot() -> EngineSnapshot {
        lock.lock()
        defer { lock.unlock() }
        return EngineSnapshot(
            inputMethod: _inputMethod,
            outputCharset: _outputCharset,
            vietMode: _vietMode,
            spellCheck: _spellCheck,
            freeMarking: _freeMarking,
            modernStyle: _modernStyle,
            macroEnabled: _macroEnabled
        )
    }

    public func trySnapshot() -> EngineSnapshot? {
        guard lock.try() else { return nil }
        defer { lock.unlock() }
        return EngineSnapshot(
            inputMethod: _inputMethod,
            outputCharset: _outputCharset,
            vietMode: _vietMode,
            spellCheck: _spellCheck,
            freeMarking: _freeMarking,
            modernStyle: _modernStyle,
            macroEnabled: _macroEnabled
        )
    }

    // MARK: - Keystroke Processing

    public func tryProcess(ascii: UInt32) -> ProcessOutput {
        guard lock.try() else {
            return ProcessOutput(locked: false, processed: false, backspaces: 0, backspacesBytes: 0, bytes: [])
        }
        defer { lock.unlock() }
        return processLocked(ascii: ascii)
    }

    public func process(ascii: UInt32) -> ProcessOutput {
        lock.lock()
        defer { lock.unlock() }
        return processLocked(ascii: ascii)
    }

    private func processLocked(ascii: UInt32) -> ProcessOutput {
        guard let handle else {
            return ProcessOutput(locked: true, processed: false, backspaces: 0, backspacesBytes: 0, bytes: [])
        }
        var actualLen = 0
        var backs = 0
        var backsBytes = 0
        let ok = outBuffer.withUnsafeMutableBufferPointer { ptr in
            p3bt_engine_process(handle, ascii, ptr.baseAddress, ptr.count, &actualLen, &backs, &backsBytes)
        }
        guard ok != 0 else {
            return ProcessOutput(locked: true, processed: false, backspaces: 0, backspacesBytes: 0, bytes: [])
        }
        let bytes = actualLen > 0 ? Array(outBuffer[..<actualLen]) : []
        return ProcessOutput(locked: true, processed: true, backspaces: backs, backspacesBytes: backsBytes, bytes: bytes)
    }

    public func tryBackspace() -> ProcessOutput {
        guard lock.try() else {
            return ProcessOutput(locked: false, processed: false, backspaces: 0, backspacesBytes: 0, bytes: [])
        }
        defer { lock.unlock() }
        return backspaceLocked()
    }

    public func backspace() -> ProcessOutput {
        lock.lock()
        defer { lock.unlock() }
        return backspaceLocked()
    }

    private func backspaceLocked() -> ProcessOutput {
        guard let handle else {
            return ProcessOutput(locked: true, processed: false, backspaces: 0, backspacesBytes: 0, bytes: [])
        }
        var actualLen = 0
        var backs = 0
        var backsBytes = 0
        let ok = outBuffer.withUnsafeMutableBufferPointer { ptr in
            p3bt_engine_backspace(handle, ptr.baseAddress, ptr.count, &actualLen, &backs, &backsBytes)
        }
        guard ok != 0 else {
            return ProcessOutput(locked: true, processed: false, backspaces: 0, backspacesBytes: 0, bytes: [])
        }
        let bytes = actualLen > 0 ? Array(outBuffer[..<actualLen]) : []
        return ProcessOutput(locked: true, processed: true, backspaces: backs, backspacesBytes: backsBytes, bytes: bytes)
    }

    public func tryReset() {
        guard lock.try() else { return }
        defer { lock.unlock() }
        if let handle { p3bt_engine_reset(handle) }
    }

    public func reset() {
        lock.lock()
        defer { lock.unlock() }
        if let handle { p3bt_engine_reset(handle) }
    }

    public func trySoftReset() {
        guard lock.try() else { return }
        defer { lock.unlock() }
        if let handle { p3bt_engine_soft_reset(handle) }
    }

    public func softReset() {
        lock.lock()
        defer { lock.unlock() }
        if let handle { p3bt_engine_soft_reset(handle) }
    }

    public func trySuppressMacro() {
        guard lock.try() else { return }
        defer { lock.unlock() }
        if let handle { p3bt_engine_suppress_macro(handle) }
    }

    // MARK: - Options & Mode

    @discardableResult
    public func setInputMethod(_ id: Int32) -> Int32 {
        lock.lock()
        defer { lock.unlock() }
        let normalized = CharsetCatalog.normalizeInputMethod(id)
        _inputMethod = normalized
        if let handle {
            p3bt_engine_set_input_method(handle, normalized)
        }
        return normalized
    }

    @discardableResult
    public func toggleVietMode() -> Bool {
        lock.lock()
        defer { lock.unlock() }
        _vietMode.toggle()
        if let handle {
            p3bt_engine_set_viet_mode(handle, _vietMode ? 1 : 0)
            p3bt_engine_reset(handle)
        }
        return _vietMode
    }

    public func setVietMode(_ enabled: Bool) {
        lock.lock()
        defer { lock.unlock() }
        _vietMode = enabled
        if let handle {
            p3bt_engine_set_viet_mode(handle, enabled ? 1 : 0)
            p3bt_engine_reset(handle)
        }
    }

    public func setOutputCharset(_ id: Int32) {
        lock.lock()
        defer { lock.unlock() }
        _outputCharset = CharsetCatalog.tryCsName(id) != nil ? id : 1
    }

    public func setOptions(
        spellCheck: Bool? = nil,
        freeMarking: Bool? = nil,
        modernStyle: Bool? = nil,
        macroEnabled: Bool? = nil
    ) {
        lock.lock()
        defer { lock.unlock() }
        if let spellCheck { _spellCheck = spellCheck }
        if let freeMarking { _freeMarking = freeMarking }
        if let modernStyle { _modernStyle = modernStyle }
        if let macroEnabled { _macroEnabled = macroEnabled }
        if let handle {
            p3bt_engine_set_options(
                handle,
                _freeMarking ? 1 : 0,
                _modernStyle ? 1 : 0,
                _spellCheck ? 1 : 0,
                0, // auto_non_vn_restore = false
                _macroEnabled ? 1 : 0
            )
        }
    }

    // MARK: - Charset Output Preparation

    public func prepareOutput(
        _ result: ProcessOutput,
        charsetId: Int32
    ) -> (backspaces: Int, payload: [UInt8]) {
        if charsetId == 0 || charsetId == 1 || result.bytes.isEmpty {
            return (result.backspaces, result.bytes)
        }
        lock.lock()
        defer { lock.unlock() }
        var actualLen = 0
        let status = result.bytes.withUnsafeBufferPointer { inPtr in
            charsetBuffer.withUnsafeMutableBufferPointer { outPtr in
                p3bt_charset_from_utf8(
                    inPtr.baseAddress,
                    inPtr.count,
                    charsetId,
                    outPtr.baseAddress,
                    outPtr.count,
                    &actualLen
                )
            }
        }
        guard status == 0 else {
            return (result.backspaces, result.bytes)
        }
        let backs = (40...43).contains(charsetId) ? result.backspacesBytes : result.backspaces
        return (backs, Array(charsetBuffer[..<actualLen]))
    }

    // MARK: - Macros

    public func macroCount() -> Int {
        lock.lock()
        defer { lock.unlock() }
        guard let handle else { return 0 }
        return Int(p3bt_engine_macro_count(handle))
    }

    public func tryMacroCount() -> Int? {
        guard lock.try() else { return nil }
        defer { lock.unlock() }
        guard let handle else { return 0 }
        return Int(p3bt_engine_macro_count(handle))
    }

    public func addMacroValidated(key: String, value: String) -> Result<Void, EngineError> {
        lock.lock()
        defer { lock.unlock() }
        guard let handle else { return .failure(EngineError("Engine chưa sẵn sàng.")) }
        var errBuf = [UInt8](repeating: 0, count: 512)
        let ok = key.withCString { kPtr in
            value.withCString { vPtr in
                errBuf.withUnsafeMutableBufferPointer { ePtr in
                    p3bt_engine_add_macro_validated(handle, kPtr, vPtr, ePtr.baseAddress, ePtr.count)
                }
            }
        }
        if ok != 0 {
            return .success(())
        }
        let msg = String(cString: errBuf)
        return .failure(EngineError(msg.isEmpty ? "Không thể thêm mục gõ tắt." : msg))
    }

    @discardableResult
    public func removeMacro(key: String) -> Bool {
        lock.lock()
        defer { lock.unlock() }
        guard let handle else { return false }
        let removed = key.withCString { p3bt_engine_remove_macro(handle, $0) != 0 }
        if removed {
            p3bt_engine_reset(handle)
        }
        return removed
    }

    public func clearMacros() {
        lock.lock()
        defer { lock.unlock() }
        if let handle {
            p3bt_engine_clear_macros(handle)
            p3bt_engine_reset(handle)
        }
    }

    public func macrosList() -> [MacroItem] {
        lock.lock()
        defer { lock.unlock() }
        guard let handle, let ptr = p3bt_engine_macros_json(handle) else { return [] }
        defer { p3bt_engine_free_string(ptr) }
        let data = Data(String(cString: ptr).utf8)
        return (try? JSONDecoder().decode([MacroItem].self, from: data)) ?? []
    }

    public func importEvkey(bytes: Data, commit: Bool) -> Result<EvkeyImportSummary, EngineError> {
        lock.lock()
        defer { lock.unlock() }
        guard let handle else { return .failure(EngineError("Engine chưa sẵn sàng.")) }
        var stats = P3btEvkeyImportStats()
        var errBuf = [UInt8](repeating: 0, count: 512)
        let ok: Int32 = bytes.withUnsafeBytes { rawBuf in
            let ptr = rawBuf.bindMemory(to: UInt8.self).baseAddress
            return errBuf.withUnsafeMutableBufferPointer { ePtr in
                p3bt_engine_import_evkey_bytes(
                    handle,
                    ptr,
                    bytes.count,
                    commit ? 1 : 0,
                    &stats,
                    ePtr.baseAddress,
                    ePtr.count
                )
            }
        }
        if ok != 0 {
            return .success(EvkeyImportSummary(stats))
        }
        let msg = String(cString: errBuf)
        return .failure(EngineError(msg.isEmpty ? "Không thể nhập tệp gõ tắt." : msg))
    }

    public func exportEvkey(withHeader: Bool) -> String {
        lock.lock()
        defer { lock.unlock() }
        guard let handle, let ptr = p3bt_engine_export_evkey_macros(handle, withHeader ? 1 : 0) else {
            return ""
        }
        defer { p3bt_engine_free_string(ptr) }
        return String(cString: ptr)
    }
}

public struct EngineError: Error, LocalizedError, Equatable {
    public let message: String

    public init(_ message: String) {
        self.message = message
    }

    public var errorDescription: String? { message }
}
