#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn restores_seeded_modes_and_defaults_without_learning() {
        let mut modes = AppModes::default();
        modes.preferences.insert(r"c:\apps\code.exe".into(), false);
        assert_eq!(
            modes.activate(Some(r"c:\apps\code.exe".into())),
            Some(false)
        );
        assert_eq!(modes.activate(Some(r"d:\apps\code.exe".into())), Some(true));
        assert_eq!(modes.preferences.len(), 1);
        assert_eq!(
            modes.activate(Some(r"c:\apps\code.exe".into())),
            Some(false)
        );
    }

    #[test]
    fn explicit_switch_targets_only_current_eligible_app() {
        let mut modes = AppModes::default();
        modes.activate(Some("code".into()));
        modes.learn(Some("code".into()), false);
        modes.activate(None);
        modes.learn(None, true);
        assert_eq!(modes.preferences.get("code"), Some(&false));
        assert_eq!(modes.preferences.len(), 1);
    }

    #[test]
    fn repeated_or_stale_notification_does_not_override_manual_switch() {
        let mut modes = AppModes::default();
        modes.activate(Some("first".into()));
        modes.activate(Some("second".into()));
        modes.learn(Some("second".into()), false);
        // A callback reconciles the actual current foreground, not its stale payload.
        assert_eq!(modes.activate(Some("second".into())), None);
        modes.activate(Some("first".into()));
        assert_eq!(modes.activate(Some("second".into())), Some(false));
    }

    #[test]
    fn exclusion_and_identity_use_full_path_not_pid_or_basename() {
        let path = r"C:\Apps\Code.exe";
        assert_eq!(
            eligible_identity(Some(path), false, Some(false), false),
            Some(path.to_lowercase())
        );
        assert_ne!(
            eligible_identity(Some(path), false, Some(false), false),
            eligible_identity(Some(r"D:\Other\Code.exe"), false, Some(false), false)
        );
        assert_eq!(eligible_identity(None, false, Some(false), false), None);
        assert_eq!(
            eligible_identity(Some("Code.exe"), false, Some(false), false),
            None
        );
        assert_eq!(
            eligible_identity(Some(path), true, Some(false), false),
            None
        );
        assert_eq!(
            eligible_identity(Some(path), false, Some(true), false),
            None
        );
        assert_eq!(eligible_identity(Some(path), false, None, false), None);
        assert_eq!(
            eligible_identity(Some(path), false, Some(false), true),
            None
        );
    }
}
use std::collections::HashMap;
use std::sync::Mutex;
use windows::Win32::Foundation::{HMODULE, HWND};
use windows::Win32::UI::Accessibility::{SetWinEventHook, UnhookWinEvent, HWINEVENTHOOK};
use windows::Win32::UI::WindowsAndMessaging::{
    GetForegroundWindow, GetWindowThreadProcessId, EVENT_SYSTEM_FOREGROUND, WINEVENT_OUTOFCONTEXT,
};

#[derive(Default)]
struct AppModes {
    current: Option<String>,
    preferences: HashMap<String, bool>,
}

impl AppModes {
    fn activate(&mut self, target: Option<String>) -> Option<bool> {
        if self.current == target {
            return None;
        }
        self.current = target;
        self.current
            .as_ref()
            .map(|id| *self.preferences.get(id).unwrap_or(&true))
    }

    fn learn(&mut self, target: Option<String>, mode: bool) {
        if let Some(id) = target {
            self.preferences.insert(id, mode);
        }
    }
}

static MODES: std::sync::LazyLock<Mutex<AppModes>> =
    std::sync::LazyLock::new(|| Mutex::new(AppModes::default()));

static IDENTITY_CACHE: Mutex<Option<(isize, u32, String)>> = Mutex::new(None);

fn eligible_identity(
    path: Option<&str>,
    is_self: bool,
    blacklisted: Option<bool>,
    is_vm: bool,
) -> Option<String> {
    let path = path?;
    if !std::path::Path::new(path).is_absolute() || is_self || blacklisted != Some(false) || is_vm {
        return None;
    }
    Some(path.to_lowercase())
}

fn target() -> Option<String> {
    let hwnd = unsafe { GetForegroundWindow() };
    let mut pid = 0;
    unsafe {
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
    }
    if pid == 0 {
        return None;
    }
    let mut cache = IDENTITY_CACHE.lock().ok()?;
    let path = match cache.as_ref() {
        Some((cached_hwnd, cached_pid, path))
            if *cached_hwnd == hwnd.0 as isize && *cached_pid == pid =>
        {
            path.clone()
        }
        _ => {
            let (path, resolved_pid) = crate::blacklist::path_from_hwnd(hwnd)?;
            if resolved_pid != pid {
                return None;
            }
            *cache = Some((hwnd.0 as isize, pid, path.clone()));
            path
        }
    };
    drop(cache);
    let name = path.rsplit(['\\', '/']).next()?;
    if name.is_empty() || unsafe { GetForegroundWindow() } != hwnd {
        return None;
    }
    eligible_identity(
        Some(&path),
        pid == unsafe { windows::Win32::System::Threading::GetCurrentProcessId() },
        crate::blacklist::is_excluded(name),
        crate::send::is_vm_executable(name),
    )
}

fn apply(mode: bool) {
    if let Ok(mut guard) = crate::ENGINE.lock() {
        if let Some(state) = guard.as_mut() {
            if state.viet_mode != mode {
                state.viet_mode = mode;
                state.engine.set_viet_mode(mode);
                state.engine.reset();
                crate::hook::request_icon_refresh();
            }
        }
    }
}

/// Reconcile with the current foreground rather than a potentially stale event payload.
pub fn reconcile() {
    let current = target();
    if let Ok(mut modes) = MODES.lock() {
        if let Some(mode) = modes.activate(current) {
            apply(mode);
        }
    }
}

pub fn keyboard_toggle() -> Option<bool> {
    let current = target();
    let mut modes = MODES.lock().ok()?;
    if let Some(mode) = modes.activate(current.clone()) {
        apply(mode);
    }
    let mut guard = crate::ENGINE.lock().ok()?;
    let state = guard.as_mut()?;
    state.toggle_viet_mode();
    let mode = state.viet_mode;
    modes.learn(current, mode);
    Some(mode)
}

/// WM_HOTKEY has no foreground identity; a delayed message must not teach
/// whichever application happens to be active when it is dispatched.
pub fn unattributed_toggle() -> Option<bool> {
    let mut guard = crate::ENGINE.lock().ok()?;
    let state = guard.as_mut()?;
    state.toggle_viet_mode();
    Some(state.viet_mode)
}

unsafe extern "system" fn foreground_event(
    _: HWINEVENTHOOK,
    _: u32,
    _: HWND,
    _: i32,
    _: i32,
    _: u32,
    _: u32,
) {
    crate::send::update_backspace_method();
    reconcile();
}

pub fn install_observer() -> HWINEVENTHOOK {
    unsafe {
        SetWinEventHook(
            EVENT_SYSTEM_FOREGROUND,
            EVENT_SYSTEM_FOREGROUND,
            HMODULE::default(),
            Some(foreground_event),
            0,
            0,
            WINEVENT_OUTOFCONTEXT,
        )
    }
}

pub fn uninstall_observer(hook: HWINEVENTHOOK) {
    unsafe {
        let _ = UnhookWinEvent(hook);
    }
}
