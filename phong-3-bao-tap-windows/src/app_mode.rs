#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn captured_tray_target_is_invalidated_by_same_tick_or_later_external_activation() {
        let mut capture = TrayCapture::new(Some("editor".into()), 100);
        capture.observe(99, true);
        assert_eq!(capture.target(Some("editor"), false), Some("editor"));
        capture.observe(101, false);
        assert_eq!(capture.target(None, true), Some("editor"));
        capture.observe(100, true);
        assert_eq!(capture.target(None, true), None);
        assert!(AppModes::default().tray_choice(&capture, None, true).is_none());
        capture.observe(103, true);
        assert_eq!(capture.target(Some("editor"), false), None);
        assert_eq!(TrayCapture::new(None, 100).target(None, true), None);
    }

    #[test]
    fn tray_choice_checks_live_foreground_before_delayed_activation_arrives() {
        let mut modes = AppModes::default();
        modes.learn(Some("editor".into()), false);
        modes.learn(Some("browser".into()), true);
        let capture = TrayCapture::new(Some("editor".into()), 100);

        assert!(modes.tray_choice(&capture, Some("browser"), false).is_none());
        assert!(modes.tray_choice(&capture, None, false).is_none());
        assert_eq!(modes.tray_choice(&capture, None, true), Some(("editor".into(), true)));
        assert_eq!(modes.preferences, [("editor".into(), false), ("browser".into(), true)].into());
    }

    #[test]
    fn tray_capture_invalidates_after_timestamp_wraparound() {
        let mut capture = TrayCapture::new(Some("editor".into()), u32::MAX);
        capture.observe(0, true);
        assert_eq!(capture.target(None, true), None);
    }

    #[test]
    fn tray_choice_changes_only_captured_app_and_next_keyboard_choice_replaces_it() {
        let mut modes = AppModes::default();
        modes.learn(Some("editor".into()), false);
        modes.learn(Some("browser".into()), true);
        let capture = TrayCapture::new(Some("editor".into()), 100);
        let (target, choice) = modes.tray_choice(&capture, Some("editor"), false).unwrap();
        modes.learn(Some(target.clone()), choice);
        assert_eq!(modes.preferences.get("editor"), Some(&true));
        assert_eq!(modes.preferences.get("browser"), Some(&true));
        modes.learn(Some(target), false);
        assert_eq!(modes.preferences.get("editor"), Some(&false));
    }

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
    fn stale_notification_uses_live_foreground_after_newer_activation_and_switch() {
        let mut modes = AppModes::default();
        let first = Some("first".to_owned());
        let second = Some("second".to_owned());
        modes.learn(first.clone(), false);
        assert_eq!(modes.activate(first.clone()), Some(false));
        assert_eq!(modes.activate(second.clone()), Some(true));

        // A late callback for the first app reconciles the live foreground.
        assert_eq!(modes.activate(second.clone()), None);
        assert_eq!(modes.current, second);
        modes.learn(second.clone(), false);
        assert_eq!(modes.activate(second.clone()), None);
        assert_eq!(modes.activate(first), Some(false));
        assert_eq!(modes.activate(second), Some(false));
    }

    #[test]
    fn executable_identity_restores_the_choice_after_reopening_an_app() {
        let mut modes = AppModes::default();
        let original = eligible_identity(Some(r"C:\Apps\Code.exe"), false, Some(false), false);
        assert_eq!(modes.activate(original.clone()), Some(true));
        modes.learn(original, false);

        let browser = eligible_identity(Some(r"C:\Apps\Firefox.exe"), false, Some(false), false);
        assert_eq!(modes.activate(browser), Some(true));

        let reopened = eligible_identity(Some(r"c:\apps\CODE.EXE"), false, Some(false), false);
        assert_eq!(modes.activate(reopened), Some(false));
        assert_eq!(modes.preferences.len(), 1);
    }

    #[test]
    fn excluded_foregrounds_neither_restore_nor_replace_a_learned_choice() {
        let path = Some(r"C:\Apps\Code.exe");
        let editor = eligible_identity(path, false, Some(false), false);
        let mut modes = AppModes::default();
        modes.learn(editor.clone(), false);

        for (context, target) in [
            (
                "settings",
                eligible_identity(path, true, Some(false), false),
            ),
            (
                "unidentified",
                eligible_identity(None, false, Some(false), false),
            ),
            ("ambiguous", eligible_identity(path, false, None, false)),
            ("blacklisted", eligible_identity(path, false, Some(true), false)),
            ("VM/RDP", eligible_identity(path, false, Some(false), true)),
        ] {
            assert_eq!(modes.activate(editor.clone()), Some(false));
            assert_eq!(modes.activate(target.clone()), None, "{context}");
            modes.learn(target, true);
        }
        assert_eq!(modes.activate(editor), Some(false));
        assert_eq!(modes.preferences.len(), 1);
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

struct TrayCapture {
    target: Option<String>,
    tick: u32,
}

impl TrayCapture {
    fn new(target: Option<String>, tick: u32) -> Self { Self { target, tick } }
    fn observe(&mut self, tick: u32, external: bool) {
        // Foreground and mouse events can arrive with the same millisecond timestamp.
        if external && (tick.wrapping_sub(self.tick) as i32) >= 0 {
            self.target = None;
        }
    }
    fn target(&self, foreground: Option<&str>, tray_owns_focus: bool) -> Option<&str> {
        let target = self.target.as_deref()?;
        (tray_owns_focus || foreground == Some(target)).then_some(target)
    }
}

static TRAY_CAPTURE: Mutex<Option<TrayCapture>> = Mutex::new(None);

pub fn capture_tray_target(tick: u32) {
    if let Ok(mut capture) = TRAY_CAPTURE.lock() {
        *capture = Some(TrayCapture::new(target(), tick));
    }
}

pub fn cancel_tray_target() {
    if let Ok(mut capture) = TRAY_CAPTURE.lock() { *capture = None; }
}

pub fn tray_toggle() -> Option<bool> {
    let captured = TRAY_CAPTURE.lock().ok()?.take()?;
    let foreground = unsafe { GetForegroundWindow() };
    let tray_owns_focus = is_tray_foreground(foreground);
    let foreground_target = if tray_owns_focus { None } else { target_for_window(foreground) };
    let mut modes = MODES.lock().ok()?;
    let (target, mode) = modes.tray_choice(&captured, foreground_target.as_deref(), tray_owns_focus)?;
    let mut guard = crate::ENGINE.lock().ok()?;
    let state = guard.as_mut()?;
    if unsafe { GetForegroundWindow() } != foreground {
        return None;
    }
    // The captured app's mode remains the source even when the menu owns focus.
    let prior = !mode;
    if state.viet_mode != prior {
        state.viet_mode = prior;
        state.engine.set_viet_mode(prior);
    }
    state.toggle_viet_mode();
    modes.learn(Some(target), mode);
    Some(mode)
}

impl AppModes {
    fn tray_choice(
        &self,
        capture: &TrayCapture,
        foreground: Option<&str>,
        tray_owns_focus: bool,
    ) -> Option<(String, bool)> {
        let target = capture.target(foreground, tray_owns_focus)?.to_owned();
        let mode = !self.preferences.get(&target).copied().unwrap_or(true);
        Some((target, mode))
    }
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

pub fn load_preferences(preferences: HashMap<String, bool>) {
    if let Ok(mut modes) = MODES.lock() {
        *modes = AppModes { preferences, ..AppModes::default() };
    }
}

pub fn preferences() -> HashMap<String, bool> {
    MODES.lock().unwrap_or_else(|err| err.into_inner()).preferences.clone()
}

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
    target_for_window(unsafe { GetForegroundWindow() })
}

fn target_for_window(hwnd: HWND) -> Option<String> {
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
        crate::send::is_automatically_excluded(name),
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
    reconcile_target(target());
}

pub(crate) fn reconcile_target(current: Option<String>) {
    if let Ok(mut modes) = MODES.lock() {
        if let Some(mode) = modes.activate(current) {
            apply(mode);
        }
    }
}

pub fn keyboard_toggle() -> Option<bool> {
    cancel_tray_target();
    toggle_for_target(target())
}

pub(crate) fn toggle_for_target(current: Option<String>) -> Option<bool> {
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

fn is_tray_foreground(hwnd: HWND) -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{GetClassNameW, GetShellWindow};

    let mut pid = 0;
    unsafe {
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if pid == windows::Win32::System::Threading::GetCurrentProcessId() {
            return true;
        }
        let mut shell_pid = 0;
        GetWindowThreadProcessId(GetShellWindow(), Some(&mut shell_pid));
        if pid == 0 || pid != shell_pid {
            return false;
        }
        let mut class = [0u16; 128];
        let len = GetClassNameW(hwnd, &mut class);
        let class = String::from_utf16_lossy(&class[..len.max(0) as usize]);
        matches!(class.as_str(), "Shell_TrayWnd" | "Shell_SecondaryTrayWnd" | "NotifyIconOverflowWindow")
    }
}

unsafe extern "system" fn foreground_event(
    _: HWINEVENTHOOK,
    _: u32,
    event_hwnd: HWND,
    _: i32,
    _: i32,
    _: u32,
    event_time: u32,
) {
    if let Ok(mut capture) = TRAY_CAPTURE.lock() {
        if let Some(capture) = capture.as_mut() {
            capture.observe(event_time, !is_tray_foreground(event_hwnd));
        }
    }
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
