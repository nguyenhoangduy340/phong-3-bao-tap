# Task List: Phong 3 Bão Táp V5

- **Spec:** [v5/SPEC.md](SPEC.md)
- **Plan:** [v5/plan.md](plan.md)

---

## Part 1: Control-Key Auto-Text (Macro) Bypass

### Task 1: Add one-shot macro suppression to `phong-3-bao-tap-engine` + C FFI
**Description:** Add `macro_suppressed: bool` to `Engine` with `suppress_macro_for_current_word(&mut self)`, skip `try_macro_expand()` in `Engine::process()` when suppressed, reset the flag on word break / `reset()` / `soft_reset()`, expose `p3bt_engine_suppress_macro` in `ffi.rs` and `p3bt_engine.h`, and add integration tests.

**Acceptance criteria:**
- [x] `Engine::suppress_macro_for_current_word()` suppresses `try_macro_expand()` for the current active word when `self.viet_key && self.current >= 0` (no-op when `viet_mode == false`), without modifying the buffer or `macro_table`.
- [x] Pressing `Space`, `Enter`, `Tab`, or punctuation (`.`, `,`, etc.) after `suppress_macro_for_current_word()` emits the literal text + trigger character and clears `macro_suppressed` so the next word expands normally.
- [x] `Backspace` and continued typing in the bypassed word still work before the word break; `reset()` and `soft_reset()` clear `macro_suppressed`.
- [x] `p3bt_engine_suppress_macro` is exported in `ffi.rs` and declared in `include/p3bt_engine.h`.

**Verification:**
- [x] Tests pass: `cargo test --manifest-path phong-3-bao-tap-engine/Cargo.toml --all-targets`
- [x] Lint passes: `cargo clippy --manifest-path phong-3-bao-tap-engine/Cargo.toml --all-targets -- -D warnings`

**Dependencies:** None

**Files likely touched:**
- `phong-3-bao-tap-engine/src/engine.rs`
- `phong-3-bao-tap-engine/src/ffi.rs`
- `phong-3-bao-tap-engine/include/p3bt_engine.h`
- `phong-3-bao-tap-engine/tests/integration.rs`

**Estimated scope:** Medium (4 files)

---

### Task 2: Implement standalone `Ctrl` tap detection in Windows `hook.rs`
**Description:** Track standalone `Ctrl` press+release (`CTRL_TAP_PENDING`) in `phong-3-bao-tap-windows/src/hook.rs` (arming/keeping on bare `Ctrl` keydown when `!shift && !alt && !win`, clearing before the early modifier return on `Shift`/`Alt`/`Win` keydowns and in `ll_mouse_proc` on mouse button down), and call `state.engine.suppress_macro_for_current_word()` on standalone `Ctrl` keyup.

**Acceptance criteria:**
- [x] Bare `Ctrl` keydown (including key-repeat) + keyup calls `suppress_macro_for_current_word()` when `viet_mode` is active.
- [x] `Ctrl+Shift` toggles Vietnamese/English and does not trigger macro bypass; `Shift`/`Alt`/`Win` keydowns (before early modifier return), `Ctrl+<key>`, and `ll_mouse_proc` mouse clicks cancel `CTRL_TAP_PENDING`.
- [x] Pure state-transition unit tests cover standalone `Ctrl` tap, `Ctrl+Shift`, and `Ctrl+<key>` cancellation.

**Verification:**
- [x] Tests pass: `cargo test --manifest-path phong-3-bao-tap-windows/Cargo.toml`
- [x] Lint passes: `cargo clippy --manifest-path phong-3-bao-tap-windows/Cargo.toml --all-targets -- -D warnings`

**Dependencies:** Task 1

**Files likely touched:**
- `phong-3-bao-tap-windows/src/hook.rs`

**Estimated scope:** Small (1 file)

---

### Task 3: Implement standalone `Ctrl` tap detection in macOS `P3BTMacCore`
**Description:** Add `trySuppressMacro()` to `EngineBridge.swift`, extend `HotkeyMatcher.swift` with `.suppressMacro` action on standalone `Ctrl` press+release in `handleFlagsChanged`, wire it in `EventTapManager.swift`, and add unit tests in `HotkeyMatcherTests.swift`.

**Acceptance criteria:**
- [x] `HotkeyMatcher.handleFlagsChanged` tracks `mods == 0 -> 2 -> 0` transitions (regardless of `toggleVk`) and returns `.suppressMacro` only when `Ctrl` is pressed and released alone without other modifiers, `keyDown`, or mouse clicks.
- [x] `Ctrl+Shift` (including releasing `Shift` before `Ctrl`, `mods: 6 -> 2 -> 0`) still returns `.toggleVietMode` without returning `.suppressMacro` or re-arming `ctrlTapPending`.
- [x] Standalone `Ctrl` tap still returns `.suppressMacro` when a custom toggle hotkey is configured (`toggleVk != 0`).
- [x] `EventTapManager` calls `engine.trySuppressMacro()` on `.suppressMacro`.

**Verification:**
- [ ] Tests pass (on macOS): `swift test --package-path phong-3-bao-tap-macos` *(not runnable on Windows host; run on macOS / CI)*
- [x] Code review against `HotkeyMatcherTests.swift` and `p3bt_engine.h` FFI signature.

**Dependencies:** Task 1

**Files likely touched:**
- `phong-3-bao-tap-macos/Sources/P3BTMacCore/App/EngineBridge.swift`
- `phong-3-bao-tap-macos/Sources/P3BTMacCore/Input/HotkeyMatcher.swift`
- `phong-3-bao-tap-macos/Sources/P3BTMacCore/Input/EventTapManager.swift`
- `phong-3-bao-tap-macos/Tests/P3BTMacTests/HotkeyMatcherTests.swift`

**Estimated scope:** Medium (4 files)

---

## Checkpoint: After Tasks 1–3 (Part 1 Complete)
- [x] `phong-3-bao-tap-engine` tests and clippy pass
- [x] `phong-3-bao-tap-windows` tests and clippy pass
- [x] macOS `P3BTMacCore` changes and `HotkeyMatcherTests` verified *(static/five-axis review approved; `swift test` to run on macOS / CI)*

---

## Part 2: Upgrade Settings & Auto-Text Preservation

### Task 4: Harden Windows `config.rs` for upgrades & add pre-V5 fixture tests
**Description:** Add a `LOADED` guard in `phong-3-bao-tap-windows/src/config.rs` so `save()` cannot overwrite disk config before `load()` finishes, back up corrupt `config.json` to `config.json.corrupt` instead of silently overwriting, and add unit tests verifying pre-V5 `config.json` + `macros.txt` survive `load_from_dir()` + `save_to_dir()`.

**Acceptance criteria:**
- [x] `save()` (debounced runtime path) is a no-op until `load()` has completed, while `load_from_dir()`'s internal legacy-migration `save_to_dir()` and parallel directory-isolated unit tests remain unblocked.
- [x] Invalid/corrupt `config.json` is backed up to `config.json.corrupt` before any subsequent save.
- [x] Upgrade fixture test proves `macros.txt` is never modified by `save_to_dir()` and all pre-V5 settings, hotkeys, and blacklist entries are preserved.

**Verification:**
- [x] Tests pass: `cargo test --manifest-path phong-3-bao-tap-windows/Cargo.toml`
- [x] Lint passes: `cargo clippy --manifest-path phong-3-bao-tap-windows/Cargo.toml --all-targets -- -D warnings`

**Dependencies:** Tasks 1–3

**Files likely touched:**
- `phong-3-bao-tap-windows/src/config.rs`

**Estimated scope:** Small (1 file)

---

### Task 5: Harden macOS `ConfigStore.swift` for upgrades & add pre-V5 fixture tests
**Description:** Add a `hasLoaded` guard in `ConfigStore.swift` so `saveDebounced()` / `saveNow()` cannot overwrite disk config before `load()` completes, back up corrupt `config.json` to `config.json.corrupt`, and add upgrade-preservation unit tests in `ConfigStoreTests.swift`.

**Acceptance criteria:**
- [x] `saveDebounced()` and `saveNow()` do not overwrite `config.json` before `load()` has run.
- [x] Invalid/corrupt `config.json` is backed up to `config.json.corrupt` before any save.
- [x] `ConfigStoreTests` verifies pre-V5 `config.json` + `macros.txt` (including `VN||Vietnam`) survive `load()` + `saveNow()` with `macros.txt` untouched.

**Verification:**
- [ ] Tests pass (on macOS): `swift test --package-path phong-3-bao-tap-macos` *(not runnable on Windows host; run on macOS / CI)*

**Dependencies:** Task 4

**Files likely touched:**
- `phong-3-bao-tap-macos/Sources/P3BTMacCore/App/ConfigStore.swift`
- `phong-3-bao-tap-macos/Tests/P3BTMacTests/ConfigStoreTests.swift`

**Estimated scope:** Small (2 files)

---

## Checkpoint: After Tasks 4–5 (Part 2 Complete)
- [x] All engine and Windows tests + clippy pass
- [x] All `v5/SPEC.md` success criteria satisfied *(macOS `swift test` pending macOS / CI execution)*
