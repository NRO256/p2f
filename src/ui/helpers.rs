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

pub fn ask_confirm_default_no_dialog(hwnd: HWND, title: &str, msg: &str, is_warning: bool) -> bool {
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

pub fn beep() {
    unsafe {
        MessageBeep(0);
    }
}

struct ComInitGuard {
    should_uninit: bool,
}

impl ComInitGuard {
    fn new() -> Option<Self> {
        let hr = unsafe { CoInitializeEx(std::ptr::null_mut(), COINIT_APARTMENTTHREADED) };
        if hr >= 0 {
            Some(Self { should_uninit: true })
        } else if hr == RPC_E_CHANGED_MODE {
            Some(Self { should_uninit: false })
        } else {
            None
        }
    }
}

impl Drop for ComInitGuard {
    fn drop(&mut self) {
        if self.should_uninit {
            unsafe {
                CoUninitialize();
            }
        }
    }
}

struct ComPtr<T> {
    ptr: *mut T,
    release_fn: unsafe extern "system" fn(*mut std::ffi::c_void) -> u32,
}

impl<T> Drop for ComPtr<T> {
    fn drop(&mut self) {
        if !self.ptr.is_null() {
            unsafe {
                (self.release_fn)(self.ptr.cast());
            }
        }
    }
}

/// Windowsショートカット（.lnk）のリンク先パスを解決して返す。
/// .lnk 以外のファイルや解決失敗時は None を返す。
pub fn resolve_shortcut_target(lnk_path: &std::path::Path) -> Option<std::path::PathBuf> {
    let is_lnk = lnk_path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("lnk"));
    if !is_lnk {
        return None;
    }

    let _com_guard = ComInitGuard::new()?;

    let mut shell_link_raw: *mut std::ffi::c_void = std::ptr::null_mut();
    let hr = unsafe {
        CoCreateInstance(
            &CLSID_SHELL_LINK,
            std::ptr::null_mut(),
            CLSCTX_INPROC_SERVER,
            &IID_ISHELL_LINK_W,
            &raw mut shell_link_raw,
        )
    };
    if hr < 0 || shell_link_raw.is_null() {
        return None;
    }
    let shell_link_ptr = shell_link_raw.cast::<IShellLinkW>();
    let shell_vtbl = unsafe { &*(*shell_link_ptr).lpVtbl };
    let _shell_guard = ComPtr {
        ptr: shell_link_ptr,
        release_fn: shell_vtbl.Release,
    };

    let mut persist_raw: *mut std::ffi::c_void = std::ptr::null_mut();
    let hr = unsafe {
        (shell_vtbl.QueryInterface)(
            shell_link_raw,
            &IID_IPERSIST_FILE,
            &raw mut persist_raw,
        )
    };
    if hr < 0 || persist_raw.is_null() {
        return None;
    }
    let persist_ptr = persist_raw.cast::<IPersistFile>();
    let persist_vtbl = unsafe { &*(*persist_ptr).lpVtbl };
    let _persist_guard = ComPtr {
        ptr: persist_ptr,
        release_fn: persist_vtbl.Release,
    };

    let path_w = to_pcwstr(&lnk_path.to_string_lossy());
    let hr = unsafe { (persist_vtbl.Load)(persist_raw, path_w.as_ptr(), STGM_READ) };
    if hr < 0 {
        return None;
    }

    let mut buf = vec![0u16; 4096];
    let hr = unsafe {
        (shell_vtbl.GetPath)(
            shell_link_raw,
            buf.as_mut_ptr(),
            buf.len() as i32,
            std::ptr::null_mut(),
            0,
        )
    };
    if hr >= 0 && buf[0] != 0 {
        let target = unsafe { from_wide_ptr(buf.as_ptr()) };
        if !target.is_empty() {
            return Some(std::path::PathBuf::from(target));
        }
    }

    // GetPath で取得できない場合は IDList からの変換を試みる
    let mut pidl: *mut std::ffi::c_void = std::ptr::null_mut();
    let hr = unsafe { (shell_vtbl.GetIDList)(shell_link_raw, &raw mut pidl) };
    if hr >= 0 && !pidl.is_null() {
        buf.fill(0);
        let ok = unsafe { SHGetPathFromIDListW(pidl, buf.as_mut_ptr()) };
        unsafe {
            CoTaskMemFree(pidl);
        }
        if ok != 0 && buf[0] != 0 {
            let target = unsafe { from_wide_ptr(buf.as_ptr()) };
            if !target.is_empty() {
                return Some(std::path::PathBuf::from(target));
            }
        }
    }

    None
}
