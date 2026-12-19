//! Cài đặt và gán phím tắt (native Win32).

use crate::ui_win32::{self, RectPx, UiFont, VerticalStack};
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::sync::{LazyLock, Mutex};

use phong_3_bao_tap_engine::charset::{CS_IDS, CS_NAMES, try_cs_name};
use phong_3_bao_tap_engine::input::{IM_NAMES, im_name};
use windows::Win32::Foundation::*;
use windows::Win32::UI::Controls::{
    LVS_REPORT, LVS_SHOWSELALWAYS, LVS_SINGLESEL, NMHDR, NM_DBLCLK, WC_LISTVIEWW,
};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{PCWSTR, w};

// ── Cài đặt phím tắt (toàn cục) ────────────────────────────────────────────

/// Loại phím tắt tùy chỉnh: "cs" = bảng mã, "im" = kiểu gõ
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HkKind {
    Cs,
    Im,
}

/// Phím tắt tùy chỉnh: (kind, id, vk, mods)
#[derive(Debug, Clone, Copy)]
pub struct CustomHotkey {
    pub kind: HkKind,
    pub id: i32,
    pub vk: u32,
    pub mods: u32,
}

#[derive(Debug, Default)]
pub struct HotkeySettings {
    pub toggle_vk: u32,
    pub toggle_mods: u32,
    pub custom: Vec<CustomHotkey>,
}

pub static HOTKEY_SETTINGS: LazyLock<Mutex<HotkeySettings>> =
    LazyLock::new(|| Mutex::new(HotkeySettings::default()));

pub const HOTKEY_ID_CUSTOM_BASE: i32 = 9100;

static HK_OPEN: AtomicBool = AtomicBool::new(false);
static HK_HWND: AtomicIsize = AtomicIsize::new(0);
static HOTKEY_CAPTURING: AtomicBool = AtomicBool::new(false);
static TOGGLE_IS_BUILTIN: AtomicBool = AtomicBool::new(true);

/// `true` khi hộp thoại `Gán phím` đang chờ người dùng nhấn tổ hợp phím mới.
pub fn is_capturing() -> bool {
    HOTKEY_CAPTURING.load(Ordering::Acquire)
}

fn set_capturing(active: bool) {
    HOTKEY_CAPTURING.store(active, Ordering::Release);
}

/// Trả về custom hotkey nếu hotkey id thuộc custom range
pub fn custom_hotkey_for_id(hk_id: i32) -> Option<CustomHotkey> {
    if hk_id < HOTKEY_ID_CUSTOM_BASE {
        return None;
    }
    let idx = (hk_id - HOTKEY_ID_CUSTOM_BASE) as usize;
    let hk = HOTKEY_SETTINGS.lock().ok()?;
    hk.custom.get(idx).copied()
}

// ── Hiển thị ─────────────────────────────────────────────────────────────

pub fn hotkey_display_text(vk: u32, mods: u32) -> String {
    if vk == 0 && mods == 0 {
        return "(chưa đặt)".into();
    }
    let mut s = String::new();
    if mods & 2 != 0 {
        s.push_str("Ctrl+");
    }
    if mods & 1 != 0 {
        s.push_str("Alt+");
    }
    if mods & 4 != 0 {
        s.push_str("Shift+");
    }
    if vk == 0 {
        if s.ends_with('+') {
            s.truncate(s.len() - 1);
        }
        return s;
    }
    let key_name = match vk {
        0x41..=0x5A => format!("{}", (vk as u8) as char),
        0x30..=0x39 => format!("{}", (vk as u8 - 0x30)),
        0x70..=0x87 => format!("F{}", vk - 0x6F),
        0x20 => "Space".into(),
        0x1B => "Esc".into(),
        0x0D => "Enter".into(),
        0x09 => "Tab".into(),
        0x08 => "Backspace".into(),
        0x2E => "Delete".into(),
        0x2D => "Insert".into(),
        0x24 => "Home".into(),
        0x23 => "End".into(),
        0x21 => "PageUp".into(),
        0x22 => "PageDown".into(),
        0x25 => "Left".into(),
        0x26 => "Up".into(),
        0x27 => "Right".into(),
        0x28 => "Down".into(),
        _ => format!("0x{vk:02X}"),
    };
    s.push_str(&key_name);
    s
}

fn toggle_display(hk: &HotkeySettings) -> String {
    if hk.toggle_vk == 0 && hk.toggle_mods == 0 {
        "Ctrl+Shift (mặc định)".into()
    } else {
        hotkey_display_text(hk.toggle_vk, hk.toggle_mods)
    }
}

// ── Đăng ký/hủy đăng ký ─────────────────────────────────────────────────

pub fn register_hotkeys(hwnd: HWND) {
    if let Ok(hk) = HOTKEY_SETTINGS.lock() {
        // SAFETY: `hwnd` is the main hidden message window; `RegisterHotKey` tolerates valid VK/mod combos.
        unsafe {
            for (i, ch) in hk.custom.iter().enumerate() {
                if ch.vk != 0 {
                    let id = HOTKEY_ID_CUSTOM_BASE + i as i32;
                    if let Err(_e) = RegisterHotKey(hwnd, id, HOT_KEY_MODIFIERS(ch.mods), ch.vk) {
                        crate::dlog!("[hotkey] RegisterHotKey custom[{i}] FAILED: {_e}");
                    }
                }
            }
        }
    }
}

pub fn unregister_hotkeys(hwnd: HWND) {
    let max_custom = (CS_IDS.len() + IM_NAMES.len()) as i32;
    // SAFETY: Unregisters hotkey IDs previously registered on `hwnd`.
    unsafe {
        for i in 0..max_custom {
            let _ = UnregisterHotKey(hwnd, HOTKEY_ID_CUSTOM_BASE + i);
        }
    }
}

fn reregister_hotkeys() {
    // SAFETY: Looks up the hidden main window by static class/title and posts re-registration message.
    unsafe {
        match FindWindowW(w!("Phong3BaoTapHiddenWindow"), w!("Phong 3 Bão Táp")) {
            Ok(mw) => {
                let _ = PostMessageW(mw, crate::WM_P3BT_REREGISTER_HOTKEYS, WPARAM(0), LPARAM(0));
            }
            Err(_e) => {
                crate::dlog!("[hotkey] FindWindowW FAILED: {_e}");
            }
        }
    }
}

fn sync_toggle_builtin_flag(flag: &AtomicBool, hk: &HotkeySettings) {
    flag.store(hk.toggle_vk == 0 && hk.toggle_mods == 0, Ordering::Release);
}

/// Sync the cached lock-free `TOGGLE_IS_BUILTIN` flag from `hk`.
pub fn sync_toggle_builtin(hk: &HotkeySettings) {
    sync_toggle_builtin_flag(&TOGGLE_IS_BUILTIN, hk);
}

pub fn is_toggle_builtin() -> bool {
    TOGGLE_IS_BUILTIN.load(Ordering::Acquire)
}

// ── Logic gán phím thuần ───────────────────────────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CaptureTarget {
    Toggle,
    Custom(usize),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CaptureKeyAction {
    Ignore,
    Cancel,
    Commit { vk: u32, mods: u32 },
}

fn is_bare_modifier_vk(vk: u32) -> bool {
    vk == 0
        || vk == VK_SHIFT.0 as u32
        || vk == VK_LSHIFT.0 as u32
        || vk == VK_RSHIFT.0 as u32
        || vk == VK_CONTROL.0 as u32
        || vk == VK_LCONTROL.0 as u32
        || vk == VK_RCONTROL.0 as u32
        || vk == VK_MENU.0 as u32
        || vk == VK_LMENU.0 as u32
        || vk == VK_RMENU.0 as u32
        || vk == VK_LWIN.0 as u32
        || vk == VK_RWIN.0 as u32
}

fn mods_from_flags(ctrl: bool, alt: bool, shift: bool) -> u32 {
    let mut mods = 0u32;
    if ctrl {
        mods |= 2;
    }
    if alt {
        mods |= 1;
    }
    if shift {
        mods |= 4;
    }
    mods
}

fn resolve_captured_key(vk: u32, ctrl: bool, alt: bool, shift: bool) -> CaptureKeyAction {
    if is_bare_modifier_vk(vk) {
        return CaptureKeyAction::Ignore;
    }
    if vk == VK_ESCAPE.0 as u32 {
        return CaptureKeyAction::Cancel;
    }
    CaptureKeyAction::Commit {
        vk,
        mods: mods_from_flags(ctrl, alt, shift),
    }
}

fn add_custom_hotkey_entry(list: &mut Vec<CustomHotkey>, kind: HkKind, id: i32) -> bool {
    if list.iter().any(|c| c.kind == kind && c.id == id) {
        return false;
    }
    list.push(CustomHotkey {
        kind,
        id,
        vk: 0,
        mods: 0,
    });
    true
}

fn remove_custom_hotkey_entry(list: &mut Vec<CustomHotkey>, idx: usize) -> Option<CustomHotkey> {
    if idx < list.len() {
        Some(list.remove(idx))
    } else {
        None
    }
}

fn apply_captured_hotkey(
    settings: &mut HotkeySettings,
    target: CaptureTarget,
    vk: u32,
    mods: u32,
) -> bool {
    match target {
        CaptureTarget::Toggle => {
            settings.toggle_vk = vk;
            settings.toggle_mods = mods;
            true
        }
        CaptureTarget::Custom(idx) => {
            if let Some(ch) = settings.custom.get_mut(idx) {
                ch.vk = vk;
                ch.mods = mods;
                true
            } else {
                false
            }
        }
    }
}

fn custom_label(ch: &CustomHotkey) -> String {
    match ch.kind {
        HkKind::Cs => try_cs_name(ch.id)
            .map(|n| format!("Bảng mã: {n}"))
            .unwrap_or_else(|| format!("Bảng mã #{}", ch.id)),
        HkKind::Im => im_name(ch.id)
            .map(|n| format!("Kiểu gõ: {n}"))
            .unwrap_or_else(|| format!("Kiểu gõ #{}", ch.id)),
    }
}

fn custom_combo_entries() -> Vec<(HkKind, i32, String)> {
    let mut entries = Vec::with_capacity(CS_IDS.len() + IM_NAMES.len());
    for (&id, &name) in CS_IDS.iter().zip(CS_NAMES.iter()) {
        entries.push((HkKind::Cs, id, format!("Bảng mã: {name}")));
    }
    for (i, &name) in IM_NAMES.iter().enumerate() {
        entries.push((HkKind::Im, i as i32, format!("Kiểu gõ: {name}")));
    }
    entries
}

// ── Cửa sổ Win32 ───────────────────────────────────────────────────────────

struct CaptureResetGuard;
impl Drop for CaptureResetGuard {
    fn drop(&mut self) {
        set_capturing(false);
    }
}

pub fn open_hotkey_window() {
    ui_win32::spawn_singleton_window(&HK_OPEN, &HK_HWND, "hotkey", run_hotkey);
}

#[derive(Debug, Clone, Copy)]
struct HotkeyLayout {
    client_w: i32,
    client_h: i32,
    grp_common: RectPx,
    lbl_tog: RectPx,
    box_tog: RectPx,
    btn_tog_set: RectPx,
    btn_tog_clr: RectPx,
    grp_custom: RectPx,
    lv_custom: RectPx,
    btn_cust_set: RectPx,
    btn_cust_del: RectPx,
    cb_add: RectPx,
    btn_add: RectPx,
    lbl_hint: RectPx,
    btn_close: RectPx,
}

impl HotkeyLayout {
    fn compute(dpi: u32) -> Self {
        let s = |px| ui_win32::scale_px(px, dpi);
        let client_w = s(396);
        let margin = s(8);
        let gap = s(6);
        let title_pad = s(16);
        let pad = s(7);
        let small_gap = s(4);

        let mut stack = VerticalStack::new(client_w, margin, gap);

        let mut lbl_tog = RectPx { x: 0, y: 0, w: 0, h: 0 };
        let mut box_tog = RectPx { x: 0, y: 0, w: 0, h: 0 };
        let mut btn_tog_set = RectPx { x: 0, y: 0, w: 0, h: 0 };
        let mut btn_tog_clr = RectPx { x: 0, y: 0, w: 0, h: 0 };

        let label_w = s(132);
        let btn_w = s(44);
        let grp_common = stack.add_group(title_pad, pad, s(5), |inner| {
            let row1 = inner.add_row(s(22));
            let r1;
            (lbl_tog, r1) = VerticalStack::split_row(row1, label_w, small_gap);
            let box_w = (r1.w - btn_w * 2 - small_gap * 2).max(s(80));
            let b1;
            (box_tog, b1) = VerticalStack::split_row(r1, box_w, small_gap);
            (btn_tog_set, btn_tog_clr) = VerticalStack::split_row(b1, btn_w, small_gap);
        });

        let mut lv_custom = RectPx { x: 0, y: 0, w: 0, h: 0 };
        let mut btn_cust_set = RectPx { x: 0, y: 0, w: 0, h: 0 };
        let mut btn_cust_del = RectPx { x: 0, y: 0, w: 0, h: 0 };
        let mut cb_add = RectPx { x: 0, y: 0, w: 0, h: 0 };
        let mut btn_add = RectPx { x: 0, y: 0, w: 0, h: 0 };

        let grp_custom = stack.add_group(title_pad, pad, s(5), |inner| {
            lv_custom = inner.add_row(s(132));

            let act_row = inner.add_row(s(24));
            let (left_btn, rest_act) = VerticalStack::split_row(act_row, s(92), gap);
            let (del_btn, _) = VerticalStack::split_row(rest_act, s(92), gap);
            btn_cust_set = left_btn;
            btn_cust_del = del_btn;

            let add_row = inner.add_row(s(22));
            let add_btn_w = s(64);
            (cb_add, btn_add) =
                VerticalStack::split_row(add_row, (add_row.w - add_btn_w - gap).max(0), gap);
        });

        let bot_row = stack.add_row(s(25));
        let close_w = s(76);
        let (lbl_hint, btn_close) =
            VerticalStack::split_row(bot_row, (bot_row.w - close_w - gap).max(0), gap);

        Self {
            client_w,
            client_h: stack.total_height(),
            grp_common,
            lbl_tog,
            box_tog,
            btn_tog_set,
            btn_tog_clr,
            grp_custom,
            lv_custom,
            btn_cust_set,
            btn_cust_del,
            cb_add,
            btn_add,
            lbl_hint,
            btn_close,
        }
    }
}

const ID_HK_BOX_TOG: i32 = 501;
const ID_HK_BTN_TOG_SET: i32 = 502;
const ID_HK_BTN_TOG_CLR: i32 = 503;
const ID_HK_LV_CUSTOM: i32 = 504;
const ID_HK_BTN_CUST_SET: i32 = 505;
const ID_HK_BTN_CUST_DEL: i32 = 506;
const ID_HK_CB_ADD: i32 = 507;
const ID_HK_BTN_ADD: i32 = 508;
const ID_HK_BTN_CLOSE: i32 = 509;

struct HotkeyWindowState {
    _font: UiFont,
    _small_font: UiFont,
    box_tog: HWND,
    lv_custom: HWND,
    cb_add: HWND,
    lbl_hint: HWND,
    combo_entries: Vec<(HkKind, i32, String)>,
    capturing: Option<CaptureTarget>,
    hint_is_err: bool,
}

fn set_hk_hint(state: &mut HotkeyWindowState, msg: &str, is_err: bool) {
    ui_win32::set_status_text(state.lbl_hint, &mut state.hint_is_err, msg, is_err);
}

fn refresh_hotkey_views(state: &HotkeyWindowState) {
    use windows::Win32::Graphics::Gdi::InvalidateRect;

    let (tog_txt, rows) = {
        let hk = HOTKEY_SETTINGS.lock().unwrap_or_else(|e| e.into_inner());
        let tog = if state.capturing == Some(CaptureTarget::Toggle) {
            "Nhấn phím…".to_string()
        } else {
            toggle_display(&hk)
        };
        let rows: Vec<(String, String)> = hk
            .custom
            .iter()
            .enumerate()
            .map(|(i, ch)| {
                let keys = if state.capturing == Some(CaptureTarget::Custom(i)) {
                    "Nhấn phím…".to_string()
                } else {
                    hotkey_display_text(ch.vk, ch.mods)
                };
                (custom_label(ch), keys)
            })
            .collect();
        (tog, rows)
    };

    ui_win32::set_window_text(state.box_tog, &tog_txt);
    // SAFETY: Forces immediate `WM_CTLCOLORSTATIC` redraw for capture highlight state.
    unsafe {
        let _ = InvalidateRect(state.box_tog, None, true);
    }
    ui_win32::populate_listview_2col(state.lv_custom, &rows, true);
}

fn start_capture(hwnd: HWND, state: &mut HotkeyWindowState, target: CaptureTarget) {
    if let CaptureTarget::Custom(idx) = target {
        let len = HOTKEY_SETTINGS
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .custom
            .len();
        if idx >= len {
            set_hk_hint(state, "Vui lòng chọn một mục để gán phím.", true);
            return;
        }
    }
    state.capturing = Some(target);
    set_capturing(true);
    refresh_hotkey_views(state);
    set_hk_hint(state, "Nhấn tổ hợp phím. Esc để hủy.", false);
    // SAFETY: Moves keyboard focus onto the dialog itself so child buttons don't capture keystrokes.
    unsafe {
        let _ = SetFocus(hwnd);
    }
}

fn cancel_capture(state: &mut HotkeyWindowState, msg: &str) {
    if state.capturing.take().is_some() || is_capturing() {
        set_capturing(false);
        refresh_hotkey_views(state);
        set_hk_hint(state, msg, false);
    }
}

fn handle_captured_key(state: &mut HotkeyWindowState, vk: u32, ctrl: bool, alt: bool, shift: bool) {
    let Some(target) = state.capturing else {
        set_capturing(false);
        return;
    };
    match resolve_captured_key(vk, ctrl, alt, shift) {
        CaptureKeyAction::Ignore => {}
        CaptureKeyAction::Cancel => cancel_capture(state, "Đã hủy gán phím."),
        CaptureKeyAction::Commit { vk, mods } => {
            let applied = {
                let mut hk = HOTKEY_SETTINGS.lock().unwrap_or_else(|e| e.into_inner());
                let ok = apply_captured_hotkey(&mut hk, target, vk, mods);
                if ok && target == CaptureTarget::Toggle {
                    sync_toggle_builtin(&hk);
                }
                ok
            };
            state.capturing = None;
            set_capturing(false);
            if applied {
                reregister_hotkeys();
                crate::config::save();
                refresh_hotkey_views(state);
                set_hk_hint(state, &format!("Đã gán: {}", hotkey_display_text(vk, mods)), false);
            } else {
                refresh_hotkey_views(state);
                set_hk_hint(state, "Mục đã chọn không còn tồn tại.", true);
            }
        }
    }
}

fn handle_clear_toggle_hotkey(state: &mut HotkeyWindowState) {
    cancel_capture(state, "");
    {
        let mut hk = HOTKEY_SETTINGS.lock().unwrap_or_else(|e| e.into_inner());
        hk.toggle_vk = 0;
        hk.toggle_mods = 0;
        sync_toggle_builtin(&hk);
    }
    reregister_hotkeys();
    crate::config::save();
    refresh_hotkey_views(state);
    set_hk_hint(state, "Đã khôi phục mặc định Ctrl+Shift.", false);
}

fn handle_add_custom(state: &mut HotkeyWindowState) {
    cancel_capture(state, "");
    // SAFETY: Queries current selection from `cb_add` owned by this thread.
    let sel = unsafe { SendMessageW(state.cb_add, CB_GETCURSEL, WPARAM(0), LPARAM(0)).0 };
    if sel <= 0 {
        set_hk_hint(state, "Vui lòng chọn bảng mã hoặc kiểu gõ.", true);
        return;
    }
    let Some(&(kind, id, _)) = state.combo_entries.get((sel - 1) as usize) else {
        return;
    };
    let added = {
        let mut hk = HOTKEY_SETTINGS.lock().unwrap_or_else(|e| e.into_inner());
        add_custom_hotkey_entry(&mut hk.custom, kind, id)
    };
    if !added {
        set_hk_hint(state, "Đã có trong danh sách.", true);
        return;
    }
    crate::config::save();
    // SAFETY: Resets `cb_add` back to placeholder index 0.
    unsafe {
        SendMessageW(state.cb_add, CB_SETCURSEL, WPARAM(0), LPARAM(0));
    }
    refresh_hotkey_views(state);
    set_hk_hint(state, "Đã thêm mục mới — chọn dòng và nhấn Gán phím.", false);
}

fn handle_remove_custom(state: &mut HotkeyWindowState) {
    cancel_capture(state, "");
    let Some(idx) = ui_win32::listview_selected_index(state.lv_custom) else {
        set_hk_hint(state, "Vui lòng chọn một mục để xóa.", true);
        return;
    };
    let removed = {
        let mut hk = HOTKEY_SETTINGS.lock().unwrap_or_else(|e| e.into_inner());
        remove_custom_hotkey_entry(&mut hk.custom, idx)
    };
    if removed.is_some() {
        reregister_hotkeys();
        crate::config::save();
        refresh_hotkey_views(state);
        set_hk_hint(state, "Đã xóa phím tắt chuyển nhanh.", false);
    }
}

fn handle_hotkey_command(hwnd: HWND, ctrl_id: u16, notify: u16, state: &mut HotkeyWindowState) {
    const BN_CLICKED_CODE: u16 = 0;
    if notify != BN_CLICKED_CODE {
        return;
    }
    match ctrl_id as i32 {
        ID_HK_BTN_TOG_SET => start_capture(hwnd, state, CaptureTarget::Toggle),
        ID_HK_BTN_TOG_CLR => handle_clear_toggle_hotkey(state),
        ID_HK_BTN_CUST_SET => {
            if let Some(idx) = ui_win32::listview_selected_index(state.lv_custom) {
                start_capture(hwnd, state, CaptureTarget::Custom(idx));
            } else {
                set_hk_hint(state, "Vui lòng chọn một mục để gán phím.", true);
            }
        }
        ID_HK_BTN_CUST_DEL => handle_remove_custom(state),
        ID_HK_BTN_ADD => handle_add_custom(state),
        x if x == IDCANCEL.0 || x == ID_HK_BTN_CLOSE => {
            set_capturing(false);
            // SAFETY: Destroys the `Gán phím` dialog owned by this thread.
            unsafe {
                let _ = DestroyWindow(hwnd);
            }
        }
        _ => {}
    }
}

unsafe extern "system" fn hotkey_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_COMMAND => {
            let ctrl_id = (wparam.0 & 0xFFFF) as u16;
            let notify = ((wparam.0 >> 16) & 0xFFFF) as u16;
            if let Some(state) = ui_win32::borrow_user_data::<HotkeyWindowState>(hwnd) {
                handle_hotkey_command(hwnd, ctrl_id, notify, state);
            }
            LRESULT(0)
        }
        WM_NOTIFY => {
            if lparam.0 != 0 {
                // SAFETY: `lparam.0 != 0` points to a valid `NMHDR` supplied by Win32 `WM_NOTIFY`.
                let hdr = unsafe { &*(lparam.0 as *const NMHDR) };
                if hdr.idFrom as i32 == ID_HK_LV_CUSTOM && hdr.code == NM_DBLCLK {
                    if let Some(state) = ui_win32::borrow_user_data::<HotkeyWindowState>(hwnd) {
                        if let Some(idx) = ui_win32::listview_selected_index(state.lv_custom) {
                            start_capture(hwnd, state, CaptureTarget::Custom(idx));
                        }
                    }
                }
            }
            LRESULT(0)
        }
        WM_ACTIVATE => {
            if (wparam.0 & 0xFFFF) == WA_INACTIVE as usize {
                if let Some(state) = ui_win32::borrow_user_data::<HotkeyWindowState>(hwnd) {
                    cancel_capture(state, "Đã hủy gán phím (mất tiêu điểm).");
                } else {
                    set_capturing(false);
                }
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_CTLCOLORSTATIC => {
            if let Some(state) = ui_win32::borrow_user_data::<HotkeyWindowState>(hwnd) {
                if let Some(res) = ui_win32::handle_ctlcolor_status(
                    wparam,
                    lparam,
                    state.lbl_hint,
                    state.hint_is_err,
                ) {
                    return res;
                }
                let ctl = HWND(lparam.0 as *mut std::ffi::c_void);
                let is_active_box =
                    ctl == state.box_tog && state.capturing == Some(CaptureTarget::Toggle);
                if is_active_box {
                    return ui_win32::paint_static_text(wparam, ui_win32::CAPTURE_AMBER_COLOR);
                }
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_CLOSE => {
            set_capturing(false);
            let _ = DestroyWindow(hwnd);
            LRESULT(0)
        }
        WM_DESTROY => {
            set_capturing(false);
            PostQuitMessage(0);
            LRESULT(0)
        }
        WM_NCDESTROY => {
            set_capturing(false);
            HK_HWND.store(0, Ordering::SeqCst);
            let _ = ui_win32::take_user_data::<HotkeyWindowState>(hwnd);
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

fn run_hotkey() {
    const SS_CENTERIMAGE: u32 = 0x0200;

    let _capture_guard = CaptureResetGuard;
    let _com = ui_win32::init_com_apartment();
    ui_win32::init_common_controls();

    let hinstance = ui_win32::module_hinstance();
    let class_name = w!("Phong3BaoTapHotkeyWin32");
    ui_win32::register_window_class(class_name, Some(hotkey_wnd_proc), hinstance);

    let dpi = ui_win32::system_dpi();
    let font = UiFont::segoe_ui(dpi, 9, false);
    let small_font = UiFont::segoe_ui(dpi, 8, false);
    let layout = HotkeyLayout::compute(dpi);

    let style = WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX;
    let ex_style = WINDOW_EX_STYLE(WS_EX_CONTROLPARENT.0);
    let bounds = ui_win32::centered_window_rect(layout.client_w, layout.client_h, style, ex_style);

    let title = ui_win32::to_wide_null("Gán phím tắt — Phong 3 Bão Táp");
    // SAFETY: `class_name` is registered above and `title` is null-terminated UTF-16.
    let hwnd = unsafe {
        CreateWindowExW(
            ex_style,
            class_name,
            PCWSTR(title.as_ptr()),
            style,
            bounds.x,
            bounds.y,
            bounds.w,
            bounds.h,
            None,
            None,
            hinstance,
            None,
        )
        .unwrap_or_default()
    };
    if hwnd.is_invalid() {
        return;
    }

    HK_HWND.store(hwnd.0 as isize, Ordering::SeqCst);

    let child_base = WS_CHILD | WS_VISIBLE;
    let grp_style = child_base | WINDOW_STYLE(BS_GROUPBOX as u32);
    let btn_style = child_base | WS_TABSTOP | WINDOW_STYLE(BS_PUSHBUTTON as u32);
    let ro_edit_style = child_base | WINDOW_STYLE((ES_READONLY | ES_CENTER | ES_AUTOHSCROLL) as u32);
    let edt_ex = WINDOW_EX_STYLE(WS_EX_CLIENTEDGE.0);
    let lbl_mid = child_base | WINDOW_STYLE(SS_CENTERIMAGE);
    let cb_style = child_base | WS_TABSTOP | WS_VSCROLL | WINDOW_STYLE(CBS_DROPDOWNLIST as u32);
    let lv_style = child_base
        | WS_TABSTOP
        | WS_BORDER
        | WS_VSCROLL
        | WINDOW_STYLE(LVS_REPORT | LVS_SINGLESEL | LVS_SHOWSELALWAYS);

    let btn_class = w!("BUTTON");
    let static_class = w!("STATIC");
    let edit_class = w!("EDIT");
    let combo_class = w!("COMBOBOX");

    ui_win32::create_child(hwnd, btn_class, "Chung", grp_style, WINDOW_EX_STYLE::default(), layout.grp_common, 0, &font, hinstance);
    ui_win32::create_child(hwnd, static_class, "Chuyển Việt/Anh:", lbl_mid, WINDOW_EX_STYLE::default(), layout.lbl_tog, 0, &font, hinstance);
    let box_tog = ui_win32::create_child(hwnd, edit_class, "", ro_edit_style, edt_ex, layout.box_tog, ID_HK_BOX_TOG, &font, hinstance);
    let btn_tog_set = ui_win32::create_child(hwnd, btn_class, "Gán", btn_style, WINDOW_EX_STYLE::default(), layout.btn_tog_set, ID_HK_BTN_TOG_SET, &font, hinstance);
    ui_win32::create_child(hwnd, btn_class, "Xóa", btn_style, WINDOW_EX_STYLE::default(), layout.btn_tog_clr, ID_HK_BTN_TOG_CLR, &font, hinstance);

    ui_win32::create_child(hwnd, btn_class, "Phím tắt chuyển nhanh", grp_style, WINDOW_EX_STYLE::default(), layout.grp_custom, 0, &font, hinstance);
    let lv_custom = ui_win32::create_child(hwnd, WC_LISTVIEWW, "", lv_style, WINDOW_EX_STYLE::default(), layout.lv_custom, ID_HK_LV_CUSTOM, &font, hinstance);

    let col0_w = ui_win32::scale_px(210, dpi);
    let col1_w = (layout.lv_custom.w - col0_w - ui_win32::scale_px(22, dpi)).max(ui_win32::scale_px(100, dpi));
    ui_win32::init_listview_2col(lv_custom, "Chức năng", col0_w, "Phím tắt", col1_w);

    ui_win32::create_child(hwnd, btn_class, "Gán phím", btn_style, WINDOW_EX_STYLE::default(), layout.btn_cust_set, ID_HK_BTN_CUST_SET, &font, hinstance);
    ui_win32::create_child(hwnd, btn_class, "Xóa mục", btn_style, WINDOW_EX_STYLE::default(), layout.btn_cust_del, ID_HK_BTN_CUST_DEL, &font, hinstance);

    let cb_add = ui_win32::create_child(
        hwnd,
        combo_class,
        "",
        cb_style,
        WINDOW_EX_STYLE::default(),
        RectPx { h: ui_win32::scale_px(200, dpi), ..layout.cb_add },
        ID_HK_CB_ADD,
        &font,
        hinstance,
    );
    let combo_entries = custom_combo_entries();
    ui_win32::populate_combo(
        cb_add,
        std::iter::once("— Chọn bảng mã / kiểu gõ —").chain(combo_entries.iter().map(|(_, _, l)| l.as_str())),
        0,
    );
    ui_win32::create_child(hwnd, btn_class, "Thêm", btn_style, WINDOW_EX_STYLE::default(), layout.btn_add, ID_HK_BTN_ADD, &font, hinstance);

    let lbl_hint = ui_win32::create_child(hwnd, static_class, "", lbl_mid, WINDOW_EX_STYLE::default(), layout.lbl_hint, 0, &small_font, hinstance);
    ui_win32::create_child(hwnd, btn_class, "Đóng", btn_style, WINDOW_EX_STYLE::default(), layout.btn_close, ID_HK_BTN_CLOSE, &font, hinstance);

    let state = HotkeyWindowState {
        _font: font,
        _small_font: small_font,
        box_tog,
        lv_custom,
        cb_add,
        lbl_hint,
        combo_entries,
        capturing: None,
        hint_is_err: false,
    };
    refresh_hotkey_views(&state);
    ui_win32::set_user_data(hwnd, Box::new(state));

    // SAFETY: Displays, focuses, and pumps messages; intercepts capture keystrokes BEFORE `IsDialogMessageW`.
    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = SetForegroundWindow(hwnd);
        let _ = SetFocus(btn_tog_set);

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, HWND::default(), 0, 0).as_bool() {
            if is_capturing()
                && matches!(
                    msg.message,
                    WM_KEYDOWN | WM_SYSKEYDOWN | WM_KEYUP | WM_SYSKEYUP | WM_CHAR | WM_SYSCHAR
                )
            {
                if msg.message == WM_KEYDOWN || msg.message == WM_SYSKEYDOWN {
                    let vk = msg.wParam.0 as u32;
                    let ctrl = (GetKeyState(VK_CONTROL.0 as i32) as u16 & 0x8000) != 0;
                    let alt = (GetKeyState(VK_MENU.0 as i32) as u16 & 0x8000) != 0
                        || ((msg.lParam.0 >> 29) & 1) != 0;
                    let shift = (GetKeyState(VK_SHIFT.0 as i32) as u16 & 0x8000) != 0;
                    if let Some(state) = ui_win32::borrow_user_data::<HotkeyWindowState>(hwnd) {
                        handle_captured_key(state, vk, ctrl, alt, shift);
                    }
                }
                continue;
            }
            if msg.message == WM_KEYDOWN && msg.wParam.0 as u16 == VK_DELETE.0 && GetFocus() == lv_custom {
                let _ = PostMessageW(hwnd, WM_COMMAND, WPARAM(ID_HK_BTN_CUST_DEL as usize), LPARAM(0));
                continue;
            }
            if IsDialogMessageW(hwnd, &msg).as_bool() {
                continue;
            }
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_hotkey_display_and_toggle_default() {
        assert_eq!(hotkey_display_text(0, 0), "(chưa đặt)");
        assert_eq!(hotkey_display_text(0x5A, 1), "Alt+Z");
        assert_eq!(hotkey_display_text(0x43, 2 | 4), "Ctrl+Shift+C");
        assert_eq!(hotkey_display_text(0x70, 0), "F1");
        assert_eq!(hotkey_display_text(0x20, 2 | 1 | 4), "Ctrl+Alt+Shift+Space");

        let def = HotkeySettings::default();
        assert_eq!(toggle_display(&def), "Ctrl+Shift (mặc định)");
    }

    #[test]
    fn test_capture_key_resolution_and_bare_modifiers() {
        assert!(is_bare_modifier_vk(VK_CONTROL.0 as u32));
        assert!(is_bare_modifier_vk(VK_LSHIFT.0 as u32));
        assert!(is_bare_modifier_vk(VK_RMENU.0 as u32));
        assert!(is_bare_modifier_vk(VK_LWIN.0 as u32));
        assert!(!is_bare_modifier_vk(0x41));

        assert_eq!(mods_from_flags(true, false, true), 2 | 4);
        assert_eq!(mods_from_flags(false, true, false), 1);

        assert_eq!(
            resolve_captured_key(VK_SHIFT.0 as u32, false, false, true),
            CaptureKeyAction::Ignore
        );
        assert_eq!(
            resolve_captured_key(VK_ESCAPE.0 as u32, false, false, false),
            CaptureKeyAction::Cancel
        );
        assert_eq!(
            resolve_captured_key(0x5A, false, true, false),
            CaptureKeyAction::Commit { vk: 0x5A, mods: 1 }
        );
    }

    #[test]
    fn test_custom_hotkey_add_duplicate_remove_and_apply() {
        let mut list = Vec::new();
        assert!(add_custom_hotkey_entry(&mut list, HkKind::Cs, 0));
        assert!(!add_custom_hotkey_entry(&mut list, HkKind::Cs, 0));
        assert!(add_custom_hotkey_entry(&mut list, HkKind::Im, 0));
        assert_eq!(list.len(), 2);

        let mut settings = HotkeySettings {
            custom: list,
            ..Default::default()
        };
        assert!(apply_captured_hotkey(&mut settings, CaptureTarget::Toggle, 0x5A, 1));
        assert_eq!((settings.toggle_vk, settings.toggle_mods), (0x5A, 1));

        assert!(apply_captured_hotkey(&mut settings, CaptureTarget::Custom(1), 0x71, 2));
        assert_eq!((settings.custom[1].vk, settings.custom[1].mods), (0x71, 2));
        assert!(!apply_captured_hotkey(&mut settings, CaptureTarget::Custom(99), 0x71, 2));

        let removed = remove_custom_hotkey_entry(&mut settings.custom, 0);
        assert!(removed.is_some());
        assert_eq!(settings.custom.len(), 1);
        assert!(remove_custom_hotkey_entry(&mut settings.custom, 5).is_none());
    }

    #[test]
    fn test_capture_flag_and_combo_entries_and_layout() {
        set_capturing(false);
        assert!(!is_capturing());
        set_capturing(true);
        assert!(is_capturing());
        set_capturing(false);
        assert!(!is_capturing());

        let entries = custom_combo_entries();
        assert_eq!(entries.len(), CS_IDS.len() + IM_NAMES.len());
        assert_eq!(IM_NAMES.len(), 3);
        assert_eq!(entries[0].0, HkKind::Cs);
        assert_eq!(entries[CS_IDS.len()].0, HkKind::Im);

        let layout = HotkeyLayout::compute(96);
        assert!(layout.client_w > 0 && layout.client_w <= 440);
        assert!(layout.client_h > 0 && layout.client_h <= 420);
        assert!(layout.lbl_tog.w >= 132);
        assert!(layout.grp_common.y + layout.grp_common.h < layout.grp_custom.y);
        assert!(layout.grp_custom.y + layout.grp_custom.h < layout.btn_close.y);
    }

    #[test]
    fn test_toggle_is_builtin_flag_updates() {
        let flag = AtomicBool::new(true);
        let mut hk = HotkeySettings::default();
        sync_toggle_builtin_flag(&flag, &hk);
        assert!(flag.load(Ordering::Acquire));

        apply_captured_hotkey(&mut hk, CaptureTarget::Toggle, 0x5A, 1);
        sync_toggle_builtin_flag(&flag, &hk);
        assert!(!flag.load(Ordering::Acquire));

        hk.toggle_vk = 0;
        hk.toggle_mods = 0;
        sync_toggle_builtin_flag(&flag, &hk);
        assert!(flag.load(Ordering::Acquire));
    }
}
