//! Tầng FFI tương thích C cho tích hợp đa nền tảng.
//! Xuất engine dưới dạng thư viện chia sẻ C (cdylib).
//!
//! Hai API:
//! - Singleton toàn cục (p3bt_setup/p3bt_process/...) cho dùng đơn giản
//! - Dạng instance (p3bt_engine_new/p3bt_engine_process/...) cho IME framework

use std::ffi::{CStr, CString};
use std::os::raw::c_char;
use std::ptr;
use std::sync::Mutex;

use crate::engine::Engine;
use crate::input::InputMethod;
use crate::charset::{self, Charset};
use crate::macro_table::{decode_evkey_bytes, EvkeyImportStats, MacroTable};

static ENGINE: Mutex<Option<Engine>> = Mutex::new(None);

fn with_engine<F, R>(f: F) -> R
where
    F: FnOnce(&mut Engine) -> R,
    R: Default,
{
    let mut guard = match ENGINE.lock() {
        Ok(g) => g,
        Err(_) => return R::default(),
    };
    if guard.is_none() {
        *guard = Some(Engine::new());
    }
    f(guard.as_mut().unwrap())
}

/// Khởi tạo engine. Gọi một lần khi khởi động.
#[no_mangle]
pub extern "C" fn p3bt_setup() {
    let mut guard = ENGINE.lock().unwrap();
    *guard = Some(Engine::new());
}

/// Tắt engine và giải phóng tài nguyên.
#[no_mangle]
pub extern "C" fn p3bt_cleanup() {
    let mut guard = ENGINE.lock().unwrap();
    *guard = None;
}

/// Xử lý một lần gõ phím. Trả số backspace cần thiết.
/// Byte UTF-8 đầu ra ghi vào `out_buf` (tối đa `out_len` byte).
/// Độ dài thực tế ghi vào `actual_len`.
/// Trả 1 nếu phím được xử lý, 0 nếu không.
/// # Safety
/// Các con trỏ không null (`out_buf` với độ dài ít nhất `out_len` byte,
/// `actual_len`, `backspaces`, `backspaces_bytes`) phải hợp lệ và trỏ tới vùng nhớ có thể ghi.
#[no_mangle]
pub unsafe extern "C" fn p3bt_process(
    key_code: u32,
    out_buf: *mut u8,
    out_len: usize,
    actual_len: *mut usize,
    backspaces: *mut usize,
    backspaces_bytes: *mut usize,
) -> i32 {
    with_engine(|engine| {
        let result = engine.process(key_code);
        if !backspaces.is_null() {
            unsafe { *backspaces = result.backspaces; }
        }
        if !backspaces_bytes.is_null() {
            unsafe { *backspaces_bytes = result.backspaces_bytes; }
        }
        if !actual_len.is_null() {
            let copy_len = result.output.len().min(out_len);
            if !out_buf.is_null() && copy_len > 0 {
                unsafe {
                    ptr::copy_nonoverlapping(result.output.as_ptr(), out_buf, copy_len);
                }
            }
            unsafe { *actual_len = copy_len; }
        }
        if result.processed { 1 } else { 0 }
    })
}

/// Xử lý phím backspace. Trả 1 nếu xử lý, 0 nếu không.
/// # Safety
/// Các con trỏ không null (`out_buf` với độ dài ít nhất `out_len` byte,
/// `actual_len`, `backspaces`, `backspaces_bytes`) phải hợp lệ và trỏ tới vùng nhớ có thể ghi.
#[no_mangle]
pub unsafe extern "C" fn p3bt_backspace(
    out_buf: *mut u8,
    out_len: usize,
    actual_len: *mut usize,
    backspaces: *mut usize,
    backspaces_bytes: *mut usize,
) -> i32 {
    with_engine(|engine| {
        let result = engine.process_backspace();
        if !backspaces.is_null() {
            unsafe { *backspaces = result.backspaces; }
        }
        if !backspaces_bytes.is_null() {
            unsafe { *backspaces_bytes = result.backspaces_bytes; }
        }
        if !actual_len.is_null() {
            let copy_len = result.output.len().min(out_len);
            if !out_buf.is_null() && copy_len > 0 {
                unsafe {
                    ptr::copy_nonoverlapping(result.output.as_ptr(), out_buf, copy_len);
                }
            }
            unsafe { *actual_len = copy_len; }
        }
        if result.processed { 1 } else { 0 }
    })
}

/// Đặt lại trạng thái engine.
#[no_mangle]
pub extern "C" fn p3bt_reset() {
    with_engine(|engine| engine.reset());
}

/// Đặt kiểu gõ.
/// 0 = Telex, 1 = SimpleTelex, 2 = VNI
#[no_mangle]
pub extern "C" fn p3bt_set_input_method(method: i32) {
    let im = match method {
        0 => InputMethod::Telex,
        1 => InputMethod::SimpleTelex,
        2 => InputMethod::Vni,
        _ => return,
    };
    with_engine(|engine| engine.set_input_method(im));
}

/// Bật/tắt chế độ tiếng Việt.
#[no_mangle]
pub extern "C" fn p3bt_set_viet_mode(enabled: i32) {
    with_engine(|engine| engine.set_viet_mode(enabled != 0));
}

/// Đặt tùy chọn engine.
#[no_mangle]
pub extern "C" fn p3bt_set_options(
    free_marking: i32,
    modern_style: i32,
    spell_check: i32,
    auto_restore: i32,
    macro_enabled: i32,
) {
    with_engine(|engine| {
        engine.options.free_marking = free_marking != 0;
        engine.options.modern_style = modern_style != 0;
        engine.options.spell_check_enabled = spell_check != 0;
        engine.options.auto_non_vn_restore = auto_restore != 0;
        engine.options.macro_enabled = macro_enabled != 0;
    });
}

/// Kiểm tra đang ở đầu từ
#[no_mangle]
pub extern "C" fn p3bt_at_word_beginning() -> i32 {
    with_engine(|engine| if engine.at_word_beginning() { 1 } else { 0 })
}

/// Thêm macro. Trả 1 nếu thành công, 0 nếu thất bại.
/// # Safety
/// `key` và `value` (khi khác null) phải là chuỗi C hợp lệ kết thúc bằng byte null.
#[no_mangle]
pub unsafe extern "C" fn p3bt_add_macro(key: *const c_char, value: *const c_char) -> i32 {
    if key.is_null() || value.is_null() {
        return 0;
    }
    let key_str = unsafe { CStr::from_ptr(key) };
    let value_str = unsafe { CStr::from_ptr(value) };
    let key_str = match key_str.to_str() {
        Ok(s) => s,
        Err(_) => return 0,
    };
    let value_str = match value_str.to_str() {
        Ok(s) => s,
        Err(_) => return 0,
    };
    with_engine(|engine| if engine.macro_table.add(key_str, value_str) { 1 } else { 0 })
}

/// Xóa tất cả macro.
#[no_mangle]
pub extern "C" fn p3bt_clear_macros() {
    with_engine(|engine| engine.macro_table.clear());
}

// ==================== API dạng instance ====================
// Dùng cho IME framework (Fcitx5, IBus) quản lý nhiều ngữ cảnh.

/// Handle engine opaque cho caller C.
pub type P3btEngine = Engine;

/// Tạo instance engine mới. Caller phải giải phóng bằng p3bt_engine_free.
#[no_mangle]
pub extern "C" fn p3bt_engine_new() -> *mut P3btEngine {
    Box::into_raw(Box::new(Engine::new()))
}

/// Giải phóng instance engine.
/// # Safety
/// `engine` phải là con trỏ hợp lệ từ `p3bt_engine_new`, hoặc null.
#[no_mangle]
pub unsafe extern "C" fn p3bt_engine_free(engine: *mut P3btEngine) {
    if !engine.is_null() {
        drop(Box::from_raw(engine));
    }
}

/// Xử lý phím trên instance engine cụ thể.
/// Trả 1 nếu xử lý, 0 nếu không.
/// # Safety
/// `engine` phải là con trỏ hợp lệ từ `p3bt_engine_new`.
#[no_mangle]
pub unsafe extern "C" fn p3bt_engine_process(
    engine: *mut P3btEngine,
    key_code: u32,
    out_buf: *mut u8,
    out_len: usize,
    actual_len: *mut usize,
    backspaces: *mut usize,
    backspaces_bytes: *mut usize,
) -> i32 {
    if engine.is_null() {
        return 0;
    }
    let engine = &mut *engine;
    let result = engine.process(key_code);
    if !backspaces.is_null() {
        *backspaces = result.backspaces;
    }
    if !backspaces_bytes.is_null() {
        *backspaces_bytes = result.backspaces_bytes;
    }
    if !actual_len.is_null() {
        let copy_len = result.output.len().min(out_len);
        if !out_buf.is_null() && copy_len > 0 {
            ptr::copy_nonoverlapping(result.output.as_ptr(), out_buf, copy_len);
        }
        *actual_len = copy_len;
    }
    if result.processed { 1 } else { 0 }
}

/// Xử lý backspace trên instance engine cụ thể.
/// # Safety
/// `engine` phải là con trỏ hợp lệ từ `p3bt_engine_new`.
#[no_mangle]
pub unsafe extern "C" fn p3bt_engine_backspace(
    engine: *mut P3btEngine,
    out_buf: *mut u8,
    out_len: usize,
    actual_len: *mut usize,
    backspaces: *mut usize,
    backspaces_bytes: *mut usize,
) -> i32 {
    if engine.is_null() {
        return 0;
    }
    let engine = &mut *engine;
    let result = engine.process_backspace();
    if !backspaces.is_null() {
        *backspaces = result.backspaces;
    }
    if !backspaces_bytes.is_null() {
        *backspaces_bytes = result.backspaces_bytes;
    }
    if !actual_len.is_null() {
        let copy_len = result.output.len().min(out_len);
        if !out_buf.is_null() && copy_len > 0 {
            ptr::copy_nonoverlapping(result.output.as_ptr(), out_buf, copy_len);
        }
        *actual_len = copy_len;
    }
    if result.processed { 1 } else { 0 }
}

/// Đặt lại instance engine cụ thể.
/// # Safety
/// `engine` phải là con trỏ hợp lệ từ `p3bt_engine_new`.
#[no_mangle]
pub unsafe extern "C" fn p3bt_engine_reset(engine: *mut P3btEngine) {
    if !engine.is_null() {
        (*engine).reset();
    }
}

/// Soft reset: lưu trạng thái để backspace sau dấu cách có thể khôi phục từ đã gõ.
/// Gọi khi xử lý phím Space thay vì reset().
/// # Safety
/// `engine` phải là con trỏ hợp lệ từ `p3bt_engine_new`.
#[no_mangle]
pub unsafe extern "C" fn p3bt_engine_soft_reset(engine: *mut P3btEngine) {
    if !engine.is_null() {
        (*engine).soft_reset();
    }
}

/// Tắt tự động mở rộng gõ tắt một lần cho từ hiện tại (khi người dùng nhấn Ctrl).
/// # Safety
/// `engine` phải là con trỏ hợp lệ từ `p3bt_engine_new`.
#[no_mangle]
pub unsafe extern "C" fn p3bt_engine_suppress_macro(engine: *mut P3btEngine) {
    if !engine.is_null() {
        (*engine).suppress_macro_for_current_word();
    }
}

/// Nạp ngữ cảnh (surrounding text) vào engine để khôi phục trạng thái.
/// `text` là chuỗi UTF-8 kết thúc null chứa phần cuối từ đã commit
/// (vd: "g" nếu từ "giá" bị xoá còn "g").
/// Trả 1 nếu nạp thành công, 0 nếu thất bại.
/// # Safety
/// `engine` phải là con trỏ hợp lệ từ `p3bt_engine_new`.
/// `text` phải là chuỗi C hợp lệ kết thúc null.
#[no_mangle]
pub unsafe extern "C" fn p3bt_engine_feed_context(
    engine: *mut P3btEngine,
    text: *const c_char,
) -> i32 {
    if engine.is_null() || text.is_null() {
        return 0;
    }
    let engine = &mut *engine;
    let c_str = CStr::from_ptr(text);
    match c_str.to_str() {
        Ok(s) => if engine.feed_context(s) { 1 } else { 0 },
        Err(_) => 0,
    }
}

/// Đặt kiểu gõ cho instance engine cụ thể.
/// 0 = Telex, 1 = SimpleTelex, 2 = VNI
/// # Safety
/// `engine` phải là con trỏ hợp lệ từ `p3bt_engine_new`.
#[no_mangle]
pub unsafe extern "C" fn p3bt_engine_set_input_method(engine: *mut P3btEngine, method: i32) {
    if engine.is_null() {
        return;
    }
    let im = match method {
        0 => InputMethod::Telex,
        1 => InputMethod::SimpleTelex,
        2 => InputMethod::Vni,
        _ => return,
    };
    (*engine).set_input_method(im);
}

/// Bật/tắt tiếng Việt trên instance engine cụ thể.
/// # Safety
/// `engine` phải là con trỏ hợp lệ từ `p3bt_engine_new`.
#[no_mangle]
pub unsafe extern "C" fn p3bt_engine_set_viet_mode(engine: *mut P3btEngine, enabled: i32) {
    if !engine.is_null() {
        (*engine).set_viet_mode(enabled != 0);
    }
}

/// Đặt tùy chọn cho instance cụ thể.
/// # Safety
/// `engine` phải là con trỏ hợp lệ từ `p3bt_engine_new`.
#[no_mangle]
pub unsafe extern "C" fn p3bt_engine_set_options(
    engine: *mut P3btEngine,
    free_marking: i32,
    modern_style: i32,
    spell_check: i32,
    auto_restore: i32,
    macro_enabled: i32,
) {
    if engine.is_null() {
        return;
    }
    let e = &mut *engine;
    e.options.free_marking = free_marking != 0;
    e.options.modern_style = modern_style != 0;
    e.options.spell_check_enabled = spell_check != 0;
    e.options.auto_non_vn_restore = auto_restore != 0;
    e.options.macro_enabled = macro_enabled != 0;
}

/// Kiểm tra engine đang ở đầu từ.
/// # Safety
/// `engine` phải là con trỏ hợp lệ từ `p3bt_engine_new`.
#[no_mangle]
pub unsafe extern "C" fn p3bt_engine_at_word_beginning(engine: *mut P3btEngine) -> i32 {
    if engine.is_null() {
        return 1;
    }
    if (*engine).at_word_beginning() { 1 } else { 0 }
}

/// Thêm macro vào instance engine. Trả 1 nếu thành công.
/// # Safety
/// `engine` phải là con trỏ hợp lệ từ `p3bt_engine_new`.
#[no_mangle]
pub unsafe extern "C" fn p3bt_engine_add_macro(
    engine: *mut P3btEngine,
    key: *const c_char,
    value: *const c_char,
) -> i32 {
    if engine.is_null() || key.is_null() || value.is_null() {
        return 0;
    }
    let key_str = match CStr::from_ptr(key).to_str() {
        Ok(s) => s,
        Err(_) => return 0,
    };
    let value_str = match CStr::from_ptr(value).to_str() {
        Ok(s) => s,
        Err(_) => return 0,
    };
    if (*engine).macro_table.add(key_str, value_str) { 1 } else { 0 }
}

/// Xóa macro theo key. Trả 1 nếu tìm và xóa thành công.
/// # Safety
/// `engine` phải là con trỏ hợp lệ từ `p3bt_engine_new`.
#[no_mangle]
pub unsafe extern "C" fn p3bt_engine_remove_macro(
    engine: *mut P3btEngine,
    key: *const c_char,
) -> i32 {
    if engine.is_null() || key.is_null() {
        return 0;
    }
    let key_str = match CStr::from_ptr(key).to_str() {
        Ok(s) => s,
        Err(_) => return 0,
    };
    if (*engine).macro_table.remove(key_str) { 1 } else { 0 }
}

/// Xóa tất cả macro trên instance.
/// # Safety
/// `engine` phải là con trỏ hợp lệ từ `p3bt_engine_new`.
#[no_mangle]
pub unsafe extern "C" fn p3bt_engine_clear_macros(engine: *mut P3btEngine) {
    if !engine.is_null() {
        (*engine).macro_table.clear();
    }
}

/// Tải macro từ văn bản tab-separated vào instance.
/// # Safety
/// `engine` phải là con trỏ hợp lệ từ `p3bt_engine_new`.
#[no_mangle]
pub unsafe extern "C" fn p3bt_engine_load_macros(
    engine: *mut P3btEngine,
    text: *const c_char,
) {
    if engine.is_null() || text.is_null() {
        return;
    }
    if let Ok(s) = CStr::from_ptr(text).to_str() {
        (*engine).macro_table.load_from_text(s);
    }
}

/// Xuất tất cả macro thành chuỗi tab-separated. Caller phải gọi p3bt_engine_free_string.
/// # Safety
/// `engine` phải là con trỏ hợp lệ từ `p3bt_engine_new`.
#[no_mangle]
pub unsafe extern "C" fn p3bt_engine_save_macros(
    engine: *mut P3btEngine,
) -> *mut c_char {
    if engine.is_null() {
        return std::ptr::null_mut();
    }
    let text = (*engine).macro_table.to_text();
    match CString::new(text) {
        Ok(cs) => cs.into_raw(),
        Err(_) => std::ptr::null_mut(),
    }
}

/// Giải phóng chuỗi trả về từ p3bt_engine_save_macros / p3bt_engine_macros_json / p3bt_engine_export_evkey_macros.
/// # Safety
/// `s` phải là con trỏ từ FFI trả về `*mut c_char`, hoặc null.
#[no_mangle]
pub unsafe extern "C" fn p3bt_engine_free_string(s: *mut c_char) {
    if !s.is_null() {
        drop(CString::from_raw(s));
    }
}

/// Thống kê khi nhập bảng gõ tắt định dạng EVKey (`key||value`).
#[repr(C)]
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct P3btEvkeyImportStats {
    pub imported: usize,
    pub overwritten_duplicates: usize,
    pub skipped_malformed: usize,
    pub skipped_invalid_key: usize,
    pub dropped_capacity_limit: usize,
    pub dropped_key_too_long: usize,
}

impl From<EvkeyImportStats> for P3btEvkeyImportStats {
    fn from(s: EvkeyImportStats) -> Self {
        Self {
            imported: s.imported,
            overwritten_duplicates: s.overwritten_duplicates,
            skipped_malformed: s.skipped_malformed,
            skipped_invalid_key: s.skipped_invalid_key,
            dropped_capacity_limit: s.dropped_capacity_limit,
            dropped_key_too_long: s.dropped_key_too_long,
        }
    }
}

unsafe fn write_c_err(err_buf: *mut u8, err_len: usize, msg: &str) {
    if err_buf.is_null() || err_len == 0 {
        return;
    }
    let max_bytes = err_len - 1;
    let mut cut = msg.len().min(max_bytes);
    while cut > 0 && !msg.is_char_boundary(cut) {
        cut -= 1;
    }
    if cut > 0 {
        ptr::copy_nonoverlapping(msg.as_ptr(), err_buf, cut);
    }
    *err_buf.add(cut) = 0;
}

/// Số lượng mục macro hiện có trên instance. Trả 0 nếu `engine` null.
/// # Safety
/// `engine` phải là con trỏ hợp lệ từ `p3bt_engine_new`, hoặc null.
#[no_mangle]
pub unsafe extern "C" fn p3bt_engine_macro_count(engine: *mut P3btEngine) -> usize {
    if engine.is_null() {
        return 0;
    }
    (*engine).macro_table.len()
}

/// Thêm hoặc cập nhật macro có kiểm tra hợp lệ. Trả 1 nếu thành công, 0 nếu lỗi (ghi vào `err_buf`).
/// # Safety
/// `engine` phải hợp lệ; `key`/`value` là chuỗi C hợp lệ; `err_buf` (nếu khác null) có ít nhất `err_len` byte.
#[no_mangle]
pub unsafe extern "C" fn p3bt_engine_add_macro_validated(
    engine: *mut P3btEngine,
    key: *const c_char,
    value: *const c_char,
    err_buf: *mut u8,
    err_len: usize,
) -> i32 {
    if engine.is_null() || key.is_null() || value.is_null() {
        write_c_err(err_buf, err_len, "Tham số không hợp lệ.");
        return 0;
    }
    let Ok(key_str) = CStr::from_ptr(key).to_str() else {
        write_c_err(err_buf, err_len, "Từ viết tắt không phải UTF-8 hợp lệ.");
        return 0;
    };
    let Ok(value_str) = CStr::from_ptr(value).to_str() else {
        write_c_err(err_buf, err_len, "Nội dung thay thế không phải UTF-8 hợp lệ.");
        return 0;
    };
    match (*engine).macro_table.add_validated(key_str, value_str) {
        Ok(_) => {
            (*engine).reset();
            1
        }
        Err(msg) => {
            write_c_err(err_buf, err_len, msg);
            0
        }
    }
}

/// Xuất danh sách macro dưới dạng JSON array (`[{"key":...,"value":...}]`).
/// Caller phải giải phóng bằng `p3bt_engine_free_string`.
/// # Safety
/// `engine` phải là con trỏ hợp lệ từ `p3bt_engine_new`, hoặc null.
#[no_mangle]
pub unsafe extern "C" fn p3bt_engine_macros_json(engine: *mut P3btEngine) -> *mut c_char {
    if engine.is_null() {
        return ptr::null_mut();
    }
    let json = (*engine).macro_table.to_json();
    match CString::new(json) {
        Ok(cs) => cs.into_raw(),
        Err(_) => ptr::null_mut(),
    }
}

/// Giải mã và nhập bảng macro định dạng EVKey (`key||value`) từ raw bytes (hỗ trợ UTF-8 và UTF-16 LE/BE BOM).
/// Khi `commit == 0`, chỉ kiểm tra và điền `stats_out` (dry-run preview) mà không thay đổi `engine`.
/// Trả 1 nếu có ít nhất 1 mục hợp lệ, 0 nếu lỗi hoặc rỗng (ghi thông báo vào `err_buf`).
/// # Safety
/// `engine` phải hợp lệ; `bytes` (khi `len > 0`) phải trỏ tới vùng nhớ đọc được ít nhất `len` byte.
#[no_mangle]
pub unsafe extern "C" fn p3bt_engine_import_evkey_bytes(
    engine: *mut P3btEngine,
    bytes: *const u8,
    len: usize,
    commit: i32,
    stats_out: *mut P3btEvkeyImportStats,
    err_buf: *mut u8,
    err_len: usize,
) -> i32 {
    if engine.is_null() || (len > 0 && bytes.is_null()) {
        if !stats_out.is_null() {
            *stats_out = P3btEvkeyImportStats::default();
        }
        write_c_err(err_buf, err_len, "Tham số tệp EVKey không hợp lệ.");
        return 0;
    }
    if !stats_out.is_null() {
        *stats_out = P3btEvkeyImportStats::default();
    }
    let slice = if len == 0 {
        &[]
    } else {
        std::slice::from_raw_parts(bytes, len)
    };
    let text = match decode_evkey_bytes(slice) {
        Ok(t) => t,
        Err(err) => {
            write_c_err(err_buf, err_len, &err);
            return 0;
        }
    };
    let mut temp = MacroTable::new();
    let stats = temp.load_from_evkey(&text);
    if temp.is_empty() {
        write_c_err(
            err_buf,
            err_len,
            "Không tìm thấy mục gõ tắt hợp lệ nào (định dạng: key||value).",
        );
        return 0;
    }
    if !stats_out.is_null() {
        *stats_out = stats.into();
    }
    if commit != 0 {
        (*engine).macro_table = temp;
        (*engine).reset();
    }
    1
}

/// Xuất bảng macro định dạng EVKey (`key||value`), tùy chọn kèm dòng đánh dấu Unicode.
/// Caller phải giải phóng bằng `p3bt_engine_free_string`.
/// # Safety
/// `engine` phải là con trỏ hợp lệ từ `p3bt_engine_new`, hoặc null.
#[no_mangle]
pub unsafe extern "C" fn p3bt_engine_export_evkey_macros(
    engine: *mut P3btEngine,
    with_header: i32,
) -> *mut c_char {
    if engine.is_null() {
        return ptr::null_mut();
    }
    let text = (*engine).macro_table.to_evkey_text(with_header != 0);
    match CString::new(text) {
        Ok(cs) => cs.into_raw(),
        Err(_) => ptr::null_mut(),
    }
}

// ==================== Chuyển đổi bảng mã ====================

/// Chuyển văn bản UTF-8 sang bảng mã đích.
/// Trả 0 nếu thành công, -1 nếu lỗi.
/// # Safety
/// Tất cả tham số con trỏ phải hợp lệ.
#[no_mangle]
pub unsafe extern "C" fn p3bt_charset_from_utf8(
    input: *const u8,
    input_len: usize,
    charset_id: i32,
    out_buf: *mut u8,
    out_len: usize,
    actual_len: *mut usize,
) -> i32 {
    if input.is_null() || out_buf.is_null() || actual_len.is_null() {
        return -1;
    }
    let cs = match Charset::from_id(charset_id) {
        Some(cs) => cs,
        None => return -1,
    };
    let input_slice = std::slice::from_raw_parts(input, input_len);
    let input_str = match std::str::from_utf8(input_slice) {
        Ok(s) => s,
        Err(_) => return -1,
    };
    if cs == Charset::Utf8 {
        let copy_len = input_len.min(out_len);
        ptr::copy_nonoverlapping(input, out_buf, copy_len);
        *actual_len = copy_len;
        return 0;
    }
    match charset::from_utf8(input_str, cs) {
        Ok(converted) => {
            let copy_len = converted.len().min(out_len);
            ptr::copy_nonoverlapping(converted.as_ptr(), out_buf, copy_len);
            *actual_len = copy_len;
            0
        }
        Err(_) => -1,
    }
}

/// Chuyển byte từ bảng mã nguồn sang UTF-8.
/// Trả 0 nếu thành công, -1 nếu lỗi.
/// # Safety
/// Tất cả tham số con trỏ phải hợp lệ.
#[no_mangle]
pub unsafe extern "C" fn p3bt_charset_to_utf8(
    input: *const u8,
    input_len: usize,
    charset_id: i32,
    out_buf: *mut u8,
    out_len: usize,
    actual_len: *mut usize,
) -> i32 {
    if input.is_null() || out_buf.is_null() || actual_len.is_null() {
        return -1;
    }
    let cs = match Charset::from_id(charset_id) {
        Some(cs) => cs,
        None => return -1,
    };
    let input_slice = std::slice::from_raw_parts(input, input_len);
    match charset::to_utf8(input_slice, cs) {
        Ok(utf8_string) => {
            let bytes = utf8_string.as_bytes();
            let copy_len = bytes.len().min(out_len);
            ptr::copy_nonoverlapping(bytes.as_ptr(), out_buf, copy_len);
            *actual_len = copy_len;
            0
        }
        Err(_) => -1,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::CString;

    #[test]
    fn test_ffi_macro_validated_json_count_and_evkey_roundtrip() {
        unsafe {
            assert_eq!(p3bt_engine_macro_count(ptr::null_mut()), 0);
            assert!(p3bt_engine_macros_json(ptr::null_mut()).is_null());
            assert!(p3bt_engine_export_evkey_macros(ptr::null_mut(), 1).is_null());

            let engine = p3bt_engine_new();
            assert!(!engine.is_null());
            assert_eq!(p3bt_engine_macro_count(engine), 0);

            let mut err_buf = [0u8; 256];
            let bad_key = CString::new("a b").unwrap();
            let ok_val = CString::new("hello").unwrap();
            assert_eq!(
                p3bt_engine_add_macro_validated(
                    engine,
                    bad_key.as_ptr(),
                    ok_val.as_ptr(),
                    err_buf.as_mut_ptr(),
                    err_buf.len()
                ),
                0
            );
            let err_msg = CStr::from_ptr(err_buf.as_ptr() as *const c_char).to_str().unwrap();
            assert!(!err_msg.is_empty());

            let key = CString::new("bc").unwrap();
            let val = CString::new("báo\tcáo").unwrap();
            assert_eq!(
                p3bt_engine_add_macro_validated(
                    engine,
                    key.as_ptr(),
                    val.as_ptr(),
                    err_buf.as_mut_ptr(),
                    err_buf.len()
                ),
                1
            );
            assert_eq!(p3bt_engine_macro_count(engine), 1);

            let json_ptr = p3bt_engine_macros_json(engine);
            assert!(!json_ptr.is_null());
            let json = CStr::from_ptr(json_ptr).to_str().unwrap();
            assert_eq!(json, r#"[{"key":"bc","value":"báo\tcáo"}]"#);
            p3bt_engine_free_string(json_ptr);

            // Dry-run import UTF-16 LE BOM must not mutate existing table
            let evkey_utf16: Vec<u8> = std::iter::once(0xFFu8)
                .chain(std::iter::once(0xFEu8))
                .chain("t2||Thứ hai\nvn||Việt Nam\n".encode_utf16().flat_map(|u| u.to_le_bytes()))
                .collect();
            let mut stats = P3btEvkeyImportStats::default();
            assert_eq!(
                p3bt_engine_import_evkey_bytes(
                    engine,
                    evkey_utf16.as_ptr(),
                    evkey_utf16.len(),
                    0,
                    &mut stats,
                    err_buf.as_mut_ptr(),
                    err_buf.len()
                ),
                1
            );
            assert_eq!(stats.imported, 2);
            assert_eq!(p3bt_engine_macro_count(engine), 1);

            // Commit import
            assert_eq!(
                p3bt_engine_import_evkey_bytes(
                    engine,
                    evkey_utf16.as_ptr(),
                    evkey_utf16.len(),
                    1,
                    &mut stats,
                    err_buf.as_mut_ptr(),
                    err_buf.len()
                ),
                1
            );
            assert_eq!(p3bt_engine_macro_count(engine), 2);

            // Empty import must fail without wiping existing macros
            let empty_evkey = b"# comment\n   \n";
            assert_eq!(
                p3bt_engine_import_evkey_bytes(
                    engine,
                    empty_evkey.as_ptr(),
                    empty_evkey.len(),
                    1,
                    &mut stats,
                    err_buf.as_mut_ptr(),
                    err_buf.len()
                ),
                0
            );
            assert_eq!(p3bt_engine_macro_count(engine), 2);

            let exported_ptr = p3bt_engine_export_evkey_macros(engine, 1);
            assert!(!exported_ptr.is_null());
            let exported = CStr::from_ptr(exported_ptr).to_str().unwrap();
            assert!(exported.contains("t2||Thứ hai"));
            assert!(exported.contains("vn||Việt Nam"));
            p3bt_engine_free_string(exported_ptr);

            p3bt_engine_free(engine);
        }
    }
}
