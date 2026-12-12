# Implementation Plan: Phong 3 Bão Táp V5

- **Spec:** [v5/SPEC.md](SPEC.md)
- **Execution Order:** Part 1 (Control-Key Macro Bypass) → Part 2 (Upgrade Settings & Auto-Text Preservation)

---

## 1. Dependency Graph

```text
Part 1: Control-Key Macro Bypass
  Task 1: Engine one-shot macro suppression + C FFI
          (phong-3-bao-tap-engine: engine.rs, ffi.rs, p3bt_engine.h)
      │
      ├──► Task 2: Windows hook standalone Ctrl-tap detection
      │            (phong-3-bao-tap-windows: hook.rs)
      │
      └──► Task 3: macOS EventTap/HotkeyMatcher standalone Ctrl-tap + EngineBridge
                   (phong-3-bao-tap-macos: EngineBridge.swift, HotkeyMatcher.swift, EventTapManager.swift)

Part 2: Upgrade Settings & Auto-Text Preservation
  Task 4: Windows load-before-save guard, corrupt config backup & upgrade tests
          (phong-3-bao-tap-windows: config.rs)
      │
  Task 5: macOS load-before-save guard, corrupt config backup & upgrade tests
          (phong-3-bao-tap-macos: ConfigStore.swift, ConfigStoreTests.swift)
```

---

## 2. Key Design Decisions & Risks

### Part 1 — Control-Key Macro Bypass
1. **Engine-level `macro_suppressed` flag vs. `engine.reset()`:**
   - Calling `engine.reset()` on `Ctrl` tap would discard the active word buffer, breaking `Backspace` or continued typing before the word break.
   - Instead, `Engine` adds `macro_suppressed: bool`. Calling `suppress_macro_for_current_word()` sets `macro_suppressed = true` only when `self.viet_key && self.current >= 0` (a no-op when `viet_mode == false` or no active word), without mutating the word buffer.
   - `Engine::process()` skips `try_macro_expand()` when `macro_suppressed` is `true`, and clears `macro_suppressed = false` on `WordBreak | Reset`, `reset()`, and `soft_reset()`.
2. **Windows `hook.rs` early modifier return & mouse hook:**
   - In `phong-3-bao-tap-windows/src/hook.rs`, modifier keydowns (`VK_CONTROL`, `VK_SHIFT`, `VK_MENU`, `VK_LWIN`, `VK_RWIN`) return `call_next` early *before* `MODIFIER_RESET` and `CTRL_SHIFT_PENDING` cancellation.
   - Therefore, bare `Ctrl` keydowns (`VK_CONTROL` / `VK_LCONTROL` / `VK_RCONTROL`, including OS key-repeat while `Ctrl` is held) must arm/keep `CTRL_TAP_PENDING` when `!shift && !alt && !win`, while any non-Ctrl modifier keydown (`Shift`, `Alt`, `Win`) must clear `CTRL_TAP_PENDING` *before* that early modifier return.
   - `CTRL_SHIFT_PENDING` takes precedence whenever `Shift` is also pressed (`Ctrl+Shift` toggles V/E and clears `CTRL_TAP_PENDING`).
   - `ll_mouse_proc` (`WM_LBUTTONDOWN` / `WM_RBUTTONDOWN` / `WM_MBUTTONDOWN`) must also clear `CTRL_TAP_PENDING` so `Ctrl`+click never triggers macro bypass on `Ctrl` release.
3. **macOS `HotkeyMatcher.swift` & `EventTapManager.swift`:**
   - `HotkeyMatcher.handleFlagsChanged` currently tracks `modifierPending` / `modifierPendingTarget` (gated by `toggleVk == 0`).
   - Extend `HotkeyMatcher` with `ctrlTapPending` (and `lastMods` / `ctrlTapCancelled` transition tracking) that runs **regardless of `toggleVk`**: arm `ctrlTapPending` only on a `mods == 0 -> 2` transition, cancel it on any `mods != 0 && mods != 2` (so `Ctrl+Shift` releasing `Shift` first, `mods: 6 -> 2 -> 0`, cannot re-arm it), `handleKeyDown`, or `resetPending()`, and return `.suppressMacro` when `mods == 0` while `ctrlTapPending` is true.
   - Keep this state machine pure and unit-testable in `HotkeyMatcherTests.swift` without needing Accessibility UI.
   - Note: on Windows we can run `cargo test` and `cargo clippy` directly; Swift compilation/tests (`swift test`) require a macOS runner (GitHub Actions `macos-latest` or a Mac).

### Part 2 — Upgrade Settings & Auto-Text Preservation
1. **Load-before-save guard:**
   - Both `config.rs` (Windows) and `ConfigStore.swift` (macOS) should track whether initial `load()` has completed (`LOADED: AtomicBool` / `hasLoaded: Bool`). On Windows, `LOADED` is checked in `save()` (the debounced runtime path) and set at the end of `load()` / `load_from_dir()`, so `load_from_dir()`'s internal legacy-migration `save_to_dir()` and parallel directory-isolated unit tests are not blocked. On macOS, `hasLoaded` prevents `saveDebounced()` / `saveNow()` from writing defaults before `load()` finishes.
2. **Corrupt `config.json` backup:**
   - If `config.json` exists on disk and fails JSON parsing, copy/rename it to `config.json.corrupt` before any subsequent `save()` writes a fresh `config.json`, ensuring user data is never silently lost.
3. **`macros.txt` isolation:**
   - Verify via automated upgrade-fixture tests on both platforms that loading pre-V5 `config.json` + `macros.txt` and running `save()` / `saveNow()` leaves `macros.txt` byte-for-byte intact and preserves all custom hotkeys, options, and blacklist entries.

---

## 3. Task Breakdown (Summary)

| Task | Description | Dependencies | Scope |
|---|---|---|---|
| **Task 1** | Add `macro_suppressed` one-shot bypass to `Engine`, expose `p3bt_engine_suppress_macro` FFI, and add engine integration tests | None | Medium (3-4 files) |
| **Task 2** | Implement standalone `Ctrl` tap detection in Windows `hook.rs` + unit tests | Task 1 | Small (1 file) |
| **Task 3** | Implement standalone `Ctrl` tap detection in macOS `HotkeyMatcher`, `EngineBridge`, and `EventTapManager` + `HotkeyMatcherTests` | Task 1 | Medium (4 files) |
| **Task 4** | Add Windows load-before-save guard, corrupt `config.json` backup, and pre-V5 upgrade-preservation tests in `config.rs` | Tasks 1–3 | Small (1 file) |
| **Task 5** | Add macOS load-before-save guard, corrupt `config.json` backup, and pre-V5 upgrade-preservation tests in `ConfigStore.swift` / `ConfigStoreTests.swift` | Task 4 | Small (2 files) |

---

## 4. Verification Checkpoints

- **Checkpoint 1 (After Task 1):** `cargo test --manifest-path phong-3-bao-tap-engine/Cargo.toml --all-targets` and `cargo clippy --manifest-path phong-3-bao-tap-engine/Cargo.toml --all-targets -- -D warnings` pass.
- **Checkpoint 2 (After Tasks 2–3):** Windows `cargo test` & `cargo clippy` pass; macOS Swift changes reviewed against `SPEC.md` and `HotkeyMatcherTests.swift` (and `swift test` on macOS).
- **Checkpoint 3 (After Tasks 4–5):** Full Windows test/clippy suite passes; all `v5/SPEC.md` success criteria verified.
