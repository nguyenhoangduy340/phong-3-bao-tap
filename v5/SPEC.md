# Spec Delta: Phong 3 Bão Táp V5 (Control-Key Macro Bypass & Upgrade Preservation)

Status: proposed

## Objective

Deliver two V5 improvements across **Phong 3 Bão Táp** (`phong-3-bao-tap-engine`, `phong-3-bao-tap-windows`, and `phong-3-bao-tap-macos`), executed in order:

1. **Part 1 — Control-Key Auto-Text (Macro) Bypass:** Allow the user to type a short-term macro key (e.g., `VN`), tap `Ctrl` alone, and keep `VN` instead of expanding it to `Vietnam` when pressing `Space`, `Enter`, `Tab`, or punctuation.
2. **Part 2 — Upgrade Settings & Auto-Text Preservation:** Guarantee that installing or upgrading to a new version on Windows or macOS preserves existing `config.json` and customized `macros.txt` without requiring manual re-import or reconfiguration.

---

## Current Behavior

As described in [SPEC.md](../SPEC.md) (Sections 1, 6, and 9), [phong-3-bao-tap-engine/src/engine.rs](../phong-3-bao-tap-engine/src/engine.rs), [phong-3-bao-tap-windows/src/hook.rs](../phong-3-bao-tap-windows/src/hook.rs), [phong-3-bao-tap-windows/src/config.rs](../phong-3-bao-tap-windows/src/config.rs), [phong-3-bao-tap-macos/Sources/P3BTMacCore/Input/EventTapManager.swift](../phong-3-bao-tap-macos/Sources/P3BTMacCore/Input/EventTapManager.swift), and [phong-3-bao-tap-macos/Sources/P3BTMacCore/App/ConfigStore.swift](../phong-3-bao-tap-macos/Sources/P3BTMacCore/App/ConfigStore.swift):

1. **Macro expansion:** When `viet_mode` and `macro_enabled` are `true` and `macro_table` is non-empty, typing a macro key (e.g., `VN`) followed by `Space`, `Enter`, `Tab` (without `Shift`), or punctuation (`CharType::WordBreak | CharType::Reset`) invokes `Engine::try_macro_expand()` and replaces `VN` with `Vietnam`. Tapping `Ctrl` alone does not suppress expansion for the active word.
2. **Settings & macros storage:** Windows stores `config.json` and `macros.txt` in `%APPDATA%\phong-3-bao-tap\`; macOS stores them in `~/Library/Application Support/phong-3-bao-tap/` (outside `.app`). However, there are no explicit upgrade-preservation guarantees or tests verifying corrupt-file backup, load-before-save ordering, or cross-version preservation of customized `macros.txt` and `config.json`.

---

## New Behavior

### Part 1: Control-Key Auto-Text (Macro) Bypass (Execute First)

1. **Standalone `Ctrl` Tap Detection (Windows & macOS):**
   - Pressing and releasing `Ctrl` (Left or Right `Ctrl`) **alone** — with no other key pressed, no other modifier (`Shift`, `Alt`/`Option`, `Cmd`/`Win`) pressed, and no mouse click occurring while `Ctrl` is held — is recognized as a standalone `Ctrl` tap.
   - Any non-modifier keydown, additional modifier (`Shift`, `Alt`/`Option`, `Cmd`/`Win`), or mouse click while `Ctrl` is held cancels the pending standalone `Ctrl` tap so normal shortcuts (`Ctrl+C`, `Ctrl+Shift` toggle, custom `Ctrl+...` hotkeys, `Ctrl`+click) behave identically to today.

2. **One-Shot Macro Bypass on Current Word:**
   - When a standalone `Ctrl` tap completes while in Vietnamese mode (`viet_mode == true`), the engine marks the current active word as **macro-suppressed** (one-shot) without altering or deleting the characters already typed on screen.
   - When the user subsequently presses `Space`, `Enter`, `Tab`, or any `CharType::WordBreak` / `CharType::Reset` character (e.g., `.`, `,`, `;`, `?`), `Engine::process()` skips `try_macro_expand()` for that word. The literal typed text (e.g., `VN`) remains unchanged, and the trigger key (`Space`, `Enter`, `Tab`, or punctuation) is sent/passed through normally.
   - Continuing to type or press `Backspace` in the same word before the word break still works normally while macro expansion remains suppressed until the word ends.

3. **Automatic Reset of Bypass State:**
   - The one-shot bypass state clears automatically as soon as the current word ends (`Space`, `Enter`, `Tab`, word-break/punctuation, `Escape`, `engine.reset()`, `engine.soft_reset()`, mouse click, or idle timeout `> 5000 ms`).
   - Typing the same macro key (`VN`) again in a subsequent word expands normally (`Vietnam`).
   - Tapping `Ctrl` never modifies or deletes entries in `macro_table` / `macros.txt`.

### Part 2: Upgrade Settings & Auto-Text Preservation (Execute Second)

1. **Stable Persistent Storage Paths Across Versions (Windows & macOS):**
   - Windows MUST continue reading/writing `config.json` and `macros.txt` in `%APPDATA%\phong-3-bao-tap\` (never inside the executable directory).
   - macOS MUST continue reading/writing `config.json` and `macros.txt` in `~/Library/Application Support/phong-3-bao-tap/` (never inside `Phong 3 Bao Tap.app`, keeping the app non-sandboxed with a stable bundle identifier so replacing `.app` in `/Applications` via `.dmg` drag-and-drop never wipes Application Support).

2. **Non-Destructive Startup & Schema Forward/Backward Compatibility:**
   - On startup, `load()` MUST complete loading `config.json` and `macros.txt` **before** any `save()` / `saveDebounced()` is permitted to write to disk, preventing default values from overwriting existing user settings.
   - `config.json` deserialization MUST ignore unknown keys and apply safe defaults only for missing keys (`#[serde(default)]` on Windows; per-key fallback decoding on macOS).
   - If `config.json` exists on disk but fails JSON parsing, startup MUST back up the unreadable file (e.g., `config.json.corrupt` or preserve `.bak`) rather than silently overwriting it on the next save.
   - `macros.txt` MUST NEVER be overwritten or cleared during normal startup, `config.json` saves, or app upgrades; it is only written on explicit user macro edits/imports (with `macros.txt.bak` backup and rollback on failure).

3. **Upgrade Verification Tests:**
   - Add automated tests on both Windows (`phong-3-bao-tap-windows`) and macOS (`P3BTMacTests`) simulating an upgrade from pre-V5 `config.json` + `macros.txt` fixtures (including customized EVKey entries like `VN||Vietnam`, custom hotkeys, and blacklist entries) and verifying all settings and macros survive loading and a subsequent `save()` cycle.

---

## Success Criteria

### Part 1 — Control-Key Macro Bypass
- [ ] Typing `VN` followed by `Space` (without tapping `Ctrl`) still expands to `Vietnam ` as before.
- [ ] Typing `VN`, tapping & releasing `Ctrl` alone, then pressing `Space`, `Enter`, `Tab`, or punctuation (e.g., `.` or `,`) leaves `VN` followed by that key/character.
- [ ] After bypassing `VN` once, typing `VN` + `Space` again in the next word expands to `Vietnam `.
- [ ] `Ctrl+Shift` mode toggling, `Ctrl+<key>` shortcuts (`Ctrl+C`, `Ctrl+V`, `Ctrl+A`, custom `Ctrl+...` hotkeys), and `Ctrl`+click continue to work normally without interference.

### Part 2 — Upgrade Settings & Auto-Text Preservation
- [ ] Replacing `phong-3-bao-tap.exe` on Windows or `Phong 3 Bao Tap.app` on macOS preserves existing `config.json` and `macros.txt` without manual re-import.
- [ ] Loading a pre-V5 `config.json` + `macros.txt` followed by `save()` / `saveNow()` preserves all customized macros, hotkeys, options, and blacklist entries on both platforms.
- [ ] Normal config saves never modify or truncate `macros.txt`, and corrupt `config.json` files are backed up before any save.

### Verification
- [ ] All existing and new unit/integration tests pass in `phong-3-bao-tap-engine`, `phong-3-bao-tap-windows` (`cargo test` / `cargo clippy`), and `phong-3-bao-tap-macos` (`swift test` on macOS).

---

## Boundaries

Only deltas from [SPEC.md](../SPEC.md) are listed below; all other boundaries inherit from `SPEC.md`:

- **Always:** Execute Part 1 (Control-key macro bypass) first, then Part 2 (Upgrade preservation); cover both with automated tests across engine, Windows, and macOS.
- **Never:** Break `Ctrl+Shift` mode toggling or `Ctrl+<key>` shortcuts; permanently disable/remove entries from `macro_table` / `macros.txt`; store user settings/macros inside `.app` or alongside `.exe`; or overwrite `macros.txt` during startup or `config.json` saves.

## Out of Scope (Deferred)

- **Configurable bypass key:** Using a key other than `Ctrl` to suppress macro expansion.
- **Undo after expansion:** Reverting `Vietnam` back to `VN` after expansion has already occurred.
- **Permanent per-macro disable via hotkey:** Disabling or removing a macro entry from `macros.txt` via keyboard shortcut.
- **Cloud sync:** Syncing `config.json` or `macros.txt` across devices via iCloud/OneDrive/GitHub.
- **Windows MSI/InnoSetup installer:** Packaging `phong-3-bao-tap.exe` into a Windows installer.
