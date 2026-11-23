use std::ffi::c_void;
use std::ptr::null_mut;
use std::sync::OnceLock;

use super::ffi::{DWORD, HINSTANCE, HWND};
use super::helpers::to_pcwstr;

const LOAD_LIBRARY_SEARCH_SYSTEM32: DWORD = 0x0000_0800;
const NOTIFICATION_KIND_ACTION_COMPLETED: i32 = 2;
const NOTIFICATION_PROCESSING_MOST_RECENT: i32 = 3;
const ACTIVITY_ID: &str = "P2F.StatusNotice";

#[repr(C)]
struct IRawElementProviderSimple {
    lp_vtbl: *const IUnknownVtbl,
}

#[repr(C)]
struct IUnknownVtbl {
    query_interface: unsafe extern "system" fn(
        this: *mut IRawElementProviderSimple,
        riid: *const c_void,
        ppv: *mut *mut c_void,
    ) -> i32,
    add_ref: unsafe extern "system" fn(this: *mut IRawElementProviderSimple) -> u32,
    release: unsafe extern "system" fn(this: *mut IRawElementProviderSimple) -> u32,
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn LoadLibraryExW(lpLibFileName: *const u16, hFile: *mut c_void, dwFlags: DWORD) -> HINSTANCE;
    fn GetProcAddress(hModule: HINSTANCE, lpProcName: *const u8) -> *const c_void;
}

#[link(name = "oleaut32")]
unsafe extern "system" {
    fn SysAllocString(psz: *const u16) -> *mut u16;
    fn SysFreeString(bstrString: *mut u16);
}

type UiaClientsAreListeningFn = unsafe extern "system" fn() -> i32;
type UiaHostProviderFromHwndFn =
    unsafe extern "system" fn(hwnd: HWND, pp_provider: *mut *mut IRawElementProviderSimple) -> i32;
type UiaRaiseNotificationEventFn = unsafe extern "system" fn(
    provider: *mut IRawElementProviderSimple,
    notification_kind: i32,
    notification_processing: i32,
    display_string: *const u16,
    activity_id: *const u16,
) -> i32;

#[derive(Clone, Copy)]
struct UiaApi {
    clients_are_listening: UiaClientsAreListeningFn,
    host_provider_from_hwnd: UiaHostProviderFromHwndFn,
    raise_notification_event: UiaRaiseNotificationEventFn,
}

fn load_uia_api() -> Option<UiaApi> {
    static CACHE: OnceLock<Option<UiaApi>> = OnceLock::new();
    *CACHE.get_or_init(|| unsafe {
        let dll_w = to_pcwstr("UIAutomationCore.dll");
        let hmod = LoadLibraryExW(dll_w.as_ptr(), null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32);
        if hmod == 0 {
            return None;
        }
        let p_listening = GetProcAddress(hmod, c"UiaClientsAreListening".as_ptr().cast());
        let p_host = GetProcAddress(hmod, c"UiaHostProviderFromHwnd".as_ptr().cast());
        let p_notify = GetProcAddress(hmod, c"UiaRaiseNotificationEvent".as_ptr().cast());
        if p_listening.is_null() || p_host.is_null() || p_notify.is_null() {
            return None;
        }
        Some(UiaApi {
            clients_are_listening: std::mem::transmute::<*const c_void, UiaClientsAreListeningFn>(
                p_listening,
            ),
            host_provider_from_hwnd: std::mem::transmute::<
                *const c_void,
                UiaHostProviderFromHwndFn,
            >(p_host),
            raise_notification_event: std::mem::transmute::<
                *const c_void,
                UiaRaiseNotificationEventFn,
            >(p_notify),
        })
    })
}

struct ProviderGuard(*mut IRawElementProviderSimple);

impl Drop for ProviderGuard {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                let vtbl = (*self.0).lp_vtbl;
                if !vtbl.is_null() {
                    ((*vtbl).release)(self.0);
                }
            }
        }
    }
}

struct Bstr(*mut u16);

impl Bstr {
    fn from_str(s: &str) -> Option<Self> {
        let wide = to_pcwstr(s);
        let ptr = unsafe { SysAllocString(wide.as_ptr()) };
        if ptr.is_null() { None } else { Some(Self(ptr)) }
    }

    fn as_ptr(&self) -> *const u16 {
        self.0
    }
}

impl Drop for Bstr {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                SysFreeString(self.0);
            }
        }
    }
}

pub(crate) fn notify_screen_reader(hwnd: HWND, message: &str) {
    if hwnd == 0 || message.trim().is_empty() {
        return;
    }
    let Some(api) = load_uia_api() else {
        return;
    };
    if unsafe { (api.clients_are_listening)() } == 0 {
        return;
    }

    let mut provider: *mut IRawElementProviderSimple = null_mut();
    let hr = unsafe { (api.host_provider_from_hwnd)(hwnd, &raw mut provider) };
    if hr < 0 || provider.is_null() {
        return;
    }
    let _provider_guard = ProviderGuard(provider);

    let Some(display_bstr) = Bstr::from_str(message) else {
        return;
    };
    let Some(activity_bstr) = Bstr::from_str(ACTIVITY_ID) else {
        return;
    };

    unsafe {
        let _ = (api.raise_notification_event)(
            provider,
            NOTIFICATION_KIND_ACTION_COMPLETED,
            NOTIFICATION_PROCESSING_MOST_RECENT,
            display_bstr.as_ptr(),
            activity_bstr.as_ptr(),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_notify_screen_reader_safe_noop_and_bstr_roundtrip() {
        notify_screen_reader(0, "テスト通知");
        notify_screen_reader(0, "");

        let bstr = Bstr::from_str("テスト通知").expect("BSTR allocation should succeed");
        assert!(!bstr.as_ptr().is_null());

        let _ = load_uia_api();
    }
}
