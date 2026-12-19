#![windows_subsystem = "windows"]

mod blacklist;
mod app_mode;
mod config;
pub mod debug_log;
mod gui;
mod hook;
mod hotkey;
mod macro_gui;
mod osd;
mod tray;
mod send;
mod ui_win32;

use std::sync::Mutex;
use phong_3_bao_tap_engine::charset::try_cs_name;
use phong_3_bao_tap_engine::input::im_name;
use phong_3_bao_tap_engine::{Engine, InputMethod, Options};

use windows::Win32::UI::WindowsAndMessaging::*;
use windows::Win32::Foundation::*;
use windows::core::*;

/// Tin nhắn tuỳ chỉnh cho lệnh menu tray
pub const WM_P3BT_TRAY: u32 = WM_USER + 2;

/// Giá trị đánh dấu phím do Phong 3 Bão Táp tự inject ("P3BT")
pub const P3BT_INJECTED_TAG: usize = 0x50334254;

/// Tin nhắn mở cửa sổ cấu hình (từ instance thứ 2)
pub const WM_P3BT_SHOW_CONFIG: u32 = WM_USER + 3;

/// Tin nhắn cập nhật icon tray khi chuyển chế độ (qua PostThreadMessageW)
pub const WM_P3BT_UPDATE_ICON: u32 = WM_USER + 4;

/// Tin nhắn đăng ký lại phím tắt (chạy trên thread chính)
pub const WM_P3BT_REREGISTER_HOTKEYS: u32 = WM_USER + 5;

/// Trạng thái engine toàn cục, bảo vệ bởi mutex
pub static ENGINE: Mutex<Option<EngineState>> = Mutex::new(None);

pub struct EngineState {
    pub engine: Engine,
    pub input_method: i32,
    pub output_charset: i32,
    pub viet_mode: bool,
    pub startup_viet_mode: bool,
    pub spell_check: bool,
    pub free_marking: bool,
    pub modern_style: bool,
    pub macro_enabled: bool,
}

impl EngineState {
    pub(crate) fn new() -> Self {
        let mut engine = Engine::new();
        engine.set_input_method(InputMethod::SimpleTelex);
        engine.set_viet_mode(true);
        engine.options = Options {
            free_marking: true,
            modern_style: true,
            spell_check_enabled: true,
            auto_non_vn_restore: false,
            macro_enabled: false,
            strict_spell_check: false,
        };

        Self {
            engine,
            input_method: 1,
            output_charset: 1,
            viet_mode: true,
            startup_viet_mode: true,
            spell_check: true,
            free_marking: true,
            modern_style: true,
            macro_enabled: false,
        }
    }

    pub fn set_input_method(&mut self, im: i32) {
        let (normalized_id, method) = match im {
            0 => (0, InputMethod::Telex),
            1 => (1, InputMethod::SimpleTelex),
            2 => (2, InputMethod::Vni),
            _ => {
                crate::dlog!("[engine] fallback unsupported input_method={} -> 1 (SimpleTelex)", im);
                (1, InputMethod::SimpleTelex)
            }
        };
        self.input_method = normalized_id;
        self.engine.set_input_method(method);
    }

    pub fn toggle_viet_mode(&mut self) {
        self.viet_mode = !self.viet_mode;
        self.startup_viet_mode = self.viet_mode;
        self.engine.set_viet_mode(self.viet_mode);
        self.engine.reset();
    }

    pub fn sync_options(&mut self) {
        self.engine.options.free_marking = self.free_marking;
        self.engine.options.modern_style = self.modern_style;
        self.engine.options.spell_check_enabled = self.spell_check;
        self.engine.options.macro_enabled = self.macro_enabled;
    }
}

fn main() {
    // Kiểm tra instance duy nhất qua named mutex (gọi thẳng kernel32)
    let mutex_name = w!("Global\\Phong3BaoTapInputMethod");
    let already_running;
    unsafe {
        #[link(name = "kernel32")]
        extern "system" {
            fn CreateMutexW(
                lp_mutex_attributes: *const std::ffi::c_void,
                b_initial_owner: i32,
                lp_name: *const u16,
            ) -> *mut std::ffi::c_void;
        }
        let handle = CreateMutexW(std::ptr::null(), 1, mutex_name.as_ptr());
        if handle.is_null() {
            return;
        }
        already_running = windows::Win32::Foundation::GetLastError() == ERROR_ALREADY_EXISTS;
    }

    // Nếu đã chạy, báo instance hiện tại mở cửa sổ cấu hình
    if already_running {
        unsafe {
            if let Ok(hwnd) = FindWindowW(w!("Phong3BaoTapHiddenWindow"), w!("Phong 3 Bão Táp")) {
                let _ = PostMessageW(hwnd, WM_P3BT_SHOW_CONFIG, WPARAM(0), LPARAM(0));
            }
        }
        return;
    }

    // Khởi tạo debug log (chỉ có trong bản build `--features debug_hook`)
    #[cfg(feature = "debug_hook")]
    debug_log::init();
    dlog!("=== Phong 3 Bao Tap started ===");

    // Khởi tạo engine
    *ENGINE.lock().unwrap_or_else(|e| e.into_inner()) = Some(EngineState::new());

    // Tải cài đặt đã lưu
    config::load();

    let foreground_observer = app_mode::install_observer();
    send::update_backspace_method();
    app_mode::reconcile();

    // Tạo cửa sổ ẩn cho message pump
    let hwnd = create_hidden_window();
    if hwnd == HWND::default() {
        return;
    }

    // Cài đặt hook bàn phím
    let hook = hook::install_hook();
    if hook.is_err() {
        return;
    }

    // Tạo biểu tượng khay hệ thống
    {
        let viet_mode = ENGINE.lock().ok()
            .and_then(|g| g.as_ref().map(|s| s.viet_mode))
            .unwrap_or(true);
        tray::create_tray_icon(hwnd, viet_mode);
    }

    // Đăng ký phím tắt đã lưu (bật/tắt + chuyển mã)
    hotkey::register_hotkeys(hwnd);

    // Timer cài đặt lại hook định kỳ (mỗi 5 giây).
    // Phòng trường hợp Windows gỡ hook do callback vượt thời gian cho phép
    // (LowLevelHooksTimeout). Đây là lỗi phổ biến trên trình duyệt nặng
    // như Facebook, khiến bộ gõ "mất tiếng" cho đến khi bật/tắt lại.
    const TIMER_HOOK_HEALTH: usize = 1;
    unsafe {
        SetTimer(hwnd, TIMER_HOOK_HEALTH, 5000, None);
    }

    // Hiện cửa sổ cấu hình lần chạy đầu
    gui::open_config_window();

    // Vòng lặp tin nhắn
    unsafe {
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, HWND::default(), 0, 0).as_bool() {
            if msg.message == WM_P3BT_UPDATE_ICON {
                let viet_mode = ENGINE.lock().ok()
                    .and_then(|g| g.as_ref().map(|s| s.viet_mode)).unwrap_or(true);
                tray::update_tray_icon(hwnd, viet_mode);
            }
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }

    // Dọn dẹp
    hook::uninstall_hook();
    app_mode::uninstall_observer(foreground_observer);
    tray::remove_tray_icon(hwnd);
}

fn create_hidden_window() -> HWND {
    unsafe {
        let class_name = w!("Phong3BaoTapHiddenWindow");
        let wc = WNDCLASSW {
            lpfnWndProc: Some(wnd_proc),
            lpszClassName: class_name,
            hInstance: windows::Win32::System::LibraryLoader::GetModuleHandleW(None)
                .unwrap_or_default()
                .into(),
            ..Default::default()
        };
        RegisterClassW(&wc);

        CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            class_name,
            w!("Phong 3 Bão Táp"),
            WINDOW_STYLE::default(),
            0, 0, 0, 0,
            None,
            None,
            wc.hInstance,
            None,
        )
        .unwrap_or_default()
    }
}

unsafe extern "system" fn wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_P3BT_TRAY => {
            tray::handle_tray_message(hwnd, lparam);
            LRESULT(0)
        }
        WM_P3BT_SHOW_CONFIG => {
            gui::open_config_window();
            LRESULT(0)
        }
        WM_P3BT_REREGISTER_HOTKEYS => {
            hotkey::unregister_hotkeys(hwnd);
            hotkey::register_hotkeys(hwnd);
            LRESULT(0)
        }
        WM_HOTKEY => {
            let id = wparam.0 as i32;
            if id == crate::hotkey::HOTKEY_ID_TOGGLE {
                if let Some(vm) = app_mode::unattributed_toggle() {
                        tray::update_tray_icon(hwnd, vm);
                        config::save();
                        osd::show(if vm { "Tiếng Việt" } else { "English" });
                }
            } else if let Some(ch) = crate::hotkey::custom_hotkey_for_id(id) {
                use crate::hotkey::HkKind;
                match ch.kind {
                    HkKind::Cs => {
                        if let Ok(mut guard) = ENGINE.lock() {
                            if let Some(state) = guard.as_mut() {
                                state.output_charset = ch.id;
                            }
                        }
                        config::save();
                        let name = try_cs_name(ch.id).unwrap_or("?");
                        osd::show(&format!("Bảng mã: {name}"));
                    }
                    HkKind::Im => {
                        if let Ok(mut guard) = ENGINE.lock() {
                            if let Some(state) = guard.as_mut() {
                                state.set_input_method(ch.id);
                            }
                        }
                        config::save();
                        let name = im_name(ch.id).unwrap_or("?");
                        osd::show(&format!("Kiểu gõ: {name}"));
                    }
                }
            }
            LRESULT(0)
        }
        WM_COMMAND => {
            tray::handle_menu_command(hwnd, wparam.0 as u16);
            LRESULT(0)
        }
        WM_TIMER => {
            // Cài đặt lại hook định kỳ để phòng hook bị Windows gỡ
            hook::reinstall_hook();
            LRESULT(0)
        }
        WM_DESTROY => {
            PostQuitMessage(0);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_engine_state_defaults_to_simple_telex_and_normalizes_legacy_ids() {
        let mut s = EngineState::new();
        assert_eq!(s.input_method, 1);
        assert_eq!(s.engine.input.get_im(), InputMethod::SimpleTelex);
        assert!(!s.engine.options.auto_non_vn_restore);

        s.set_input_method(0);
        assert_eq!(s.input_method, 0);
        assert_eq!(s.engine.input.get_im(), InputMethod::Telex);

        s.set_input_method(2);
        assert_eq!(s.input_method, 2);
        assert_eq!(s.engine.input.get_im(), InputMethod::Vni);

        for unsupported in [-1, 3, 4, 99] {
            s.set_input_method(unsupported);
            assert_eq!(s.input_method, 1);
            assert_eq!(s.engine.input.get_im(), InputMethod::SimpleTelex);
        }
    }

    #[test]
    #[cfg(not(feature = "debug_hook"))]
    fn test_dlog_compiles_out_arguments_when_disabled() {
        let evaluated = std::cell::Cell::new(false);
        crate::dlog!("msg={}", {
            evaluated.set(true);
            "x"
        });
        assert!(!evaluated.get(), "dlog! must not evaluate arguments when debug_hook is off");
    }
}
