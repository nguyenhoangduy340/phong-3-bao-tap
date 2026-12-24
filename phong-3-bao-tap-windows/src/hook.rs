//! Hook bàn phím cấp thấp để chặn phím toàn cục

use crate::{ENGINE, WM_P3BT_UPDATE_ICON, P3BT_INJECTED_TAG};

use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU32, AtomicU64, Ordering};
use std::time::Instant;
use phong_3_bao_tap_engine::charset::Charset;
use windows::Win32::Foundation::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

// HHOOK bọc con trỏ thô. Lưu giá trị isize trực tiếp để an toàn luồng.
static HOOK_RAW: AtomicIsize = AtomicIsize::new(0);
static MOUSE_HOOK_RAW: AtomicIsize = AtomicIsize::new(0);
static MAIN_THREAD_ID: AtomicU32 = AtomicU32::new(0);

pub(crate) fn request_icon_refresh() {
    let tid = MAIN_THREAD_ID.load(Ordering::Relaxed);
    if tid != 0 {
        unsafe { let _ = PostThreadMessageW(tid, WM_P3BT_UPDATE_ICON, WPARAM(0), LPARAM(0)); }
    }
}
/// Theo dõi cửa sổ nền để cập nhật phương thức backspace
static LAST_FOREGROUND: AtomicIsize = AtomicIsize::new(0);
/// Đặt sau Ctrl+Shift toggle để bỏ qua chu kỳ keyup tiếp theo
static JUST_TOGGLED: AtomicBool = AtomicBool::new(false);
/// Ctrl+Shift đang chờ: chỉ toggle khi nhả mà KHÔNG có phím khác xen giữa.
/// Sửa lỗi Ctrl+Shift+N/V kích hoạt toggle sai (#15).
static CTRL_SHIFT_PENDING: AtomicBool = AtomicBool::new(false);
/// Standalone Ctrl tap state (lock-free; hook callbacks run on the main thread).
static CTRL_TAP_PENDING: AtomicBool = AtomicBool::new(false);
static CTRL_TAP_CANCELLED: AtomicBool = AtomicBool::new(false);

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct CtrlTapState {
    pending: bool,
    cancelled: bool,
}

impl CtrlTapState {
    fn on_ctrl_down(&mut self, shift: bool, alt: bool, win: bool) {
        if shift || alt || win {
            self.pending = false;
            self.cancelled = true;
        } else if !self.cancelled {
            self.pending = true;
        }
    }

    fn on_other_modifier_down(&mut self) {
        if self.pending {
            self.pending = false;
            self.cancelled = true;
        }
    }

    fn on_non_modifier_key(&mut self) {
        if self.pending {
            self.pending = false;
            self.cancelled = true;
        }
    }

    fn on_cancel(&mut self) {
        if self.pending {
            self.pending = false;
            self.cancelled = true;
        }
    }

    fn on_ctrl_up(&mut self) -> bool {
        let fire = self.pending;
        self.pending = false;
        self.cancelled = false;
        fire
    }

    fn reset(&mut self) {
        self.pending = false;
        self.cancelled = false;
    }
}

fn with_ctrl_tap_state<R>(f: impl FnOnce(&mut CtrlTapState) -> R) -> R {
    let mut st = CtrlTapState {
        pending: CTRL_TAP_PENDING.load(Ordering::Relaxed),
        cancelled: CTRL_TAP_CANCELLED.load(Ordering::Relaxed),
    };
    let res = f(&mut st);
    CTRL_TAP_PENDING.store(st.pending, Ordering::Relaxed);
    CTRL_TAP_CANCELLED.store(st.cancelled, Ordering::Relaxed);
    res
}
/// Tick count cuối cùng hook nhận được phím (dùng để phát hiện hook bị gỡ)
static HOOK_LAST_SEEN: AtomicU64 = AtomicU64::new(0);
/// Thời điểm phím vật lý cuối cùng (dùng timeout reset engine)
static LAST_PHYSICAL_KEY_TIME: AtomicU32 = AtomicU32::new(0);
/// Epoch cho Instant (khởi tạo khi install_hook)
static EPOCH: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();

/// Theo dõi phím đã chặn trên keydown để chặn luôn keyup tương ứng.
/// Khi hook chặn keydown (return LRESULT(1)) và inject qua SendInput,
/// keyup gốc vẫn đến hook. Nếu để keyup qua (call_next), VMware nhận
/// keyup mồ côi (không có keydown gốc) → hỏng trạng thái bàn phím ảo.
static BLOCKED_KEYS: [AtomicBool; 256] = [const { AtomicBool::new(false) }; 256];

#[derive(Default)]
struct ConfiguredToggleKey(AtomicU32);

impl ConfiguredToggleKey {
    fn is_held(&self, vk: u32) -> bool {
        vk != 0 && self.0.load(Ordering::Relaxed) == vk
    }

    fn press(&self, vk: u32) -> bool {
        self.0.swap(vk, Ordering::Relaxed) != vk
    }

    fn release(&self, vk: u32) -> bool {
        self.is_held(vk)
            && self.0.compare_exchange(vk, 0, Ordering::Relaxed, Ordering::Relaxed).is_ok()
    }

    fn reset(&self) {
        self.0.store(0, Ordering::Relaxed);
    }
}

static CONFIGURED_TOGGLE_KEY: ConfiguredToggleKey = ConfiguredToggleKey(AtomicU32::new(0));

fn get_hook() -> HHOOK {
    HHOOK(HOOK_RAW.load(Ordering::Relaxed) as *mut _)
}

fn get_mouse_hook() -> HHOOK {
    HHOOK(MOUSE_HOOK_RAW.load(Ordering::Relaxed) as *mut _)
}

pub fn install_hook() -> Result<(), ()> {
    let epoch = EPOCH.get_or_init(Instant::now);
    // Khởi tạo heartbeat để timer không reinstall ngay sau khi khởi động
    HOOK_LAST_SEEN.store(epoch.elapsed().as_millis() as u64, Ordering::Relaxed);
    unsafe {
        MAIN_THREAD_ID.store(
            windows::Win32::System::Threading::GetCurrentThreadId(),
            Ordering::Relaxed,
        );

        let hook = SetWindowsHookExW(WH_KEYBOARD_LL, Some(ll_keyboard_proc), None, 0)
            .map_err(|_| ())?;
        HOOK_RAW.store(hook.0 as isize, Ordering::Relaxed);

        // Mouse hook: reset engine khi click chuột (chuyển field, chuyển tab, v.v.)
        // Giống cách OpenKey xử lý — đảm bảo engine reset khi user click vào ô nhập khác.
        if let Ok(mhook) = SetWindowsHookExW(WH_MOUSE_LL, Some(ll_mouse_proc), None, 0) {
            MOUSE_HOOK_RAW.store(mhook.0 as isize, Ordering::Relaxed);
        }

        Ok(())
    }
}

pub fn uninstall_hook() {
    let hook = get_hook();
    if !hook.0.is_null() {
        let _ = unsafe { UnhookWindowsHookEx(hook) };
        HOOK_RAW.store(0, Ordering::Relaxed);
    }
    let mhook = get_mouse_hook();
    if !mhook.0.is_null() {
        let _ = unsafe { UnhookWindowsHookEx(mhook) };
        MOUSE_HOOK_RAW.store(0, Ordering::Relaxed);
    }
}

/// Cài đặt lại hook NẾU hook dường như đã bị Windows gỡ.
/// Gọi định kỳ từ timer (mỗi 5 giây). Chỉ reinstall khi không nhận
/// được sự kiện bàn phím nào trong >5 giây — tức hook có thể đã chết.
/// KHÔNG reinstall khi đang gõ bình thường vì:
/// - Tạo khoảng trống (unhook→rehook) gây mất phím
/// - Trong VMware/RDP, SetWindowsHookEx chậm → khoảng trống dài hơn
///   Chỉ reinstall keyboard hook — mouse hook không bị ảnh hưởng.
pub fn reinstall_hook() {
    // Kiểm tra heartbeat: nếu hook còn nhận event gần đây, bỏ qua
    let last_seen = HOOK_LAST_SEEN.load(Ordering::Relaxed);
    if let Some(epoch) = EPOCH.get() {
        let now_ms = epoch.elapsed().as_millis() as u64;
        let elapsed = now_ms.saturating_sub(last_seen);
        if elapsed < 5000 {
            // Hook vẫn sống, không cần reinstall
            return;
        }
    }

    crate::dlog!("HOOK_REINSTALL (hook appears dead)");
    unsafe {
        // Chỉ reinstall keyboard hook, KHÔNG đụng mouse hook.
        // Mouse hook vẫn hoạt động (MOUSE_CLICK events trong log xác nhận).
        // Reinstall mouse hook không cần thiết và gây churn thêm.
        let old = get_hook();
        if !old.0.is_null() {
            let _ = UnhookWindowsHookEx(old);
        }
        CONFIGURED_TOGGLE_KEY.reset();
        match SetWindowsHookExW(WH_KEYBOARD_LL, Some(ll_keyboard_proc), None, 0) {
            Ok(hook) => {
                HOOK_RAW.store(hook.0 as isize, Ordering::Relaxed);
            }
            Err(_) => {
                HOOK_RAW.store(0, Ordering::Relaxed);
            }
        }
    }

    // Cập nhật heartbeat SAU reinstall để chống reinstall liên tiếp.
    // Không có dòng này → timer tiếp theo (5s) thấy heartbeat cũ → reinstall lại
    // → vòng lặp reinstall vô tận khi user không gõ.
    if let Some(epoch) = EPOCH.get() {
        HOOK_LAST_SEEN.store(epoch.elapsed().as_millis() as u64, Ordering::Relaxed);
    }
}

/// Hàm trợ giúp gọi CallNextHookEx với handle hook đã lưu
unsafe fn call_next(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    CallNextHookEx(get_hook(), code, wparam, lparam)
}

/// Chặn keydown: đánh dấu VK để chặn luôn keyup gốc và trả LRESULT(1).
/// Phải gọi thay vì `return LRESULT(1)` trực tiếp cho mọi phím bị chặn.
fn block_key(vk: u32) -> LRESULT {
    let idx = vk as usize;
    if idx < 256 {
        BLOCKED_KEYS[idx].store(true, Ordering::Relaxed);
    }
    LRESULT(1)
}

unsafe extern "system" fn ll_keyboard_proc(
    code: i32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if code < 0 {
        return call_next(code, wparam, lparam);
    }

    let kb = &*(lparam.0 as *const KBDLLHOOKSTRUCT);
    crate::dlog_timer_start!(hook_start);

    // Cập nhật heartbeat: hook vẫn sống (dùng Instant monotonic)
    if let Some(epoch) = EPOCH.get() {
        HOOK_LAST_SEEN.store(epoch.elapsed().as_millis() as u64, Ordering::Relaxed);
    }

    // Bỏ qua phím inject của chính mình.
    // Kiểm tra cả dwExtraInfo tag VÀ cờ SENDING để tương thích VMware/RDP/VNC
    // (một số lớp ảo hóa không giữ nguyên dwExtraInfo).
    if kb.dwExtraInfo == P3BT_INJECTED_TAG || crate::send::is_sending() {
        crate::dlog_hook_event!(kb.vkCode, kb.scanCode, kb.flags.0, kb.dwExtraInfo, kb.time,
            "SKIP_OWN wparam=0x{:X}", wparam.0);
        return call_next(code, wparam, lparam);
    }

    let key_down = matches!(wparam.0 as u32, WM_KEYDOWN | WM_SYSKEYDOWN);
    // Clear the held shortcut even when the key-up goes to an excluded app.
    let released_toggle = !key_down && CONFIGURED_TOGGLE_KEY.release(kb.vkCode);

    // A keyboard event can arrive before the foreground notification.
    let foreground = GetForegroundWindow().0 as isize;
    if LAST_FOREGROUND.swap(foreground, Ordering::Relaxed) != foreground {
        crate::send::update_backspace_method();
    }
    crate::app_mode::reconcile();

    // ── BẢO MẬT: VM/RDP pass-through TRƯỚC khi log bất cứ gì ──
    // Khi foreground là VMware/VirtualBox/RDP, user có thể đang gõ password
    // login OS trong guest. Hook KHÔNG được log vkCode/scanCode vì đó là
    // thông tin nhạy cảm. Chỉ cập nhật heartbeat rồi trả luôn.
    if crate::send::is_vm_app() {
        return call_next(code, wparam, lparam);
    }

    // Tạm dừng xử lý phím khi hộp thoại `Gán phím` đang chờ người dùng nhấn tổ hợp phím mới.
    if should_bypass_for_capture(crate::hotkey::is_capturing()) {
        CTRL_SHIFT_PENDING.store(false, Ordering::Relaxed);
        with_ctrl_tap_state(|st| st.reset());
        return call_next(code, wparam, lparam);
    }

    // Log phím không phải của mình để debug
    crate::dlog_hook_event!(kb.vkCode, kb.scanCode, kb.flags.0, kb.dwExtraInfo, kb.time,
        "INCOMING wparam=0x{:X}", wparam.0);

    // Chỉ xử lý sự kiện key-down
    if !key_down {
        if released_toggle {
            return LRESULT(1);
        }
        // Ctrl+Shift toggle: thực hiện khi nhả modifier mà chưa có phím khác xen giữa (#15)
        {
            let is_shift_key = kb.vkCode == VK_SHIFT.0 as u32
                || kb.vkCode == VK_LSHIFT.0 as u32
                || kb.vkCode == VK_RSHIFT.0 as u32;
            let is_ctrl_key = kb.vkCode == VK_CONTROL.0 as u32
                || kb.vkCode == VK_LCONTROL.0 as u32
                || kb.vkCode == VK_RCONTROL.0 as u32;
            if (is_shift_key || is_ctrl_key)
                && CTRL_SHIFT_PENDING.swap(false, Ordering::Relaxed)
            {
                if is_ctrl_key {
                    let _ = with_ctrl_tap_state(|st| st.on_ctrl_up());
                }
                crate::dlog!("  CTRL_SHIFT_TOGGLE (keyup => execute pending)");
                if let Some(vm) = crate::app_mode::keyboard_toggle() {
                        JUST_TOGGLED.store(true, Ordering::Relaxed);
                        let tid = MAIN_THREAD_ID.load(Ordering::Relaxed);
                        let _ = PostThreadMessageW(tid, WM_P3BT_UPDATE_ICON, WPARAM(vm as usize), LPARAM(0));
                        crate::config::save();
                        crate::osd::show(if vm { "Tiếng Việt" } else { "English" });
                }
            } else if is_ctrl_key && with_ctrl_tap_state(|st| st.on_ctrl_up()) {
                crate::dlog!("  CTRL_TAP_SUPPRESS_MACRO (keyup)");
                if let Ok(mut guard) = ENGINE.try_lock() {
                    if let Some(state) = guard.as_mut() {
                        state.engine.suppress_macro_for_current_word();
                    }
                }
            }
        }

        // Chặn keyup mồ côi: nếu keydown tương ứng đã bị chặn (inject qua SendInput),
        // keyup gốc cũng phải bị chặn. Nếu không, VMware/RDP nhận keyup mà không có
        // keydown gốc → hỏng trạng thái bàn phím ảo.
        let vk_idx = kb.vkCode as usize;
        if vk_idx < 256 && BLOCKED_KEYS[vk_idx].swap(false, Ordering::Relaxed) {
            crate::dlog_hook_event!(kb.vkCode, kb.scanCode, kb.flags.0, kb.dwExtraInfo, kb.time,
                "BLOCK_KEYUP wparam=0x{:X}", wparam.0);
            return LRESULT(1);
        }
        crate::dlog_hook_event!(kb.vkCode, kb.scanCode, kb.flags.0, kb.dwExtraInfo, kb.time,
            "SKIP_KEYUP wparam=0x{:X}", wparam.0);
        return call_next(code, wparam, lparam);
    }

    // Bỏ qua xử lý tiếng Việt nếu ứng dụng nền trong danh sách đen
    let (fg, blacklisted) = crate::blacklist::foreground_blacklist_status();
    if blacklisted {
        crate::dlog_hook_event!(kb.vkCode, kb.scanCode, kb.flags.0, kb.dwExtraInfo, kb.time,
            "SKIP_BLACKLISTED");
        return call_next(code, wparam, lparam);
    }

    crate::dlog_hook_event!(kb.vkCode, kb.scanCode, kb.flags.0, kb.dwExtraInfo, kb.time,
        "PROCESS_KEY");

    // Timeout-based reset: nếu user không gõ > 5 giây, reset engine.
    // KHÔNG dùng focus/foreground change để reset vì autocomplete popup,
    // tooltip, dropdown liên tục thay đổi foreground/hwndFocus gây mất
    // trạng thái giữa chừng (ví dụ: "đc" → "ddc").
    // Các trường hợp chuyển context đã được xử lý bởi:
    // - Alt+Tab/Ctrl+… → modifier check bên dưới reset engine
    // - Enter/Tab/Escape → reset engine
    // - Space → soft reset
    // - Click chuột chuyển field → gap > 5 giây (di chuột + click + gõ)
    {
        let now_tick = kb.time;
        let last_tick = LAST_PHYSICAL_KEY_TIME.swap(now_tick, Ordering::Relaxed);
        let typing_gap = now_tick.wrapping_sub(last_tick);

        if typing_gap > 5000 {
            crate::dlog!("  TIMEOUT_RESET gap={}ms", typing_gap);
            if let Ok(mut guard) = ENGINE.try_lock() {
                if let Some(state) = guard.as_mut() {
                    state.engine.reset();
                }
            }
        }

    }

    // Các cửa sổ của Phong 3 Bão Táp mặc định pass-through, trừ các ô nhập liệu Gõ tắt
    // (được gõ tiếng Việt trực tiếp và tắt tự mở rộng macro).
    let macro_editor_active = should_allow_self_vietnamese(
        crate::send::is_self(),
        crate::macro_gui::is_macro_edit_focused(),
        fg,
        crate::macro_gui::macro_window_hwnd(),
    );
    if crate::send::is_self() && !macro_editor_active {
        crate::dlog!("  SELF_PASSTHROUGH");
        return call_next(code, wparam, lparam);
    }

    // Bỏ qua phím có Ctrl, Alt hoặc Win (phím tắt hệ thống)
    let ctrl = GetAsyncKeyState(VK_CONTROL.0 as i32) as u16 & 0x8000 != 0;
    let alt = GetAsyncKeyState(VK_MENU.0 as i32) as u16 & 0x8000 != 0;
    let win = GetAsyncKeyState(VK_LWIN.0 as i32) as u16 & 0x8000 != 0
           || GetAsyncKeyState(VK_RWIN.0 as i32) as u16 & 0x8000 != 0;
    let shift = GetAsyncKeyState(VK_SHIFT.0 as i32) as u16 & 0x8000 != 0;

    crate::dlog_modifiers!(ctrl, alt, win, shift);

    // Ctrl+Shift: defer toggle đến keyup (#15)
    // Nếu user nhấn Ctrl+Shift+N/V, phím N/V sẽ hủy toggle.
    // Chỉ toggle khi Ctrl+Shift được nhả mà KHÔNG có phím nào khác xen giữa.
    let is_shift_key = kb.vkCode == VK_SHIFT.0 as u32
        || kb.vkCode == VK_LSHIFT.0 as u32
        || kb.vkCode == VK_RSHIFT.0 as u32;
    let is_ctrl_key = kb.vkCode == VK_CONTROL.0 as u32
        || kb.vkCode == VK_LCONTROL.0 as u32
        || kb.vkCode == VK_RCONTROL.0 as u32;
    let is_alt_or_win_key = kb.vkCode == VK_MENU.0 as u32
        || kb.vkCode == VK_LMENU.0 as u32
        || kb.vkCode == VK_RMENU.0 as u32
        || kb.vkCode == VK_LWIN.0 as u32
        || kb.vkCode == VK_RWIN.0 as u32;
    if is_ctrl_key {
        with_ctrl_tap_state(|st| st.on_ctrl_down(shift, alt, win));
    } else if is_shift_key || is_alt_or_win_key {
        with_ctrl_tap_state(|st| st.on_other_modifier_down());
    }
    if crate::hotkey::is_toggle_builtin()
        && ((ctrl && is_shift_key) || (shift && is_ctrl_key))
    {
        crate::dlog!("  CTRL_SHIFT_PENDING (set on keydown)");
        CTRL_SHIFT_PENDING.store(true, Ordering::Relaxed);
        return call_next(code, wparam, lparam);
    }

    // Consume repeated key-downs for the accepted shortcut until key-up,
    // even if its modifiers have already been released.
    if CONFIGURED_TOGGLE_KEY.is_held(kb.vkCode) {
        return LRESULT(1);
    }

    // Accept the configured toggle in the hook while the target app has focus.
    if !crate::hotkey::is_toggle_builtin() {
        if let Ok(hk) = crate::hotkey::HOTKEY_SETTINGS.try_lock() {
            if hk.toggle_vk != 0 && kb.vkCode == hk.toggle_vk {
                let need_ctrl = hk.toggle_mods & 2 != 0;
                let need_alt = hk.toggle_mods & 1 != 0;
                let need_shift = hk.toggle_mods & 4 != 0;
                if ctrl == need_ctrl && alt == need_alt && shift == need_shift && !win {
                    drop(hk);
                    if CONFIGURED_TOGGLE_KEY.press(kb.vkCode) {
                        if let Some(vm) = crate::app_mode::keyboard_toggle() {
                            JUST_TOGGLED.store(true, Ordering::Relaxed);
                            request_icon_refresh();
                            crate::config::save();
                            crate::osd::show(if vm { "Tiếng Việt" } else { "English" });
                        }
                    }
                    with_ctrl_tap_state(|st| st.on_non_modifier_key());
                    return LRESULT(1);
                }
            }
        }
    }

    // Bỏ qua phát hiện Ctrl/Alt cho phím chỉ là modifier (Ctrl/Shift nhả).
    if kb.vkCode == VK_CONTROL.0 as u32 || kb.vkCode == VK_LCONTROL.0 as u32
        || kb.vkCode == VK_RCONTROL.0 as u32 || kb.vkCode == VK_SHIFT.0 as u32
        || kb.vkCode == VK_LSHIFT.0 as u32 || kb.vkCode == VK_RSHIFT.0 as u32
        || kb.vkCode == VK_MENU.0 as u32 || kb.vkCode == VK_LMENU.0 as u32
        || kb.vkCode == VK_RMENU.0 as u32
        || kb.vkCode == VK_LWIN.0 as u32 || kb.vkCode == VK_RWIN.0 as u32
    {
        return call_next(code, wparam, lparam);
    }

    // Phím thực (không phải modifier): hủy pending Ctrl+Shift toggle (#15) và standalone Ctrl tap
    if CTRL_SHIFT_PENDING.swap(false, Ordering::Relaxed) {
        crate::dlog!("  CTRL_SHIFT_CANCEL (non-modifier key pressed)");
    }
    with_ctrl_tap_state(|st| st.on_non_modifier_key());

    // Xóa cờ toggle khi gặp phím thực
    let was_toggled = JUST_TOGGLED.swap(false, Ordering::Relaxed);

    if ctrl || alt || win {
        // Nếu vừa toggle và Ctrl vẫn giữ ảo, bỏ qua
        if was_toggled && ctrl && !alt && !win {
            // Tiếp tục xử lý phím bình thường
        } else {
            crate::dlog!("  MODIFIER_RESET ctrl={} alt={} win={}", ctrl, alt, win);
            if let Ok(mut guard) = ENGINE.try_lock() {
                if let Some(state) = guard.as_mut() {
                    state.engine.reset();
                }
            }
            return call_next(code, wparam, lparam);
        }
    }

    let vk = kb.vkCode;

    // Xử lý phím đặc biệt: reset engine khi Escape; kiểm tra macro (Việt + macro bật) với Enter/Tab/Space.
    // Console apps: native pass-through (call_next).
    // GUI apps (VMware/RDP): inject qua SendInput để tránh lệch luồng
    // giữa native và KEYEVENTF_UNICODE khiến hook bị chết.
    match VIRTUAL_KEY(vk as u16) {
        VK_ESCAPE => {
            if let Ok(mut guard) = ENGINE.try_lock() {
                if let Some(state) = guard.as_mut() {
                    state.engine.reset();
                }
            }
            if crate::send::is_using_vk_back() {
                return call_next(code, wparam, lparam);
            }
            crate::send::send_key(VK_ESCAPE);
            crate::dlog_elapsed!(hook_start, "HOOK_TOTAL");
            return block_key(vk);
        }
        VK_RETURN | VK_TAB => {
            let key_vk = VIRTUAL_KEY(vk as u16);
            let trigger_code = if key_vk == VK_RETURN { 0x0D } else { 0x09 };
            if let Ok(mut guard) = ENGINE.try_lock() {
                if let Some(state) = guard.as_mut() {
                    if should_expand_trigger(
                        key_vk,
                        state.viet_mode,
                        effective_macro_enabled(state.macro_enabled, macro_editor_active),
                        !state.engine.macro_table.is_empty(),
                        ctrl || alt || win,
                        shift,
                    ) {
                        state.sync_options();
                        let result = state.engine.process(trigger_code);
                        if result.processed && (result.backspaces > 0 || !result.output.is_empty()) {
                            let (backs, text, raw_bytes) =
                                prepare_hook_output(&result, state.output_charset, macro_editor_active);
                            drop(guard);
                            crate::send::send_output(backs, &text, raw_bytes.as_deref());
                        }
                    } else {
                        state.engine.reset();
                    }
                }
            }
            // Luôn gửi phím Enter/Tab thật SAU send_output() (nếu có)
            if crate::send::is_using_vk_back() {
                return call_next(code, wparam, lparam);
            }
            crate::send::send_key(key_vk);
            crate::dlog_elapsed!(hook_start, "HOOK_TOTAL");
            return block_key(vk);
        }
        VK_SPACE => {
            if let Ok(mut guard) = ENGINE.try_lock() {
                if let Some(state) = guard.as_mut() {
                    // Khi ở chế độ Tiếng Việt + macro bật: gọi process(0x20) để engine kiểm tra macro expansion
                    if should_expand_trigger(
                        VK_SPACE,
                        state.viet_mode,
                        effective_macro_enabled(state.macro_enabled, macro_editor_active),
                        !state.engine.macro_table.is_empty(),
                        ctrl || alt || win,
                        shift,
                    ) {
                        state.sync_options();
                        let result = state.engine.process(0x20);
                        if result.processed && (result.backspaces > 0 || !result.output.is_empty()) {
                            let (backs, text, raw_bytes) =
                                prepare_hook_output(&result, state.output_charset, macro_editor_active);
                            drop(guard);
                            crate::send::send_output(backs, &text, raw_bytes.as_deref());
                            crate::dlog_elapsed!(hook_start, "HOOK_TOTAL");
                            return block_key(vk);
                        }
                        // Không khớp macro — process() đã gọi soft_reset() bên trong
                    } else {
                        // Macro tắt hoặc English mode: soft reset như cũ
                        state.engine.soft_reset();
                    }
                }
            }
            if crate::send::is_using_vk_back() {
                return call_next(code, wparam, lparam);
            }
            crate::send::send_key(VK_SPACE);
            crate::dlog_elapsed!(hook_start, "HOOK_TOTAL");
            return block_key(vk);
        }
        _ => {}
    }

    // Xử lý Backspace
    if VIRTUAL_KEY(vk as u16) == VK_BACK {
        return handle_backspace(code, wparam, lparam, macro_editor_active);
    }

    // Chuyển mã VK sang ký tự ASCII có xét trạng thái Shift
    let ascii = vk_to_ascii(vk, kb.scanCode);
    if ascii == 0 {
        crate::dlog!("  VK_TO_ASCII=0 → RESET vk=0x{:02X}", vk);
        if let Ok(mut guard) = ENGINE.try_lock() {
            if let Some(state) = guard.as_mut() {
                state.engine.reset();
            }
        }
        // GUI apps: inject qua SendInput để giữ cùng đường với ký tự.
        // Console apps: native pass-through.
        if !crate::send::is_using_vk_back() {
            crate::send::send_key(VIRTUAL_KEY(vk as u16));
            crate::dlog_elapsed!(hook_start, "HOOK_TOTAL");
            return block_key(vk);
        }
        return call_next(code, wparam, lparam);
    }

    // Xử lý qua engine.
    // LUÔN chặn phím gốc và inject lại qua SendInput.
    // Đảm bảo mọi ký tự trong trường văn bản đều từ cùng
    // một đường (SendInput), nên VK_BACK có thể xóa đúng.
    // Sửa lỗi thanh địa chỉ Chrome và các trường autocomplete khác.
    if let Ok(mut guard) = ENGINE.try_lock() {
        if let Some(state) = guard.as_mut() {
            let result = process_key_with_macro_suppression(state, ascii, macro_editor_active);

            #[cfg(feature = "debug_hook")]
            {
                let dbg_text = String::from_utf8_lossy(&result.output);
                crate::debug_log::log_engine_result(
                    ascii,
                    state.input_method,
                    result.processed,
                    result.backspaces,
                    &dbg_text,
                );
            }

            if result.processed && (result.backspaces > 0 || !result.output.is_empty()) {
                let (backs, text, raw_bytes) =
                    prepare_hook_output(&result, state.output_charset, macro_editor_active);
                drop(guard);
                crate::dlog!("  SEND_OUTPUT backs={} text={:?}", backs, text);
                crate::send::send_output(backs, &text, raw_bytes.as_deref());
            } else if crate::send::is_using_vk_back() {
                // Console/Office app: KHÔNG block, để phím qua native.
                // KEYEVENTF_UNICODE (VK_PACKET) không hoạt động tốt trong
                // console apps (PowerShell PSReadLine bỏ qua, CMD garbled).
                drop(guard);
                crate::dlog!("  PASS_THROUGH '{}' (console)", ascii as char);
                crate::dlog_elapsed!(hook_start, "HOOK_TOTAL");
                return call_next(code, wparam, lparam);
            } else {
                // Engine không xử lý: để phím qua native (tương thích Kanata #13)
                drop(guard);
                crate::dlog!("  PASS_THROUGH '{}' (unprocessed)", ascii as char);
                crate::dlog_elapsed!(hook_start, "HOOK_TOTAL");
                return call_next(code, wparam, lparam);
            }
        } else {
            crate::dlog!("  ENGINE_NONE");
            return call_next(code, wparam, lparam);
        }
    } else {
        // Mutex bận (GUI/config đang giữ) → pass-through native
        crate::dlog!("  MUTEX_BUSY → PASS_THROUGH '{}'", ascii as char);
        crate::dlog_elapsed!(hook_start, "HOOK_TOTAL");
        return call_next(code, wparam, lparam);
    }

    crate::dlog_elapsed!(hook_start, "HOOK_TOTAL");
    block_key(vk) // Chặn phím gốc (GUI apps)
}

unsafe fn handle_backspace(
    code: i32,
    wparam: WPARAM,
    lparam: LPARAM,
    macro_editor_active: bool,
) -> LRESULT {
    let mut send_data: Option<(usize, String, Option<Vec<u8>>)> = None;
    if let Ok(mut guard) = ENGINE.try_lock() {
        if let Some(state) = guard.as_mut() {
            let result = state.engine.process_backspace();

            if result.processed && result.backspaces > 1 {
                send_data = Some(prepare_hook_output(
                    &result,
                    state.output_charset,
                    macro_editor_active,
                ));
            }
        }
    }

    if let Some((backspaces, text, raw_bytes)) = send_data {
        crate::send::send_output(backspaces, &text, raw_bytes.as_deref());
        return block_key(VK_BACK.0 as u32);
    }

    // Backspace thường:
    // - Console/Office apps: native pass-through (tương thích tốt nhất)
    // - GUI apps: inject qua SendInput (tránh lệch luồng VMware/RDP
    //   giữa native VK_BACK và KEYEVENTF_UNICODE)
    if crate::send::is_using_vk_back() {
        return call_next(code, wparam, lparam);
    }
    crate::send::send_backspace();
    block_key(VK_BACK.0 as u32)
}

/// Chuyển mã phím ảo sang ký tự ASCII
/// Dùng ToUnicode API để hỗ trợ mọi bố cục bàn phím (AZERTY, QWERTZ, v.v.)
unsafe fn vk_to_ascii(vk: u32, scan_code: u32) -> u8 {
    let shift = GetAsyncKeyState(VK_SHIFT.0 as i32) as u16 & 0x8000 != 0;
    let caps = GetKeyState(VK_CAPITAL.0 as i32) & 1 != 0;
    let upper = shift ^ caps;

    // Phím chữ (VK_A=0x41 đến VK_Z=0x5A): giống nhau trên mọi layout
    if (0x41..=0x5A).contains(&vk) {
        return if upper { vk as u8 } else { vk as u8 + 32 };
    }

    // Các phím còn lại: dùng ToUnicode để tra theo layout thực tế
    let mut key_state = [0u8; 256];
    if shift {
        key_state[VK_SHIFT.0 as usize] = 0x80;
    }
    if caps {
        key_state[VK_CAPITAL.0 as usize] = 0x01;
    }
    let mut buf = [0u16; 4];
    let ret = ToUnicode(vk, scan_code, Some(&key_state), &mut buf, 0);
    if ret == 1 && buf[0] > 0 && buf[0] <= 127 {
        return buf[0] as u8;
    }

    0
}

/// Chọn số backspace gửi qua SendInput: bảng mã 2-byte (`VniWin`, `Bkhcm2`,
/// `VietwareX`, `VniMac`) khi gửi byte thô cần xóa theo byte (`backspaces_bytes`).
fn effective_backspaces(
    backspaces: usize,
    backspaces_bytes: usize,
    charset_id: i32,
    has_raw: bool,
) -> usize {
    if has_raw && matches!(charset_id, 40..=43) {
        backspaces_bytes
    } else {
        backspaces
    }
}

fn should_allow_self_vietnamese(
    is_self: bool,
    macro_edit_focused: bool,
    fg_hwnd: isize,
    macro_hwnd: isize,
) -> bool {
    is_self && macro_edit_focused && macro_hwnd != 0 && fg_hwnd == macro_hwnd
}

fn effective_output_charset(macro_editor_active: bool, default_cs: i32) -> i32 {
    if macro_editor_active {
        0
    } else {
        default_cs
    }
}

fn effective_macro_enabled(global_macro_enabled: bool, suppress_macros: bool) -> bool {
    global_macro_enabled && !suppress_macros
}

fn process_key_with_macro_suppression(
    state: &mut crate::EngineState,
    ascii: u8,
    suppress_macros: bool,
) -> phong_3_bao_tap_engine::engine::ProcessResult {
    state.sync_options();
    if suppress_macros {
        state.engine.options.macro_enabled = false;
    }
    let result = state.engine.process(ascii as u32);
    state.engine.options.macro_enabled = state.macro_enabled;
    result
}

fn prepare_hook_output(
    result: &phong_3_bao_tap_engine::engine::ProcessResult,
    default_cs: i32,
    macro_editor_active: bool,
) -> (usize, String, Option<Vec<u8>>) {
    let utf8_text = String::from_utf8_lossy(&result.output).to_string();
    let effective_cs = effective_output_charset(macro_editor_active, default_cs);
    let (text, raw_bytes) = convert_output(&utf8_text, effective_cs);
    let backs = effective_backspaces(
        result.backspaces,
        result.backspaces_bytes,
        effective_cs,
        raw_bytes.is_some(),
    );
    (backs, text, raw_bytes)
}

/// Chuyển đầu ra UTF-8 của engine sang bảng mã đích.
/// Trả (text, raw_bytes): nếu raw_bytes là Some, gửi byte thô thay vì Unicode.
fn convert_output(utf8_text: &str, charset_id: i32) -> (String, Option<Vec<u8>>) {
    let Some(charset) = Charset::from_id(charset_id) else {
        return (utf8_text.to_string(), None);
    };

    // Với bảng mã họ Unicode, gửi dưới dạng UTF-16
    match charset {
        Charset::Unicode | Charset::Utf8 => {
            return (utf8_text.to_string(), None);
        }
        _ => {}
    }

    // Chuyển sang bảng mã đích
    match phong_3_bao_tap_engine::charset::from_utf8(utf8_text, charset) {
        Ok(bytes) => (String::new(), Some(bytes)),
        Err(_) => (utf8_text.to_string(), None),
    }
}

/// Mouse hook: reset engine khi click chuột.
/// Giống cách OpenKey dùng WH_MOUSE_LL để đảm bảo engine được reset
/// khi user click vào ô nhập khác (chuyển field trong cùng cửa sổ).
unsafe extern "system" fn ll_mouse_proc(
    code: i32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if code >= 0 {
        // Cập nhật heartbeat: mouse hook vẫn sống → keyboard hook cũng nên sống.
        // Ngăn reinstall vô ích khi user dùng chuột nhưng không gõ phím.
        if let Some(epoch) = EPOCH.get() {
            HOOK_LAST_SEEN.store(epoch.elapsed().as_millis() as u64, Ordering::Relaxed);
        }

        match wparam.0 as u32 {
            WM_LBUTTONUP | WM_RBUTTONUP => {
                let mouse = &*(lparam.0 as *const MSLLHOOKSTRUCT);
                crate::tray::finish_click(mouse.pt);
            }
            WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN => {
                if wparam.0 as u32 != WM_MBUTTONDOWN {
                    let mouse = &*(lparam.0 as *const MSLLHOOKSTRUCT);
                    crate::tray::capture_click(mouse.pt, mouse.time);
                }
                crate::dlog!("MOUSE_CLICK → RESET");
                CTRL_SHIFT_PENDING.store(false, Ordering::Relaxed);
                with_ctrl_tap_state(|st| st.on_cancel());
                if let Ok(mut guard) = ENGINE.try_lock() {
                    if let Some(state) = guard.as_mut() {
                        state.engine.reset();
                    }
                }
            }
            _ => {}
        }
    }
    CallNextHookEx(get_mouse_hook(), code, wparam, lparam)
}

fn should_bypass_for_capture(capturing: bool) -> bool {
    capturing
}

fn should_expand_trigger(
    vk: VIRTUAL_KEY,
    viet_mode: bool,
    macro_enabled: bool,
    has_macros: bool,
    has_ctrl_alt_win: bool,
    shift: bool,
) -> bool {
    if !(viet_mode && macro_enabled && has_macros) || has_ctrl_alt_win {
        return false;
    }
    match vk {
        VK_SPACE => true,
        VK_RETURN | VK_TAB => !shift,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn configured_toggle_accepts_one_key_down_until_matching_release() {
        let key = ConfiguredToggleKey::default();
        let shortcut = u32::from(b'Z');
        assert!(!key.is_held(shortcut));
        assert!(key.press(shortcut));
        assert!(key.is_held(shortcut));
        assert!(!key.release(u32::from(b'A')));
        assert!(!key.press(shortcut));
        assert!(key.release(shortcut));
        assert!(!key.is_held(shortcut));
        assert!(key.press(shortcut));
    }

    #[test]
    fn test_should_expand_trigger_gates() {
        // Space/Enter/Tab expand only when viet_mode && macro_enabled && has_macros && clean modifiers
        assert!(should_expand_trigger(VK_SPACE, true, true, true, false, false));
        assert!(should_expand_trigger(VK_RETURN, true, true, true, false, false));
        assert!(should_expand_trigger(VK_TAB, true, true, true, false, false));

        // English mode (viet_mode == false) must NEVER expand
        assert!(!should_expand_trigger(VK_SPACE, false, true, true, false, false));
        assert!(!should_expand_trigger(VK_RETURN, false, true, true, false, false));
        assert!(!should_expand_trigger(VK_TAB, false, true, true, false, false));

        // Macro disabled or empty table
        assert!(!should_expand_trigger(VK_RETURN, true, false, true, false, false));
        assert!(!should_expand_trigger(VK_RETURN, true, true, false, false, false));

        // Shift+Enter / Shift+Tab must NEVER expand
        assert!(!should_expand_trigger(VK_RETURN, true, true, true, false, true));
        assert!(!should_expand_trigger(VK_TAB, true, true, true, false, true));

        // Ctrl/Alt/Win never expand
        assert!(!should_expand_trigger(VK_RETURN, true, true, true, true, false));
        assert!(!should_expand_trigger(VK_TAB, true, true, true, true, false));
        assert!(!should_expand_trigger(VK_SPACE, true, true, true, true, false));

        // Escape never expands
        assert!(!should_expand_trigger(VK_ESCAPE, true, true, true, false, false));
    }

    #[test]
    fn test_enter_tab_trigger_sequence_and_non_macro_hard_reset() {
        let mut state = crate::EngineState::new();
        state.macro_enabled = true;
        state.sync_options();
        assert!(state.engine.macro_table.add("vn", "Việt Nam"));

        for ch in "vn".chars() {
            let _ = state.engine.process(ch as u32);
        }
        assert!(should_expand_trigger(
            VK_RETURN,
            state.viet_mode,
            state.macro_enabled,
            !state.engine.macro_table.is_empty(),
            false,
            false
        ));
        let res = state.engine.process(0x0D);
        assert!(res.processed);
        assert_eq!(res.backspaces, 2);
        assert_eq!(String::from_utf8_lossy(&res.output), "Việt Nam");

        // Non-macro word + Enter -> hard reset (backspace afterward does not restore)
        for ch in "abc".chars() {
            let _ = state.engine.process(ch as u32);
        }
        let non_macro = state.engine.process(0x0D);
        assert!(!non_macro.processed);
        let bs = state.engine.process_backspace();
        assert!(!bs.processed);
    }

    #[test]
    fn test_effective_backspaces_double_byte_vs_unicode_and_single_byte() {
        // Double-byte charsets with raw_bytes = Some(...) must use backspaces_bytes
        for cs in [40, 41, 42, 43] {
            assert_eq!(effective_backspaces(1, 2, cs, true), 2);
            // Fallback (has_raw == false) keeps character count
            assert_eq!(effective_backspaces(1, 2, cs, false), 1);
        }
        // Unicode / single-byte charsets always use backspaces
        for cs in [0, 1, 2, 3, 5, 10, 20, 21, 22, 23, 24, 25] {
            assert_eq!(effective_backspaces(1, 2, cs, true), 1);
            assert_eq!(effective_backspaces(1, 2, cs, false), 1);
        }

        // Real engine sequence: "a" + "w" (ă) + "s" (ắ) under VNI Windows (40)
        let mut state = crate::EngineState::new();
        let _ = state.engine.process(b'a' as u32);
        let r1 = state.engine.process(b'w' as u32);
        assert!(r1.processed);
        let r2 = state.engine.process(b's' as u32);
        assert!(r2.processed);
        let utf8_text = String::from_utf8_lossy(&r2.output).to_string();
        let (_text, raw_vni) = convert_output(&utf8_text, 40);
        assert!(raw_vni.is_some());
        assert!(r2.backspaces_bytes >= r2.backspaces);
        assert_eq!(
            effective_backspaces(r2.backspaces, r2.backspaces_bytes, 40, raw_vni.is_some()),
            r2.backspaces_bytes
        );

        let (_text_u, raw_utf) = convert_output(&utf8_text, 0);
        assert!(raw_utf.is_none());
        assert_eq!(
            effective_backspaces(r2.backspaces, r2.backspaces_bytes, 0, raw_utf.is_some()),
            r2.backspaces
        );
    }

    #[test]
    fn test_self_vietnamese_gate_and_macro_editor_suppression() {
        assert!(!should_allow_self_vietnamese(false, true, 100, 100));
        assert!(!should_allow_self_vietnamese(true, false, 100, 100));
        assert!(!should_allow_self_vietnamese(true, true, 0, 0));
        assert!(!should_allow_self_vietnamese(true, true, 200, 100));
        assert!(should_allow_self_vietnamese(true, true, 100, 100));

        assert_eq!(effective_output_charset(true, 40), 0);
        assert_eq!(effective_output_charset(false, 40), 40);

        assert!(!effective_macro_enabled(true, true));
        assert!(effective_macro_enabled(true, false));
        assert!(!effective_macro_enabled(false, false));

        let mut state = crate::EngineState::new();
        state.macro_enabled = true;
        state.sync_options();
        assert!(state.engine.macro_table.add("bc", "báo cáo"));

        for ch in ['b', 'c', '.'] {
            let res = process_key_with_macro_suppression(&mut state, ch as u8, true);
            let out = String::from_utf8_lossy(&res.output);
            assert!(
                !out.contains("báo cáo"),
                "unexpected macro expansion on '{}': {}",
                ch,
                out
            );
        }
        assert!(!state.macro_enabled || state.engine.options.macro_enabled);
        assert!(state.macro_enabled);
        state.sync_options();
        assert!(state.engine.options.macro_enabled);
    }

    #[test]
    fn test_hotkey_capture_pause_gate() {
        assert!(should_bypass_for_capture(true));
        assert!(!should_bypass_for_capture(false));
    }

    #[test]
    fn test_ctrl_tap_state_machine() {
        let mut st = CtrlTapState::default();

        // Bare Ctrl down + repeat + up fires once
        st.on_ctrl_down(false, false, false);
        st.on_ctrl_down(false, false, false);
        assert!(st.on_ctrl_up());
        assert!(!st.on_ctrl_up());

        // Ctrl + Shift (releasing Shift first, then Ctrl repeats, then Ctrl up) does NOT fire
        st.on_ctrl_down(false, false, false);
        st.on_other_modifier_down();
        st.on_ctrl_down(false, false, false);
        assert!(!st.on_ctrl_up());

        // Shift held before Ctrl down does NOT fire
        st.on_other_modifier_down();
        st.on_ctrl_down(true, false, false);
        assert!(!st.on_ctrl_up());

        // Ctrl + non-modifier key (e.g. Ctrl+C) cancels even if Ctrl repeats
        st.on_ctrl_down(false, false, false);
        st.on_non_modifier_key();
        st.on_ctrl_down(false, false, false);
        assert!(!st.on_ctrl_up());

        // Ctrl + mouse click cancels
        st.on_ctrl_down(false, false, false);
        st.on_cancel();
        st.on_ctrl_down(false, false, false);
        assert!(!st.on_ctrl_up());

        // Normal mouse click when Ctrl is NOT held does not break subsequent Ctrl tap
        st.on_cancel();
        st.on_ctrl_down(false, false, false);
        assert!(st.on_ctrl_up());

        // reset() clears both pending and cancelled (e.g. capture mode exit)
        st.on_ctrl_down(false, false, false);
        st.on_cancel();
        st.reset();
        st.on_ctrl_down(false, false, false);
        assert!(st.on_ctrl_up());
    }
}
