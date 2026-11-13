use super::ffi::*;

pub fn to_pcwstr(s: &str) -> Vec<u16> {
    let mut v: Vec<u16> = s.encode_utf16().collect();
    v.push(0);
    v
}

pub fn encode_utf16_into(s: &str, buf: &mut Vec<u16>) -> *mut u16 {
    buf.clear();
    buf.extend(s.encode_utf16());
    buf.push(0);
    buf.as_mut_ptr()
}

/// # Safety
/// `ptr` must be null or point to a valid null-terminated UTF-16 sequence.
pub(crate) unsafe fn from_wide_ptr(ptr: *const u16) -> String {
    if ptr.is_null() {
        return String::new();
    }
    let mut len = 0;
    unsafe {
        while *ptr.add(len) != 0 {
            len += 1;
        }
        let slice = std::slice::from_raw_parts(ptr, len);
        String::from_utf16_lossy(slice)
    }
}

pub fn show_error_dialog(title: &str, msg: &str) {
    let t = to_pcwstr(title);
    let m = to_pcwstr(msg);
    unsafe {
        MessageBoxW(0, m.as_ptr(), t.as_ptr(), MB_OK | MB_ICONERROR);
    }
}

#[allow(dead_code)]
pub fn show_info_dialog(title: &str, msg: &str) {
    let t = to_pcwstr(title);
    let m = to_pcwstr(msg);
    unsafe {
        MessageBoxW(0, m.as_ptr(), t.as_ptr(), MB_OK | MB_ICONINFORMATION);
    }
}

pub fn ask_yes_no_dialog(title: &str, msg: &str) -> bool {
    let t = to_pcwstr(title);
    let m = to_pcwstr(msg);
    let res = unsafe { MessageBoxW(0, m.as_ptr(), t.as_ptr(), MB_YESNO | MB_ICONQUESTION) };
    res == IDYES
}

pub fn beep() {
    unsafe {
        MessageBeep(0);
    }
}
