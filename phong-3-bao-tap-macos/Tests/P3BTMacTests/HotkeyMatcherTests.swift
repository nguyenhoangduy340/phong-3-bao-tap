import XCTest
@testable import P3BTMacCore

final class HotkeyMatcherTests: XCTestCase {
    func testDefaultCtrlShiftPressReleaseToggles() {
        let matcher = HotkeyMatcher()
        XCTAssertEqual(matcher.handleFlagsChanged(mods: 2, toggleVk: 0, toggleMods: 0), .none)
        XCTAssertEqual(matcher.handleFlagsChanged(mods: 6, toggleVk: 0, toggleMods: 0), .none)
        XCTAssertEqual(matcher.handleFlagsChanged(mods: 2, toggleVk: 0, toggleMods: 0), .none)
        XCTAssertEqual(matcher.handleFlagsChanged(mods: 0, toggleVk: 0, toggleMods: 0), .toggleVietMode)
        XCTAssertTrue(matcher.consumeJustToggled())
        XCTAssertFalse(matcher.consumeJustToggled())
    }

    func testChordCancelsPendingCtrlShift() {
        let matcher = HotkeyMatcher()
        _ = matcher.handleFlagsChanged(mods: 6, toggleVk: 0, toggleMods: 0)
        // User pressed Ctrl+Shift+T -> cancels pending modifier-only toggle
        XCTAssertEqual(matcher.handleKeyDown(canonicalVk: 0x54, mods: 6, toggleVk: 0, toggleMods: 0, custom: []), .none)
        XCTAssertEqual(matcher.handleFlagsChanged(mods: 0, toggleVk: 0, toggleMods: 0), .none)
    }

    func testCustomToggleAndQuickSwitchHotkeys() {
        let matcher = HotkeyMatcher()
        let custom = [
            CustomHotkey(kind: .cs, id: 20, vk: 0x54, mods: 2 | 8), // Ctrl+Cmd+T -> TCVN3
            CustomHotkey(kind: .im, id: 2, vk: 0x56, mods: 2 | 1),  // Ctrl+Option+V -> VNI
        ]

        XCTAssertEqual(
            matcher.handleKeyDown(canonicalVk: 0x5A, mods: 2 | 1, toggleVk: 0x5A, toggleMods: 2 | 1, custom: custom),
            .toggleVietMode
        )
        XCTAssertEqual(
            matcher.handleKeyDown(canonicalVk: 0x54, mods: 2 | 8, toggleVk: 0, toggleMods: 0, custom: custom),
            .switchCharset(20)
        )
        XCTAssertEqual(
            matcher.handleKeyDown(canonicalVk: 0x56, mods: 2 | 1, toggleVk: 0, toggleMods: 0, custom: custom),
            .switchInputMethod(2)
        )
    }

    func testStandaloneCtrlTapSuppressesMacroEvenWithCustomToggleHotkey() {
        let matcher = HotkeyMatcher()
        // Default toggleVk == 0: 0 -> 2 -> 0 returns .suppressMacro
        XCTAssertEqual(matcher.handleFlagsChanged(mods: 2, toggleVk: 0, toggleMods: 0), .none)
        XCTAssertEqual(matcher.handleFlagsChanged(mods: 0, toggleVk: 0, toggleMods: 0), .suppressMacro)
        XCTAssertFalse(matcher.consumeJustToggled())

        // Custom toggleVk != 0: 0 -> 2 -> 0 still returns .suppressMacro
        XCTAssertEqual(matcher.handleFlagsChanged(mods: 2, toggleVk: 0x5A, toggleMods: 2 | 1), .none)
        XCTAssertEqual(matcher.handleFlagsChanged(mods: 0, toggleVk: 0x5A, toggleMods: 2 | 1), .suppressMacro)
    }

    func testCtrlChordAndMouseResetCancelCtrlTap() {
        let matcher = HotkeyMatcher()
        // Ctrl + keydown cancels Ctrl tap
        XCTAssertEqual(matcher.handleFlagsChanged(mods: 2, toggleVk: 0, toggleMods: 0), .none)
        XCTAssertEqual(matcher.handleKeyDown(canonicalVk: 0x43, mods: 2, toggleVk: 0, toggleMods: 0, custom: []), .none)
        XCTAssertEqual(matcher.handleFlagsChanged(mods: 0, toggleVk: 0, toggleMods: 0), .none)

        // Ctrl + mouse click (resetPending) cancels Ctrl tap
        XCTAssertEqual(matcher.handleFlagsChanged(mods: 2, toggleVk: 0, toggleMods: 0), .none)
        matcher.resetPending()
        XCTAssertEqual(matcher.handleFlagsChanged(mods: 0, toggleVk: 0, toggleMods: 0), .none)
    }
}
