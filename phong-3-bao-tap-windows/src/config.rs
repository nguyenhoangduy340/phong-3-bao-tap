//! Lưu/tải cấu hình vào `%APPDATA%\phong-3-bao-tap\config.json` và gõ tắt vào `macros.txt`.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Mutex;
use phong_3_bao_tap_engine::macro_table::{decode_evkey_bytes, MacroTable};

/// Bảo vệ debounce: khi đã lên lịch lưu, bỏ qua các lần trùng.
#[derive(Default)]
struct PendingSave {
    scheduled: bool,
    dirty: bool,
}

static SAVE_PENDING: Mutex<PendingSave> =
    Mutex::new(PendingSave { scheduled: false, dirty: false });
static CONFIG_WRITER: Mutex<()> = Mutex::new(());
static LOADED: AtomicBool = AtomicBool::new(false);
static ATOMIC_SEQ: AtomicUsize = AtomicUsize::new(0);

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct CustomHotkeyEntry {
    k: String,
    #[serde(alias = "cs")]
    id: i32,
    vk: u32,
    mods: u32,
}

#[derive(Debug, Clone, Deserialize)]
struct LegacyMacroEntry {
    #[serde(default)]
    key: String,
    #[serde(default)]
    value: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
struct ConfigFile {
    input_method: i32,
    output_charset: i32,
    viet_mode: bool,
    spell_check: bool,
    free_marking: bool,
    modern_style: bool,
    macro_enabled: bool,
    toggle_vk: u32,
    toggle_mods: u32,
    custom_hotkeys: Vec<CustomHotkeyEntry>,
    #[serde(skip_serializing)]
    cs_hotkeys: Option<Vec<CustomHotkeyEntry>>,
    blacklist: Vec<String>,
    automatic_exclusions: bool,
    app_modes: HashMap<String, bool>,
}

impl Default for ConfigFile {
    fn default() -> Self {
        Self {
            input_method: 1,
            output_charset: 1,
            viet_mode: true,
            spell_check: true,
            free_marking: true,
            modern_style: true,
            macro_enabled: false,
            toggle_vk: 0,
            toggle_mods: 0,
            custom_hotkeys: Vec::new(),
            cs_hotkeys: None,
            blacklist: Vec::new(),
            automatic_exclusions: true,
            app_modes: HashMap::new(),
        }
    }
}

fn config_dir() -> Option<PathBuf> {
    std::env::var_os("APPDATA").map(|d| PathBuf::from(d).join("phong-3-bao-tap"))
}

/// Ghi tệp an toàn (tệp tạm trong cùng thư mục -> sync_all -> rename).
fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let parent = path
        .parent()
        .ok_or_else(|| "Đường dẫn tệp không hợp lệ".to_string())?;
    fs::create_dir_all(parent).map_err(|e| format!("Không thể tạo thư mục cấu hình: {e}"))?;

    let fname = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("phong-3-bao-tap");
    let seq = ATOMIC_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp_path = path.with_file_name(format!(".{fname}.{}.{}.tmp", std::process::id(), seq));

    {
        let mut f = File::create(&tmp_path)
            .map_err(|e| format!("Không thể tạo tệp tạm {}: {e}", tmp_path.display()))?;
        if let Err(e) = f.write_all(bytes) {
            let _ = fs::remove_file(&tmp_path);
            return Err(format!("Lỗi ghi tệp tạm: {e}"));
        }
        if let Err(e) = f.sync_all() {
            let _ = fs::remove_file(&tmp_path);
            return Err(format!("Lỗi đồng bộ tệp tạm: {e}"));
        }
    }

    if let Err(e) = fs::rename(&tmp_path, path) {
        let _ = fs::remove_file(&tmp_path);
        return Err(format!("Không thể thay thế tệp {}: {e}", path.display()));
    }
    Ok(())
}

/// Tải cài đặt đã lưu và áp dụng vào EngineState + HotkeySettings + MacroTable.
/// Gọi một lần khi khởi động, sau khi ENGINE đã khởi tạo.
pub fn load() {
    if let Some(dir) = config_dir() {
        load_from_dir(&dir);
    }
}

/// Tải cấu hình và bảng gõ tắt từ thư mục chỉ định (tách riêng để test song song).
pub fn load_from_dir(dir: &Path) {
    let cfg_path = dir.join("config.json");
    let mut needs_rewrite = false;

    if let Ok(data) = fs::read_to_string(&cfg_path) {
        if let Ok(raw_val) = serde_json::from_str::<serde_json::Value>(&data) {
            let has_legacy_macros = raw_val
                .as_object()
                .is_some_and(|obj| obj.contains_key("macros"));
            let legacy_admin_key = concat!("run_as", "_admin");
            let has_legacy_admin = raw_val
                .as_object()
                .is_some_and(|obj| obj.contains_key(legacy_admin_key));

            if has_legacy_macros || has_legacy_admin {
                let bak_path = dir.join("config.json.bak");
                let bak_ok = if bak_path.exists() {
                    true
                } else {
                    write_atomic(&bak_path, data.as_bytes()).is_ok()
                };

                // Di chuyển bảng gõ tắt cũ từ `config.json` sang `macros.txt` (một lần)
                let macros_path = dir.join("macros.txt");
                let migrate_ok = if has_legacy_macros && !macros_path.exists() {
                    match raw_val.get("macros") {
                        Some(legacy_macros_val) => {
                            migrate_legacy_macros_to_file(legacy_macros_val, &macros_path).is_ok()
                        }
                        None => true,
                    }
                } else {
                    true
                };

                needs_rewrite = bak_ok && migrate_ok;
            }

            let has_custom_hk = raw_val
                .as_object()
                .is_some_and(|o| o.contains_key("custom_hotkeys"));
            let has_cs_hk = raw_val
                .as_object()
                .is_some_and(|o| o.contains_key("cs_hotkeys"));

            if let Ok(cfg) = serde_json::from_value::<ConfigFile>(raw_val) {
                if apply_config(&cfg, has_custom_hk || has_cs_hk) {
                    needs_rewrite = true;
                }
                crate::app_mode::load_preferences(cfg.app_modes);
            } else if !data.trim().is_empty() {
                let corrupt_path = dir.join("config.json.corrupt");
                let _ = write_atomic(&corrupt_path, data.as_bytes());
            }
        } else if !data.trim().is_empty() {
            let corrupt_path = dir.join("config.json.corrupt");
            let _ = write_atomic(&corrupt_path, data.as_bytes());
        }
    }

    // Tải bảng gõ tắt từ `%APPDATA%\phong-3-bao-tap\macros.txt`
    let macros_path = dir.join("macros.txt");
    let macro_bytes = fs::read(&macros_path).or_else(|err| {
        if err.kind() == std::io::ErrorKind::NotFound {
            Ok(include_bytes!("bundled_macros.txt").to_vec())
        } else {
            Err(err)
        }
    });
    if let Ok(bytes) = macro_bytes {
        if let Ok(text) = decode_evkey_bytes(&bytes) {
            if let Ok(mut guard) = crate::ENGINE.lock() {
                if let Some(state) = guard.as_mut() {
                    state.engine.macro_table.load_from_evkey(&text);
                }
            }
        }
    }

    // Xóa ngay `"macros"` và khóa admin cũ khỏi `config.json` sau di chuyển
    if needs_rewrite {
        save_to_dir(dir);
    }

    LOADED.store(true, Ordering::Release);
}

fn migrate_legacy_macros_to_file(val: &serde_json::Value, macros_path: &Path) -> Result<(), String> {
    let entries: Vec<LegacyMacroEntry> = match val {
        serde_json::Value::Array(_) => serde_json::from_value(val.clone()).unwrap_or_default(),
        serde_json::Value::String(s) => serde_json::from_str(s).unwrap_or_default(),
        _ => Vec::new(),
    };
    if entries.is_empty() {
        return Ok(());
    }

    let mut table = MacroTable::new();
    for entry in entries {
        let _ = table.add_validated(&entry.key, &entry.value);
    }
    if !table.is_empty() {
        let evkey = table.to_evkey_text(true);
        write_atomic(macros_path, evkey.as_bytes())?;
    }
    Ok(())
}

fn apply_config(cfg: &ConfigFile, apply_custom_hotkeys: bool) -> bool {
    let mut healed = false;

    if let Ok(mut guard) = crate::ENGINE.lock() {
        if let Some(state) = guard.as_mut() {
            state.set_input_method(cfg.input_method);
            if state.input_method != cfg.input_method {
                healed = true;
            }
            state.output_charset = cfg.output_charset;
            state.viet_mode = cfg.viet_mode;
            state.startup_viet_mode = cfg.viet_mode;
            state.engine.set_viet_mode(cfg.viet_mode);
            state.spell_check = cfg.spell_check;
            state.free_marking = cfg.free_marking;
            state.modern_style = cfg.modern_style;
            state.macro_enabled = cfg.macro_enabled;
            state.sync_options();
        }
    }

    if let Ok(mut hk) = crate::hotkey::HOTKEY_SETTINGS.lock() {
        hk.toggle_vk = cfg.toggle_vk;
        hk.toggle_mods = cfg.toggle_mods;

        if apply_custom_hotkeys {
            use crate::hotkey::{CustomHotkey, HkKind};
            use phong_3_bao_tap_engine::input::im_name;

            let source = if !cfg.custom_hotkeys.is_empty() {
                cfg.custom_hotkeys.as_slice()
            } else {
                cfg.cs_hotkeys.as_deref().unwrap_or(&[])
            };
            hk.custom.clear();
            for item in source {
                let kind = if item.k == "im" {
                    if im_name(item.id).is_none() {
                        crate::dlog!("[config] pruned obsolete custom_hotkey kind=im id={}", item.id);
                        healed = true;
                        continue;
                    }
                    HkKind::Im
                } else {
                    HkKind::Cs
                };
                hk.custom.push(CustomHotkey {
                    kind,
                    id: item.id,
                    vk: item.vk,
                    mods: item.mods,
                });
            }
        }
        crate::hotkey::sync_toggle_builtin(&hk);
    }

    if let Ok(mut list) = crate::blacklist::BLACKLIST.lock() {
        list.clear();
        for item in &cfg.blacklist {
            if !item.is_empty() {
                list.push(item.clone());
            }
        }
    }
    crate::blacklist::set_automatic_exclusions(cfg.automatic_exclusions);
    crate::blacklist::invalidate_cache();

    healed
}

fn can_schedule_save() -> bool {
    LOADED.load(Ordering::Acquire)
}

/// Lưu cài đặt hiện tại ra đĩa (`config.json`). Có debounce — không đụng `macros.txt`.
pub fn save() {
    if !can_schedule_save() || !mark_save_pending() {
        return;
    }

    std::thread::spawn(|| {
        std::thread::sleep(std::time::Duration::from_millis(200));
        flush_pending();
    });
}

fn mark_save_pending() -> bool {
    let Ok(mut pending) = SAVE_PENDING.lock() else { return false };
    pending.dirty = true;
    !std::mem::replace(&mut pending.scheduled, true)
}

pub fn flush_pending() {
    if !can_schedule_save() {
        return;
    }
    if let Some(dir) = config_dir() {
        flush_pending_to_dir(&dir);
    }
}

fn flush_pending_to_dir(dir: &Path) {
    let Ok(_writer) = CONFIG_WRITER.lock() else { return };
    {
        let Ok(mut pending) = SAVE_PENDING.lock() else { return };
        pending.scheduled = false;
        if !std::mem::take(&mut pending.dirty) {
            return;
        }
    }
    if let Err(_err) = write_current_config(dir) {
        if let Ok(mut pending) = SAVE_PENDING.lock() {
            pending.dirty = true;
        }
        crate::dlog!("[config] save failed: {}", _err);
    }
}

/// Ghi `config.json` vào thư mục chỉ định (không bao gồm macros, không ghi đè `macros.txt`).
pub fn save_to_dir(dir: &Path) {
    if let Ok(_writer) = CONFIG_WRITER.lock() {
        let _ = write_current_config(dir);
    }
}

fn write_current_config(dir: &Path) -> Result<(), String> {
    let mut cfg = ConfigFile {
        app_modes: crate::app_mode::preferences(),
        automatic_exclusions: crate::blacklist::automatic_exclusions_enabled(),
        ..ConfigFile::default()
    };

    {
        let guard = crate::ENGINE.lock().map_err(|err| err.to_string())?;
        let s = guard.as_ref().ok_or("Engine is not initialized")?;
        cfg.input_method = s.input_method;
        cfg.output_charset = s.output_charset;
        cfg.viet_mode = s.startup_viet_mode;
        cfg.spell_check = s.spell_check;
        cfg.free_marking = s.free_marking;
        cfg.modern_style = s.modern_style;
        cfg.macro_enabled = s.macro_enabled;
    }

    if let Ok(hk) = crate::hotkey::HOTKEY_SETTINGS.lock() {
        use crate::hotkey::HkKind;
        cfg.toggle_vk = hk.toggle_vk;
        cfg.toggle_mods = hk.toggle_mods;
        cfg.custom_hotkeys = hk
            .custom
            .iter()
            .map(|ch| CustomHotkeyEntry {
                k: match ch.kind {
                    HkKind::Cs => "cs".to_string(),
                    HkKind::Im => "im".to_string(),
                },
                id: ch.id,
                vk: ch.vk,
                mods: ch.mods,
            })
            .collect();
    }

    if let Ok(list) = crate::blacklist::BLACKLIST.lock() {
        cfg.blacklist = list.clone();
    }

    let json = serde_json::to_string_pretty(&cfg).map_err(|err| err.to_string())?;
    write_atomic(&dir.join("config.json"), format!("{json}\n").as_bytes())
}

/// Lưu bảng gõ tắt hiện tại vào `%APPDATA%\phong-3-bao-tap\macros.txt` theo định dạng EVKey (atomic).
pub fn save_macros() -> Result<(), String> {
    let dir = config_dir().ok_or_else(|| "Không xác định được thư mục APPDATA".to_string())?;
    save_macros_to_dir(&dir)
}

/// Lưu bảng gõ tắt hiện tại vào `dir/macros.txt` (atomic temp + rename).
fn save_macros_to_dir(dir: &Path) -> Result<(), String> {
    let evkey_text = {
        let guard = crate::ENGINE
            .lock()
            .map_err(|_| "Không thể khóa trạng thái engine".to_string())?;
        let state = guard
            .as_ref()
            .ok_or_else(|| "Engine chưa được khởi tạo".to_string())?;
        state.engine.macro_table.to_evkey_text(true)
    };
    write_atomic(&dir.join("macros.txt"), evkey_text.as_bytes())
}

/// Sao lưu `macros.txt` thành `macros.txt.bak` nếu `macros.txt` đã tồn tại.
pub fn backup_macros_if_exists() -> Result<(), String> {
    let dir = config_dir().ok_or_else(|| "Không xác định được thư mục APPDATA".to_string())?;
    backup_macros_if_exists_in_dir(&dir)
}

fn backup_macros_if_exists_in_dir(dir: &Path) -> Result<(), String> {
    let macros_path = dir.join("macros.txt");
    if !macros_path.exists() {
        return Ok(());
    }
    let bytes = fs::read(&macros_path)
        .map_err(|e| format!("Không thể đọc macros.txt để sao lưu: {e}"))?;
    write_atomic(&dir.join("macros.txt.bak"), &bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Mutex;

    static TEST_GUARD: Mutex<()> = Mutex::new(());
    static TEST_SEQ: AtomicUsize = AtomicUsize::new(0);

    fn with_temp_env<F: FnOnce(&Path)>(f: F) {
        let _guard = TEST_GUARD.lock().unwrap_or_else(|e| e.into_inner());
        *SAVE_PENDING.lock().unwrap() = PendingSave::default();
        crate::app_mode::load_preferences(HashMap::new());
        crate::blacklist::set_automatic_exclusions(true);
        {
            let mut eng = crate::ENGINE.lock().unwrap_or_else(|e| e.into_inner());
            *eng = Some(crate::EngineState::new());
        }
        {
            if let Ok(mut hk) = crate::hotkey::HOTKEY_SETTINGS.lock() {
                *hk = crate::hotkey::HotkeySettings::default();
                crate::hotkey::sync_toggle_builtin(&hk);
            }
            if let Ok(mut list) = crate::blacklist::BLACKLIST.lock() {
                list.clear();
            }
            crate::blacklist::invalidate_cache();
        }
        let seq = TEST_SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "p3bt-config-test-{}-{}",
            std::process::id(),
            seq
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        f(&dir);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn obsolete_language_hotkey_messages_do_not_toggle_the_mode() {
        with_temp_env(|_| {
            use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
            use windows::Win32::UI::WindowsAndMessaging::WM_HOTKEY;

            for _ in 0..2 {
                // 9000 was the language toggle ID. Language switches now
                // happen in the hook before any UI notification is queued.
                unsafe { crate::wnd_proc(HWND::default(), WM_HOTKEY, WPARAM(9000), LPARAM(0)) };
                let engine = crate::ENGINE.lock().unwrap();
                let state = engine.as_ref().unwrap();
                assert!(state.viet_mode);
                assert!(state.startup_viet_mode);
            }
        });
    }

    #[test]
    fn automatic_exclusions_default_on_and_can_be_disabled_without_removing_manual_entries() {
        with_temp_env(|dir| {
            let path = dir.join("config.json");
            fs::write(&path, r#"{"blacklist":["notepad.exe","mstsc.exe"]}"#).unwrap();
            crate::blacklist::set_automatic_exclusions(false);
            load_from_dir(dir);
            assert!(crate::send::is_automatically_excluded("MSTSC.EXE"));

            crate::blacklist::set_automatic_exclusions(false);
            save_to_dir(dir);
            crate::blacklist::set_automatic_exclusions(true);
            load_from_dir(dir);

            assert!(!crate::send::is_automatically_excluded("mstsc.exe"));
            assert_eq!(crate::blacklist::is_excluded("notepad.exe"), Some(true));
            assert_eq!(crate::blacklist::is_excluded("mstsc.exe"), Some(true));

            crate::blacklist::set_automatic_exclusions(true);
            save_to_dir(dir);
            crate::blacklist::set_automatic_exclusions(false);
            load_from_dir(dir);
            assert!(crate::send::is_automatically_excluded("mstsc.exe"));
        });
    }

    #[test]
    fn per_app_modes_round_trip_and_legacy_defaults_to_empty() {
        with_temp_env(|dir| {
            let path = dir.join("config.json");
            let legacy = r#"{"input_method":2,"viet_mode":false}"#;
            fs::write(&path, legacy).unwrap();
            load_from_dir(dir);
            assert!(crate::app_mode::preferences().is_empty());
            assert_eq!(fs::read_to_string(&path).unwrap(), legacy);

            let editor = r"c:\apps\code.exe".to_owned();
            crate::app_mode::load_preferences([(editor.clone(), false)].into());
            save_to_dir(dir);
            crate::app_mode::load_preferences(Default::default());
            load_from_dir(dir);

            assert_eq!(crate::app_mode::preferences(), [(editor, false)].into());
            let saved: serde_json::Value =
                serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
            assert_eq!(saved["input_method"], 2);
            assert_eq!(saved["viet_mode"], false);
        });
    }

    #[test]
    fn pending_mode_save_survives_failure_and_flushes_latest_choice() {
        use std::os::windows::fs::OpenOptionsExt;

        with_temp_env(|dir| {
            let path = dir.join("config.json");
            let app = r"c:\apps\code.exe".to_owned();
            crate::app_mode::load_preferences([(app.clone(), true)].into());
            save_to_dir(dir);
            let previous = fs::read(&path).unwrap();

            // Allow readers while denying replacement of the original file.
            let hold = fs::OpenOptions::new().read(true).share_mode(1).open(&path).unwrap();
            assert_eq!(crate::app_mode::toggle_for_target(Some(app.clone())), Some(false));
            assert!(mark_save_pending());
            flush_pending_to_dir(dir);
            assert_eq!(fs::read(&path).unwrap(), previous);
            assert!(!crate::ENGINE.lock().unwrap().as_ref().unwrap().viet_mode);
            drop(hold);

            assert_eq!(crate::app_mode::toggle_for_target(Some(app.clone())), Some(true));
            assert!(mark_save_pending());
            assert_eq!(crate::app_mode::toggle_for_target(Some(app.clone())), Some(false));
            assert!(!mark_save_pending());
            std::thread::scope(|scope| {
                scope.spawn(|| {
                    crate::ENGINE.lock().unwrap().as_mut().unwrap().output_charset = 3;
                    save_to_dir(dir);
                });
                flush_pending_to_dir(dir);
            });
            let saved: ConfigFile = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
            assert_eq!(saved.app_modes, [(app, false)].into());
            assert_eq!(saved.output_charset, 3);
            assert!(!SAVE_PENDING.lock().unwrap().dirty);
        });
    }

    #[test]
    fn startup_and_focus_restoration_do_not_schedule_a_save() {
        with_temp_env(|dir| {
            let path = dir.join("config.json");
            let original = r#"{"viet_mode":false,"app_modes":{"editor":false}}"#;
            fs::write(&path, original).unwrap();
            load_from_dir(dir);
            crate::app_mode::reconcile_target(Some("editor".into()));
            crate::app_mode::reconcile_target(Some("browser".into()));
            assert!(crate::ENGINE.lock().unwrap().as_ref().unwrap().viet_mode);
            flush_pending_to_dir(dir);
            assert_eq!(fs::read_to_string(&path).unwrap(), original);
            assert_eq!(crate::app_mode::preferences(), [("editor".into(), false)].into());
        });
    }

    #[test]
    fn test_automatic_mode_change_does_not_replace_startup_setting_on_save() {
        with_temp_env(|dir| {
            fs::write(dir.join("config.json"), r#"{"viet_mode":false}"#).unwrap();
            load_from_dir(dir);
            {
                let mut engine = crate::ENGINE.lock().unwrap();
                let state = engine.as_mut().unwrap();
                state.viet_mode = true;
                state.engine.set_viet_mode(true);
            }
            save_to_dir(dir);
            let saved: serde_json::Value = serde_json::from_slice(&fs::read(dir.join("config.json")).unwrap()).unwrap();
            assert_eq!(saved["viet_mode"], false);
        });
    }

    #[test]
    fn test_legacy_admin_key_ignored() {
        with_temp_env(|dir| {
            let admin_key = concat!("run_as", "_admin");
            let legacy = format!("{{\n  \"input_method\": 2,\n  \"{admin_key}\": true\n}}\n");
            fs::write(dir.join("config.json"), &legacy).unwrap();
            load_from_dir(dir);
            let eng = crate::ENGINE.lock().unwrap();
            assert_eq!(eng.as_ref().unwrap().input_method, 2);
            let serialized = fs::read_to_string(dir.join("config.json")).unwrap();
            assert!(!serialized.contains(admin_key));
        });
    }

    #[test]
    fn test_migrate_legacy_config_json() {
        with_temp_env(|dir| {
            let admin_key = concat!("run_as", "_admin");
            let legacy_json = format!(
                r#"{{
  "input_method": 0,
  "output_charset": 1,
  "viet_mode": false,
  "spell_check": true,
  "free_marking": true,
  "modern_style": true,
  "ede_mode": false,
  "macro_enabled": true,
  "{admin_key}": true,
  "macros": [{{"key": "q", "value": "say \"hi\""}}],
  "conv_from": 20,
  "conv_to": 1,
  "toggle_vk": 0,
  "toggle_mods": 0,
  "conv_hotkey_vk": 66,
  "conv_hotkey_mod": 2,
  "cs_hotkeys": [{{"k": "cs", "cs": 20, "vk": 65, "mods": 3}}],
  "blacklist": ["notepad.exe", "cmd.exe"],
  "app_charsets": {{"word.exe": 1}}
}}"#
            );
            fs::write(dir.join("config.json"), &legacy_json).unwrap();

            load_from_dir(dir);

            assert!(dir.join("config.json.bak").exists());
            assert_eq!(fs::read_to_string(dir.join("config.json.bak")).unwrap(), legacy_json);
            assert!(dir.join("macros.txt").exists());

            let rewritten = fs::read_to_string(dir.join("config.json")).unwrap();
            assert!(!rewritten.contains("\"macros\""));
            assert!(!rewritten.contains(admin_key));
            assert!(!rewritten.contains("\"ede_mode\""));
            assert!(!rewritten.contains("\"conv_from\""));
            assert!(!rewritten.contains("\"hk_conv_vk\""));
            assert!(!rewritten.contains("\"conv_hotkey_vk\""));
            assert!(!rewritten.contains("\"app_charsets\""));
            let val: serde_json::Value = serde_json::from_str(&rewritten).unwrap();
            assert_eq!(val["input_method"], serde_json::json!(0));
            assert_eq!(val["viet_mode"], serde_json::Value::Bool(false));
            assert_eq!(val["macro_enabled"], serde_json::Value::Bool(true));

            let eng = crate::ENGINE.lock().unwrap();
            let s = eng.as_ref().unwrap();
            assert_eq!(s.input_method, 0);
            assert!(!s.viet_mode);
            assert!(s.macro_enabled);
            assert!(!s.engine.options.auto_non_vn_restore);
            assert_eq!(s.engine.macro_table.lookup("q"), Some("say \"hi\""));

            let hk = crate::hotkey::HOTKEY_SETTINGS.lock().unwrap();
            assert_eq!(hk.custom.len(), 1);
            assert_eq!(hk.custom[0].vk, 65);
            assert!(crate::hotkey::is_toggle_builtin());
        });
    }

    #[test]
    fn test_v4_defaults_and_legacy_im_normalization() {
        with_temp_env(|dir| {
            // Missing config.json -> default input_method is 1 (SimpleTelex)
            assert_eq!(ConfigFile::default().input_method, 1);
            load_from_dir(dir);
            assert_eq!(crate::ENGINE.lock().unwrap().as_ref().unwrap().input_method, 1);

            // Legacy VIQR input_method (3) and obsolete Im hotkeys (id=3, id=4) heal to 1 and rewrite
            let old_cfg = r#"{
  "input_method": 3,
  "custom_hotkeys": [
    {"k": "im", "id": 3, "vk": 65, "mods": 2},
    {"k": "im", "id": 4, "vk": 66, "mods": 2},
    {"k": "im", "id": 0, "vk": 67, "mods": 2}
  ]
}"#;
            fs::write(dir.join("config.json"), old_cfg).unwrap();
            load_from_dir(dir);

            {
                let eng = crate::ENGINE.lock().unwrap();
                let s = eng.as_ref().unwrap();
                assert_eq!(s.input_method, 1);
                assert_eq!(
                    s.engine.input.get_im(),
                    phong_3_bao_tap_engine::InputMethod::SimpleTelex
                );
            }
            {
                let hk = crate::hotkey::HOTKEY_SETTINGS.lock().unwrap();
                assert_eq!(hk.custom.len(), 1);
                assert_eq!(hk.custom[0].kind, crate::hotkey::HkKind::Im);
                assert_eq!(hk.custom[0].id, 0);
                assert_eq!(hk.custom[0].vk, 67);
            }
            let rewritten = fs::read_to_string(dir.join("config.json")).unwrap();
            let parsed: serde_json::Value = serde_json::from_str(&rewritten).unwrap();
            assert_eq!(parsed["input_method"], serde_json::json!(1));
            assert_eq!(parsed["custom_hotkeys"].as_array().unwrap().len(), 1);
        });
    }

    #[test]
    fn test_apply_config_syncs_toggle_is_builtin_cache() {
        with_temp_env(|dir| {
            assert!(crate::hotkey::is_toggle_builtin());
            fs::write(
                dir.join("config.json"),
                "{\n  \"toggle_vk\": 90,\n  \"toggle_mods\": 1\n}\n",
            )
            .unwrap();
            load_from_dir(dir);
            assert!(!crate::hotkey::is_toggle_builtin());

            fs::write(
                dir.join("config.json"),
                "{\n  \"toggle_vk\": 0,\n  \"toggle_mods\": 0\n}\n",
            )
            .unwrap();
            load_from_dir(dir);
            assert!(crate::hotkey::is_toggle_builtin());
        });
    }

    #[test]
    fn test_migrate_empty_macros_strips_key_without_creating_macros_txt() {
        with_temp_env(|dir| {
            let admin_key = concat!("run_as", "_admin");
            let legacy_json = format!(
                r#"{{
  "viet_mode": true,
  "{admin_key}": false,
  "macros": []
}}"#
            );
            fs::write(dir.join("config.json"), &legacy_json).unwrap();

            load_from_dir(dir);

            assert!(dir.join("config.json.bak").exists());
            assert!(!dir.join("macros.txt").exists());
            let rewritten = fs::read_to_string(dir.join("config.json")).unwrap();
            assert!(!rewritten.contains("\"macros\""));
            assert!(!rewritten.contains(admin_key));
        });
    }

    #[test]
    fn bundled_macros_are_loaded_only_when_no_local_table_exists() {
        with_temp_env(|dir| {
            load_from_dir(dir);
            let engine = crate::ENGINE.lock().unwrap();
            let table = &engine.as_ref().unwrap().engine.macro_table;
            assert!(!table.is_empty());
            drop(engine);

            let path = dir.join("macros.txt");
            fs::write(&path, "").unwrap();
            load_from_dir(dir);
            let engine = crate::ENGINE.lock().unwrap();
            assert!(engine.as_ref().unwrap().engine.macro_table.is_empty());
            assert!(fs::read(&path).unwrap().is_empty());
        });
    }

    #[test]
    fn test_save_to_dir_does_not_overwrite_macros_txt() {
        with_temp_env(|dir| {
            let sentinel = b"\xef\xbb\xbf<<custom>>\nabc||def\n".to_vec();
            fs::write(dir.join("macros.txt"), &sentinel).unwrap();

            save_to_dir(dir);

            assert_eq!(fs::read(dir.join("macros.txt")).unwrap(), sentinel);
            let cfg = fs::read_to_string(dir.join("config.json")).unwrap();
            assert!(!cfg.contains("\"macros\""));
            let parsed: serde_json::Value = serde_json::from_str(&cfg).unwrap();
            assert!(parsed.get("viet_mode").is_some());
        });
    }

    #[test]
    fn test_save_macros_to_dir_atomic_evkey_format() {
        with_temp_env(|dir| {
            {
                let mut eng = crate::ENGINE.lock().unwrap();
                let s = eng.as_mut().unwrap();
                assert!(s.engine.macro_table.add("tphcm", "Thành phố Hồ Chí Minh"));
            }

            save_macros_to_dir(dir).unwrap();

            let bytes = fs::read(dir.join("macros.txt")).unwrap();
            let text = decode_evkey_bytes(&bytes).unwrap();
            let mut reloaded = MacroTable::new();
            let stats = reloaded.load_from_evkey(&text);
            assert_eq!(stats.imported, 1);
            assert_eq!(reloaded.lookup("tphcm"), Some("Thành phố Hồ Chí Minh"));

            let leftovers: Vec<_> = fs::read_dir(dir)
                .unwrap()
                .filter_map(|e| e.ok())
                .filter(|e| e.file_name().to_string_lossy().contains(".tmp"))
                .collect();
            assert!(leftovers.is_empty());

            // Kiểm tra backup_macros_if_exists_in_dir
            backup_macros_if_exists_in_dir(dir).unwrap();
            assert_eq!(fs::read(dir.join("macros.txt.bak")).unwrap(), bytes);
        });
    }

    #[test]
    fn test_backup_macros_skipped_when_missing() {
        with_temp_env(|dir| {
            backup_macros_if_exists_in_dir(dir).unwrap();
            assert!(!dir.join("macros.txt.bak").exists());
        });
    }

    #[test]
    fn test_upgrade_preserves_pre_v5_config_and_macros_txt() {
        with_temp_env(|dir| {
            let pre_v5_cfg = r#"{
  "input_method": 0,
  "output_charset": 1,
  "viet_mode": false,
  "spell_check": false,
  "free_marking": false,
  "modern_style": false,
  "macro_enabled": true,
  "toggle_vk": 90,
  "toggle_mods": 1,
  "custom_hotkeys": [
    { "k": "cs", "id": 20, "vk": 84, "mods": 3 }
  ],
  "blacklist": ["notepad.exe"],
  "unknown_v4_field": 123
}
"#;
            let custom_macros = b"\xef\xbb\xbf<<custom>>\nvn||Vietnam\ntphcm||Th\xc3\xa0nh ph\xe1\xbb\x91 H\xe1\xbb\x93 Ch\xc3\xad Minh\n".to_vec();
            fs::write(dir.join("config.json"), pre_v5_cfg).unwrap();
            fs::write(dir.join("macros.txt"), &custom_macros).unwrap();

            load_from_dir(dir);

            {
                let eng = crate::ENGINE.lock().unwrap();
                let s = eng.as_ref().unwrap();
                assert_eq!(s.input_method, 0);
                assert!(!s.viet_mode);
                assert!(s.macro_enabled);
                assert_eq!(s.engine.macro_table.lookup("vn"), Some("Vietnam"));
                assert_eq!(
                    s.engine.macro_table.lookup("tphcm"),
                    Some("Thành phố Hồ Chí Minh")
                );
            }
            {
                let bl = crate::blacklist::BLACKLIST.lock().unwrap();
                assert_eq!(*bl, vec!["notepad.exe".to_string()]);
            }

            save_to_dir(dir);

            assert_eq!(fs::read(dir.join("macros.txt")).unwrap(), custom_macros);
            let saved: serde_json::Value =
                serde_json::from_str(&fs::read_to_string(dir.join("config.json")).unwrap()).unwrap();
            assert_eq!(saved["input_method"], serde_json::json!(0));
            assert_eq!(saved["viet_mode"], serde_json::json!(false));
            assert_eq!(saved["macro_enabled"], serde_json::json!(true));
            assert_eq!(saved["toggle_vk"], serde_json::json!(90));
            assert_eq!(saved["blacklist"], serde_json::json!(["notepad.exe"]));
        });
    }

    #[test]
    fn test_corrupt_config_json_backed_up_and_load_guard() {
        with_temp_env(|dir| {
            LOADED.store(false, Ordering::Release);
            assert!(!can_schedule_save());

            let corrupt = b"{not-valid-json";
            let custom_macros = b"vn||Vietnam\n";
            fs::write(dir.join("config.json"), corrupt).unwrap();
            fs::write(dir.join("macros.txt"), custom_macros).unwrap();

            load_from_dir(dir);

            assert!(can_schedule_save());
            assert_eq!(fs::read(dir.join("config.json.corrupt")).unwrap(), corrupt);
            assert_eq!(fs::read(dir.join("macros.txt")).unwrap(), custom_macros);
            let eng = crate::ENGINE.lock().unwrap();
            let s = eng.as_ref().unwrap();
            assert_eq!(s.engine.macro_table.lookup("vn"), Some("Vietnam"));
        });
    }
}
