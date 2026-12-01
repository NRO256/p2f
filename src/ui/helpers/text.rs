use super::super::ffi::*;
use super::super::state::APP_STATE;

pub(crate) fn to_pcwstr(s: &str) -> Vec<u16> {
    let mut v = Vec::with_capacity(s.len() + 1);
    v.extend(s.encode_utf16());
    v.push(0);
    v
}

pub(crate) fn encode_utf16_into(s: &str, buf: &mut Vec<u16>) -> *mut u16 {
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

pub(crate) fn set_window_text(hwnd: HWND, text: &str) {
    if hwnd == 0 {
        return;
    }
    let mut stack_buf = [0u16; 256];
    let mut len = 0usize;
    for unit in text.encode_utf16() {
        if len + 1 >= stack_buf.len() {
            let wide = to_pcwstr(text);
            unsafe {
                SetWindowTextW(hwnd, wide.as_ptr());
            }
            return;
        }
        stack_buf[len] = unit;
        len += 1;
    }
    stack_buf[len] = 0;
    unsafe {
        SetWindowTextW(hwnd, stack_buf.as_ptr());
    }
}

pub(crate) fn get_window_text(hwnd: HWND) -> String {
    let len = unsafe { GetWindowTextLengthW(hwnd) };
    if len <= 0 {
        return String::new();
    }
    if (len as usize) < 256 {
        let mut stack_buf = [0u16; 256];
        let copied =
            unsafe { GetWindowTextW(hwnd, stack_buf.as_mut_ptr(), stack_buf.len() as i32) };
        if copied <= 0 {
            return String::new();
        }
        return String::from_utf16_lossy(&stack_buf[..copied as usize]);
    }
    let mut buf: Vec<u16> = vec![0; (len + 1) as usize];
    let copied = unsafe { GetWindowTextW(hwnd, buf.as_mut_ptr(), len + 1) };
    if copied <= 0 {
        String::new()
    } else {
        String::from_utf16_lossy(&buf[..copied as usize])
    }
}

pub(crate) fn focus_and_select_all(hwnd_edit: HWND) {
    if hwnd_edit != 0 {
        unsafe {
            SetFocus(hwnd_edit);
            SendMessageW(hwnd_edit, EM_SETSEL, 0, -1);
        }
    }
}

fn resolve_dialog_owner() -> HWND {
    let active = unsafe { GetActiveWindow() };
    if active != 0 && unsafe { IsWindow(active) != 0 } {
        return active;
    }
    APP_STATE
        .try_with(|cell| {
            cell.try_borrow()
                .ok()
                .and_then(|g| g.as_ref().map(|s| s.hwnd_main))
                .unwrap_or(0)
        })
        .unwrap_or(0)
}

fn show_message_dialog(title: &str, msg: &str, flags: UINT) {
    let owner = resolve_dialog_owner();
    let t = to_pcwstr(title);
    let m = to_pcwstr(msg);
    unsafe {
        MessageBoxW(owner, m.as_ptr(), t.as_ptr(), flags);
    }
}

pub fn show_error_dialog(title: &str, msg: &str) {
    show_message_dialog(title, msg, MB_OK | MB_ICONERROR);
}

pub(crate) fn show_info_dialog(title: &str, msg: &str) {
    show_message_dialog(title, msg, MB_OK | MB_ICONINFORMATION);
}

pub(crate) fn ask_confirm_default_no_dialog(
    hwnd: HWND,
    title: &str,
    msg: &str,
    is_warning: bool,
) -> bool {
    let t = to_pcwstr(title);
    let m = to_pcwstr(msg);
    let icon = if is_warning {
        MB_ICONWARNING
    } else {
        MB_ICONQUESTION
    };
    let res = unsafe {
        MessageBoxW(
            hwnd,
            m.as_ptr(),
            t.as_ptr(),
            MB_YESNO | icon | MB_DEFBUTTON2,
        )
    };
    res == IDYES
}

pub(crate) fn get_window_dpi(hwnd: HWND) -> u32 {
    if hwnd != 0 {
        let dpi = unsafe { GetDpiForWindow(hwnd) };
        if dpi != 0 {
            return dpi;
        }
    }
    96
}

pub(crate) fn beep() {
    unsafe {
        MessageBeep(0);
    }
}
