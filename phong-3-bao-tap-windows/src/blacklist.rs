//! Cửa sổ loại trừ ứng dụng (native Win32).

use crate::ui_win32::{self, RectPx, UiFont, VerticalStack};
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex, TryLockError};

use windows::Win32::Foundation::*;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::PWSTR;

pub static BLACKLIST: LazyLock<Mutex<Vec<String>>> =
    LazyLock::new(|| Mutex::new(Vec::new()));
static AUTOMATIC_EXCLUSIONS: AtomicBool = AtomicBool::new(true);

pub(crate) fn automatic_exclusions_enabled() -> bool {
    AUTOMATIC_EXCLUSIONS.load(Ordering::Relaxed)
}

pub(crate) fn set_automatic_exclusions(enabled: bool) {
    AUTOMATIC_EXCLUSIONS.store(enabled, Ordering::Relaxed);
}

static BL_OPEN: AtomicBool = AtomicBool::new(false);
static BL_HWND: AtomicIsize = AtomicIsize::new(0);
static BL_PICK_BUSY: AtomicBool = AtomicBool::new(false);
static CACHE_GEN: AtomicU64 = AtomicU64::new(0);
static FG_CACHE: LazyLock<Mutex<ForegroundCache>> =
    LazyLock::new(|| Mutex::new(ForegroundCache::default()));

struct OwnedHandle(HANDLE);

impl Drop for OwnedHandle {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            unsafe {
                let _ = CloseHandle(self.0);
            }
        }
    }
}

fn try_lock_mutex<T>(mutex: &Mutex<T>) -> Option<std::sync::MutexGuard<'_, T>> {
    match mutex.try_lock() {
        Ok(guard) => Some(guard),
        Err(TryLockError::Poisoned(e)) => Some(e.into_inner()),
        Err(TryLockError::WouldBlock) => None,
    }
}

fn check_exe_in_blacklist(exe: Option<&str>) -> Option<bool> {
    let Some(exe_name) = exe else {
        return Some(false);
    };
    let list = try_lock_mutex(&BLACKLIST)?;
    Some(list.iter().any(|b| b.eq_ignore_ascii_case(exe_name)))
}

pub(crate) fn is_excluded(exe: &str) -> Option<bool> {
    check_exe_in_blacklist(Some(exe))
}

fn resolve_for_hwnd<F, G>(
    hwnd: isize,
    resolve_exe: F,
    try_check: G,
) -> Option<(Option<String>, bool)>
where
    F: FnOnce(isize) -> Option<String>,
    G: FnOnce(Option<&str>) -> Option<bool>,
{
    if hwnd == 0 {
        return Some((None, false));
    }
    let exe = resolve_exe(hwnd);
    let blacklisted = try_check(exe.as_deref())?;
    Some((exe, blacklisted))
}

#[derive(Default)]
struct ForegroundCache {
    valid: bool,
    gen: u64,
    hwnd: isize,
    exe: Option<String>,
    is_blacklisted: bool,
}

impl ForegroundCache {
    fn is_hit(&self, hwnd: isize, gen: u64) -> bool {
        self.valid && self.gen == gen && self.hwnd == hwnd
    }

    fn cached_blacklisted(&self, hwnd: isize, gen: u64) -> Option<bool> {
        self.is_hit(hwnd, gen).then_some(self.is_blacklisted)
    }

    fn store(&mut self, hwnd: isize, gen: u64, exe: Option<String>, is_blacklisted: bool) {
        self.valid = true;
        self.gen = gen;
        self.hwnd = hwnd;
        self.exe = exe;
        self.is_blacklisted = is_blacklisted;
    }

    #[cfg(test)]
    fn is_hwnd_blacklisted<F, G>(
        &mut self,
        hwnd: isize,
        gen: u64,
        resolve_exe: F,
        try_check: G,
    ) -> bool
    where
        F: FnOnce(isize) -> Option<String>,
        G: FnOnce(Option<&str>) -> Option<bool>,
    {
        if let Some(hit) = self.cached_blacklisted(hwnd, gen) {
            return hit;
        }
        let Some((exe, blacklisted)) = resolve_for_hwnd(hwnd, resolve_exe, try_check) else {
            return false;
        };
        self.store(hwnd, gen, exe, blacklisted);
        blacklisted
    }

    fn invalidate(&mut self) {
        self.valid = false;
    }
}

pub fn invalidate_cache() {
    CACHE_GEN.fetch_add(1, Ordering::Release);
    if let Some(mut cache) = try_lock_mutex(&FG_CACHE) {
        cache.invalidate();
    }
}

pub fn foreground_blacklist_status() -> (isize, bool) {
    let hwnd = unsafe { GetForegroundWindow() }.0 as isize;
    let cur_gen = CACHE_GEN.load(Ordering::Acquire);
    if let Some(cache) = try_lock_mutex(&FG_CACHE) {
        if let Some(hit) = cache.cached_blacklisted(hwnd, cur_gen) {
            return (hwnd, hit);
        }
    }
    let Some((exe, blacklisted)) = resolve_for_hwnd(
        hwnd,
        |h| exe_from_hwnd(HWND(h as _)),
        check_exe_in_blacklist,
    ) else {
        // If a concurrent settings update holds the list, pass the key
        // through and retry on the next event without caching a decision.
        return (hwnd, true);
    };
    if CACHE_GEN.load(Ordering::Acquire) == cur_gen {
        if let Some(mut cache) = try_lock_mutex(&FG_CACHE) {
            cache.store(hwnd, cur_gen, exe, blacklisted);
        }
    }
    (hwnd, blacklisted)
}

fn exe_from_hwnd(hwnd: HWND) -> Option<String> {
    let (path, _) = path_from_hwnd(hwnd)?;
    path.rsplit('\\').next().map(str::to_owned)
}

pub(crate) fn path_from_hwnd(hwnd: HWND) -> Option<(String, u32)> {
    if hwnd.0.is_null() {
        return None;
    }
    unsafe {
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if pid == 0 {
            return None;
        }
        let process = OwnedHandle(
            OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?,
        );
        let mut buf = [0u16; 32768];
        let mut len = buf.len() as u32;
        QueryFullProcessImageNameW(
            process.0,
            PROCESS_NAME_WIN32,
            PWSTR(buf.as_mut_ptr()),
            &mut len,
        )
        .ok()?;
        let path = String::from_utf16_lossy(&buf[..len as usize]);
        Some((path, pid))
    }
}

pub(crate) fn get_window_exe_cached(hwnd: HWND) -> Option<String> {
    let hwnd = hwnd.0 as isize;
    let cur_gen = CACHE_GEN.load(Ordering::Acquire);
    if let Some(cache) = try_lock_mutex(&FG_CACHE) {
        if cache.is_hit(hwnd, cur_gen) {
            return cache.exe.clone();
        }
    }
    let exe = exe_from_hwnd(HWND(hwnd as _));
    if let Some(blacklisted) = check_exe_in_blacklist(exe.as_deref()) {
        if CACHE_GEN.load(Ordering::Acquire) == cur_gen {
            if let Some(mut cache) = try_lock_mutex(&FG_CACHE) {
                cache.store(hwnd, cur_gen, exe.clone(), blacklisted);
            }
        }
    }
    exe
}

pub fn get_exe_under_cursor() -> Option<String> {
    unsafe {
        let mut pt = POINT::default();
        GetCursorPos(&mut pt).ok()?;
        let hwnd = WindowFromPoint(pt);
        exe_from_hwnd(hwnd)
    }
}

fn normalize_blacklist_entry(raw: &str) -> Option<String> {
    let trimmed = raw.trim().to_ascii_lowercase();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed)
    }
}

fn add_entry_to_vec(list: &mut Vec<String>, raw: &str) -> bool {
    let Some(name) = normalize_blacklist_entry(raw) else {
        return false;
    };
    if list.iter().any(|b| b.eq_ignore_ascii_case(&name)) {
        return false;
    }
    list.push(name);
    true
}

fn remove_entry_from_vec(list: &mut Vec<String>, idx: usize) -> Option<String> {
    if idx < list.len() {
        Some(list.remove(idx))
    } else {
        None
    }
}

fn add_to_blacklist(name: &str) -> bool {
    let added = {
        let mut list = BLACKLIST.lock().unwrap_or_else(|e| e.into_inner());
        add_entry_to_vec(&mut list, name)
    };
    invalidate_cache();
    added
}

fn remove_from_blacklist(idx: usize) -> Option<String> {
    let removed = {
        let mut list = BLACKLIST.lock().unwrap_or_else(|e| e.into_inner());
        remove_entry_from_vec(&mut list, idx)
    };
    invalidate_cache();
    removed
}

pub fn open_blacklist_window() {
    ui_win32::spawn_singleton_window(&BL_OPEN, &BL_HWND, "blacklist", run_blacklist);
}

#[derive(Debug, Clone, Copy)]
struct BlacklistLayout {
    client_w: i32,
    client_h: i32,
    grp_list: RectPx,
    lb_apps: RectPx,
    edt_exe: RectPx,
    btn_add: RectPx,
    btn_pick: RectPx,
    btn_remove: RectPx,
    btn_close: RectPx,
    chk_automatic: RectPx,
    lbl_status: RectPx,
}

impl BlacklistLayout {
    fn compute(dpi: u32) -> Self {
        let s = |px| ui_win32::scale_px(px, dpi);
        let client_w = s(348);
        let margin = s(8);
        let gap = s(6);
        let title_pad = s(16);
        let pad = s(7);

        let mut stack = VerticalStack::new(client_w, margin, gap);

        let mut lb_apps = RectPx { x: 0, y: 0, w: 0, h: 0 };
        let grp_list = stack.add_group(title_pad, pad, s(4), |inner| {
            lb_apps = inner.add_row(s(160));
        });

        let add_row = stack.add_row(s(22));
        let add_w = s(64);
        let (edt_exe, btn_add) =
            VerticalStack::split_row(add_row, (add_row.w - add_w - gap).max(0), gap);

        let btn_row = stack.add_row(s(25));
        let pick_w = s(146);
        let rem_w = s(102);
        let (btn_pick, rest) = VerticalStack::split_row(btn_row, pick_w, gap);
        let (btn_remove, btn_close) = VerticalStack::split_row(rest, rem_w, gap);

        let chk_automatic = stack.add_row(s(22));
        let lbl_status = stack.add_row(s(16));

        Self {
            client_w,
            client_h: stack.total_height(),
            grp_list,
            lb_apps,
            edt_exe,
            btn_add,
            btn_pick,
            btn_remove,
            btn_close,
            chk_automatic,
            lbl_status,
        }
    }
}

const ID_BL_LB: i32 = 301;
const ID_BL_EDT: i32 = 302;
const ID_BL_BTN_ADD: i32 = 303;
const ID_BL_BTN_PICK: i32 = 304;
const ID_BL_BTN_REMOVE: i32 = 305;
const ID_BL_BTN_CLOSE: i32 = 306;
const ID_BL_CHK_AUTOMATIC: i32 = 307;

const WM_BL_PICK_RESULT: u32 = WM_APP + 1;

struct BlacklistWindowState {
    _font: UiFont,
    _small_font: UiFont,
    lb_apps: HWND,
    edt_exe: HWND,
    lbl_status: HWND,
    chk_automatic: HWND,
    status_is_err: bool,
}

fn set_bl_status(state: &mut BlacklistWindowState, msg: &str, is_err: bool) {
    ui_win32::set_status_text(state.lbl_status, &mut state.status_is_err, msg, is_err);
}

fn refresh_blacklist_box(lb_apps: HWND) {
    let items: Vec<String> = BLACKLIST
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone();
    populate_blacklist_box(lb_apps, &items, automatic_exclusions_enabled());
}

fn populate_blacklist_box(lb_apps: HWND, items: &[String], automatic_enabled: bool) {
    // SAFETY: Updates the `LISTBOX` owned by this thread using null-terminated UTF-16 strings.
    unsafe {
        SendMessageW(lb_apps, LB_RESETCONTENT, WPARAM(0), LPARAM(0));
        let automatic_label = if automatic_enabled {
            "Tự động"
        } else {
            "Tự động, đã tắt"
        };
        // LISTBOX item data defaults to zero. Store a one-based manual index
        // so an automatic row, or a row without metadata, cannot remove an entry.
        let manual = items.iter().enumerate()
            .map(|(index, name)| (format!("{name} — Thủ công"), index + 1));
        let automatic = crate::send::VM_APPS
            .iter()
            .map(|name| (format!("{name} — {automatic_label}"), 0));
        for (label, manual_index) in manual.chain(automatic) {
            let text = ui_win32::to_wide_null(&label);
            let index = SendMessageW(lb_apps, LB_ADDSTRING, WPARAM(0), LPARAM(text.as_ptr() as isize)).0;
            if index >= 0 && manual_index != 0 {
                SendMessageW(lb_apps, LB_SETITEMDATA, WPARAM(index as usize), LPARAM(manual_index as isize));
            }
        }
    }
}

fn start_cursor_pick(owner_hwnd: isize, state: &mut BlacklistWindowState) {
    ui_win32::start_cursor_exe_pick(
        &BL_PICK_BUSY,
        &BL_OPEN,
        owner_hwnd,
        WM_BL_PICK_RESULT,
        ui_win32::StatusTarget {
            lbl: state.lbl_status,
            is_err: &mut state.status_is_err,
        },
        "Đang chờ 1.5s — di chuột tới cửa sổ cần loại trừ...",
        |exe| match exe {
            Some(name) => {
                if let Some(lower) = normalize_blacklist_entry(&name) {
                    if add_to_blacklist(&lower) {
                        crate::config::save();
                        (format!("Đã thêm: {lower}"), false)
                    } else {
                        (format!("Đã có trong danh sách: {lower}"), false)
                    }
                } else {
                    ("Không tìm thấy ứng dụng".to_string(), true)
                }
            }
            None => ("Không tìm thấy ứng dụng".to_string(), true),
        },
    );
}

fn handle_bl_add(state: &mut BlacklistWindowState) {
    let raw = ui_win32::get_window_text(state.edt_exe);
    let Some(lower) = normalize_blacklist_entry(&raw) else {
        set_bl_status(state, "Vui lòng nhập tên file .exe.", true);
        return;
    };
    let added = add_to_blacklist(&lower);
    if added {
        crate::config::save();
    }
    ui_win32::set_window_text(state.edt_exe, "");
    refresh_blacklist_box(state.lb_apps);
    if added {
        set_bl_status(state, &format!("Đã thêm: {lower}"), false);
    } else {
        set_bl_status(state, &format!("Đã có trong danh sách: {lower}"), false);
    }
}

fn handle_bl_remove(state: &mut BlacklistWindowState) {
    // SAFETY: Queries the selected index on the `LISTBOX` owned by this thread.
    let sel = unsafe { SendMessageW(state.lb_apps, LB_GETCURSEL, WPARAM(0), LPARAM(0)).0 };
    if sel < 0 {
        set_bl_status(state, "Vui lòng chọn một ứng dụng để xóa.", true);
        return;
    }
    let manual_index = unsafe { SendMessageW(state.lb_apps, LB_GETITEMDATA, WPARAM(sel as usize), LPARAM(0)).0 };
    if manual_index <= 0 {
        set_bl_status(state, "Dùng tùy chọn bên dưới để tắt loại trừ tự động.", false);
        return;
    }
    if let Some(removed) = remove_from_blacklist(manual_index as usize - 1) {
        crate::config::save();
        refresh_blacklist_box(state.lb_apps);
        set_bl_status(state, &format!("Đã xóa: {removed}"), false);
    }
}

fn handle_blacklist_command(hwnd: HWND, ctrl_id: u16, notify: u16, state: &mut BlacklistWindowState) {
    const BN_CLICKED_CODE: u16 = 0;
    if notify != BN_CLICKED_CODE {
        return;
    }
    match ctrl_id as i32 {
        x if x == IDCANCEL.0 || x == ID_BL_BTN_CLOSE => {
            // SAFETY: Destroys the `Loại trừ` dialog owned by this thread.
            unsafe {
                let _ = DestroyWindow(hwnd);
            }
        }
        ID_BL_BTN_ADD => handle_bl_add(state),
        ID_BL_BTN_PICK => start_cursor_pick(hwnd.0 as isize, state),
        ID_BL_BTN_REMOVE => handle_bl_remove(state),
        ID_BL_CHK_AUTOMATIC => {
            let enabled = unsafe { SendMessageW(state.chk_automatic, BM_GETCHECK, WPARAM(0), LPARAM(0)).0 == 1 };
            set_automatic_exclusions(enabled);
            crate::config::save();
            refresh_blacklist_box(state.lb_apps);
            set_bl_status(state, if enabled { "Đã bật loại trừ tự động." } else { "Đã tắt loại trừ tự động." }, false);
        }
        _ => {}
    }
}

unsafe extern "system" fn blacklist_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_COMMAND => {
            let ctrl_id = (wparam.0 & 0xFFFF) as u16;
            let notify = ((wparam.0 >> 16) & 0xFFFF) as u16;
            if let Some(state) = ui_win32::borrow_user_data::<BlacklistWindowState>(hwnd) {
                handle_blacklist_command(hwnd, ctrl_id, notify, state);
            }
            LRESULT(0)
        }
        WM_BL_PICK_RESULT => {
            if let Some(payload) = ui_win32::take_app_payload::<(String, bool)>(lparam) {
                if let Some(state) = ui_win32::borrow_user_data::<BlacklistWindowState>(hwnd) {
                    refresh_blacklist_box(state.lb_apps);
                    set_bl_status(state, &payload.0, payload.1);
                }
            }
            LRESULT(0)
        }
        WM_CTLCOLORSTATIC => {
            if let Some(state) = ui_win32::borrow_user_data::<BlacklistWindowState>(hwnd) {
                if let Some(res) = ui_win32::handle_ctlcolor_status(
                    wparam,
                    lparam,
                    state.lbl_status,
                    state.status_is_err,
                ) {
                    return res;
                }
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_CLOSE => {
            let _ = DestroyWindow(hwnd);
            LRESULT(0)
        }
        WM_DESTROY => {
            PostQuitMessage(0);
            LRESULT(0)
        }
        WM_NCDESTROY => {
            ui_win32::drain_app_payloads::<(String, bool)>(hwnd, WM_BL_PICK_RESULT);
            BL_HWND.store(0, Ordering::SeqCst);
            let _ = ui_win32::take_user_data::<BlacklistWindowState>(hwnd);
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

fn run_blacklist() {
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetFocus, SetFocus, VK_DELETE, VK_RETURN};
    use windows::core::{PCWSTR, w};

    const SS_CENTERIMAGE: u32 = 0x0200;

    let _com = ui_win32::init_com_apartment();
    ui_win32::init_common_controls();

    let hinstance = ui_win32::module_hinstance();
    let class_name = w!("Phong3BaoTapBlacklistWin32");
    ui_win32::register_window_class(class_name, Some(blacklist_wnd_proc), hinstance);

    let dpi = ui_win32::system_dpi();
    let font = UiFont::segoe_ui(dpi, 9, false);
    let small_font = UiFont::segoe_ui(dpi, 8, false);
    let layout = BlacklistLayout::compute(dpi);

    let style = WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX;
    let ex_style = WINDOW_EX_STYLE(WS_EX_CONTROLPARENT.0);
    let bounds = ui_win32::centered_window_rect(layout.client_w, layout.client_h, style, ex_style);

    let title = ui_win32::to_wide_null("Loại trừ ứng dụng — Phong 3 Bão Táp");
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

    BL_HWND.store(hwnd.0 as isize, Ordering::SeqCst);

    let child_base = WS_CHILD | WS_VISIBLE;
    let grp_style = child_base | WINDOW_STYLE(BS_GROUPBOX as u32);
    let btn_style = child_base | WS_TABSTOP | WINDOW_STYLE(BS_PUSHBUTTON as u32);
    let edt_style = child_base | WS_TABSTOP | WINDOW_STYLE(ES_AUTOHSCROLL as u32);
    let lb_style = child_base
        | WS_TABSTOP
        | WS_BORDER
        | WS_VSCROLL
        | WINDOW_STYLE((LBS_NOTIFY | LBS_NOINTEGRALHEIGHT) as u32);
    let lbl_mid = child_base | WINDOW_STYLE(SS_CENTERIMAGE);

    let btn_class = w!("BUTTON");
    let lb_class = w!("LISTBOX");
    let edit_class = w!("EDIT");
    let static_class = w!("STATIC");

    ui_win32::create_child(
        hwnd,
        btn_class,
        "Danh sách ứng dụng loại trừ",
        grp_style,
        WINDOW_EX_STYLE::default(),
        layout.grp_list,
        0,
        &font,
        hinstance,
    );
    let lb_apps = ui_win32::create_child(
        hwnd,
        lb_class,
        "",
        lb_style,
        WINDOW_EX_STYLE::default(),
        layout.lb_apps,
        ID_BL_LB,
        &font,
        hinstance,
    );
    let edt_exe = ui_win32::create_child(
        hwnd,
        edit_class,
        "",
        edt_style,
        WINDOW_EX_STYLE(WS_EX_CLIENTEDGE.0),
        layout.edt_exe,
        ID_BL_EDT,
        &font,
        hinstance,
    );
    ui_win32::create_child(hwnd, btn_class, "Thêm", btn_style, WINDOW_EX_STYLE::default(), layout.btn_add, ID_BL_BTN_ADD, &font, hinstance);
    ui_win32::create_child(hwnd, btn_class, "Chọn bằng chuột (1.5s)", btn_style, WINDOW_EX_STYLE::default(), layout.btn_pick, ID_BL_BTN_PICK, &font, hinstance);
    ui_win32::create_child(hwnd, btn_class, "Xóa mục chọn", btn_style, WINDOW_EX_STYLE::default(), layout.btn_remove, ID_BL_BTN_REMOVE, &font, hinstance);
    ui_win32::create_child(hwnd, btn_class, "Đóng", btn_style, WINDOW_EX_STYLE::default(), layout.btn_close, ID_BL_BTN_CLOSE, &font, hinstance);
    let chk_automatic = ui_win32::create_child(
        hwnd, btn_class, "Bật loại trừ tự động",
        child_base | WS_TABSTOP | WINDOW_STYLE(BS_AUTOCHECKBOX as u32),
        WINDOW_EX_STYLE::default(), layout.chk_automatic, ID_BL_CHK_AUTOMATIC, &font, hinstance,
    );
    unsafe {
        SendMessageW(chk_automatic, BM_SETCHECK, WPARAM(automatic_exclusions_enabled() as usize), LPARAM(0));
    }
    let lbl_status = ui_win32::create_child(hwnd, static_class, "", lbl_mid, WINDOW_EX_STYLE::default(), layout.lbl_status, 0, &small_font, hinstance);

    refresh_blacklist_box(lb_apps);
    ui_win32::set_user_data(
        hwnd,
        Box::new(BlacklistWindowState {
            _font: font,
            _small_font: small_font,
            lb_apps,
            edt_exe,
            lbl_status,
            chk_automatic,
            status_is_err: false,
        }),
    );

    // SAFETY: Shows, focuses, and pumps messages for the `Loại trừ` dialog, routing `Enter` on `edt_exe` to `Thêm`.
    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = SetForegroundWindow(hwnd);
        let _ = SetFocus(edt_exe);

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, HWND::default(), 0, 0).as_bool() {
            if msg.message == WM_KEYDOWN {
                let vk = msg.wParam.0 as u16;
                let focused = GetFocus();
                if vk == VK_RETURN.0 && focused == edt_exe {
                    let _ = PostMessageW(hwnd, WM_COMMAND, WPARAM(ID_BL_BTN_ADD as usize), LPARAM(0));
                    continue;
                }
                if vk == VK_DELETE.0 && focused == lb_apps {
                    let _ = PostMessageW(hwnd, WM_COMMAND, WPARAM(ID_BL_BTN_REMOVE as usize), LPARAM(0));
                    continue;
                }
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
    fn test_foreground_cache_hit_hwnd_zero_contention_and_invalidation() {
        let mut cache = ForegroundCache::default();
        let mut resolve_calls = 0usize;
        let mut list_calls = 0usize;
        let mut list = vec!["notepad.exe".to_string()];

        // 1. First query with HWND(0) must NOT hit uninitialized valid=false cache even though hwnd==0
        let first_zero = cache.is_hwnd_blacklisted(
            0,
            0,
            |_| {
                resolve_calls += 1;
                None
            },
            |_| {
                list_calls += 1;
                Some(false)
            },
        );
        assert!(!first_zero);
        assert_eq!(resolve_calls, 0);
        assert!(cache.valid);
        assert_eq!(cache.hwnd, 0);

        // 2. Second query with HWND(0) hits cache (no list check needed)
        let prev_list_calls = list_calls;
        let second_zero = cache.is_hwnd_blacklisted(
            0,
            0,
            |_| {
                resolve_calls += 1;
                None
            },
            |_| {
                list_calls += 1;
                Some(false)
            },
        );
        assert!(!second_zero);
        assert_eq!(resolve_calls, 0);
        assert_eq!(list_calls, prev_list_calls);

        // 3. Switch to HWND(0x100) for notepad.exe -> resolves once, matches blacklist
        let hit_bl = cache.is_hwnd_blacklisted(
            0x100,
            0,
            |_| {
                resolve_calls += 1;
                Some("Notepad.exe".into())
            },
            |exe| {
                list_calls += 1;
                Some(exe.is_some_and(|e| list.iter().any(|b| b.eq_ignore_ascii_case(e))))
            },
        );
        assert!(hit_bl);
        assert_eq!(resolve_calls, 1);

        // 4. Steady-state keystrokes on same HWND(0x100) -> 0 resolve calls, 0 list calls
        let list_calls_before_steady = list_calls;
        for _ in 0..5 {
            let still_bl = cache.is_hwnd_blacklisted(
                0x100,
                0,
                |_| {
                    resolve_calls += 1;
                    Some("Notepad.exe".into())
                },
                |_| {
                    list_calls += 1;
                    Some(false)
                },
            );
            assert!(still_bl);
        }
        assert_eq!(resolve_calls, 1);
        assert_eq!(list_calls, list_calls_before_steady);

        // 5. Blacklist edit invalidates cache via invalidate() / generation bump
        list.clear();
        cache.invalidate();
        let after_inv = cache.is_hwnd_blacklisted(
            0x100,
            1,
            |_| {
                resolve_calls += 1;
                Some("Notepad.exe".into())
            },
            |exe| {
                list_calls += 1;
                Some(exe.is_some_and(|e| list.iter().any(|b| b.eq_ignore_ascii_case(e))))
            },
        );
        assert!(!after_inv);
        assert_eq!(resolve_calls, 2);

        // 6. Contention (try_lock returns None) on new HWND must return false WITHOUT caching valid=true for that HWND
        list.push("calc.exe".into());
        let contended = cache.is_hwnd_blacklisted(
            0x200,
            1,
            |_| {
                resolve_calls += 1;
                Some("calc.exe".into())
            },
            |_| None,
        );
        assert!(!contended);
        assert_eq!(resolve_calls, 3);
        assert_ne!(cache.hwnd, 0x200);

        // Next keystroke after contention resolves again and caches true
        let uncontended = cache.is_hwnd_blacklisted(
            0x200,
            1,
            |_| {
                resolve_calls += 1;
                Some("calc.exe".into())
            },
            |exe| Some(exe.is_some_and(|e| list.iter().any(|b| b.eq_ignore_ascii_case(e)))),
        );
        assert!(uncontended);
        assert_eq!(resolve_calls, 4);
    }

    #[test]
    fn test_blacklist_normalize_add_remove_and_layout() {
        assert_eq!(normalize_blacklist_entry("   "), None);
        assert_eq!(
            normalize_blacklist_entry("  Notepad.EXE "),
            Some("notepad.exe".to_string())
        );

        let mut list = vec!["cmd.exe".to_string()];
        assert!(add_entry_to_vec(&mut list, "  Notepad.EXE "));
        assert_eq!(list, vec!["cmd.exe", "notepad.exe"]);
        assert!(!add_entry_to_vec(&mut list, "NOTEPAD.exe"));
        assert_eq!(list.len(), 2);

        assert_eq!(remove_entry_from_vec(&mut list, 0), Some("cmd.exe".to_string()));
        assert_eq!(list, vec!["notepad.exe"]);
        assert_eq!(remove_entry_from_vec(&mut list, 99), None);

        assert!(!ui_win32::is_window_alive_with(false, 10, |_| true));
        assert!(!ui_win32::is_window_alive_with(true, 0, |_| true));
        assert!(!ui_win32::is_window_alive_with(true, 10, |_| false));
        assert!(ui_win32::is_window_alive_with(true, 10, |h| h == 10));

        let layout = BlacklistLayout::compute(96);
        assert!(layout.client_w > 0 && layout.client_w <= 380);
        assert!(layout.client_h > 0 && layout.client_h <= 360);
        assert!(layout.grp_list.y + layout.grp_list.h < layout.edt_exe.y);
        assert_eq!(layout.edt_exe.y, layout.btn_add.y);
        assert!(layout.edt_exe.y + layout.edt_exe.h < layout.btn_pick.y);
        assert_eq!(layout.btn_pick.y, layout.btn_remove.y);
        assert_eq!(layout.btn_remove.y, layout.btn_close.y);
        assert!(layout.btn_pick.y + layout.btn_pick.h < layout.chk_automatic.y);
        assert!(layout.chk_automatic.y + layout.chk_automatic.h < layout.lbl_status.y);
    }

    #[test]
    fn listbox_tracks_manual_rows_independently_of_automatic_rows() {
        use windows::core::w;

        unsafe {
            let listbox = CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                w!("LISTBOX"),
                w!(""),
                WS_POPUP | WINDOW_STYLE(LBS_SORT as u32),
                0, 0, 320, 160,
                None, None, ui_win32::module_hinstance(), None,
            ).unwrap();
            let manual = vec!["notepad.exe".to_owned(), "mstsc.exe".to_owned()];
            populate_blacklist_box(listbox, &manual, false);

            let count = SendMessageW(listbox, LB_GETCOUNT, WPARAM(0), LPARAM(0)).0;
            let mut rows = Vec::new();
            for index in 0..count as usize {
                let len = SendMessageW(listbox, LB_GETTEXTLEN, WPARAM(index), LPARAM(0)).0;
                let mut text = vec![0u16; len as usize + 1];
                SendMessageW(listbox, LB_GETTEXT, WPARAM(index), LPARAM(text.as_mut_ptr() as isize));
                let data = SendMessageW(listbox, LB_GETITEMDATA, WPARAM(index), LPARAM(0)).0;
                rows.push((String::from_utf16_lossy(&text[..len as usize]), data));
            }
            DestroyWindow(listbox).unwrap();

            assert_eq!(rows.len(), manual.len() + crate::send::VM_APPS.len());
            assert!(rows.contains(&("mstsc.exe — Thủ công".into(), 2)));
            assert!(rows.contains(&("mstsc.exe — Tự động, đã tắt".into(), 0)));
            assert!(rows.contains(&("notepad.exe — Thủ công".into(), 1)));
        }
    }
}
