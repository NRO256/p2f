use super::types::{DWORD, GUID};

#[repr(C)]
pub(crate) struct IShellLinkW {
    pub lpVtbl: *const IShellLinkWVtbl,
}

#[repr(C)]
#[allow(dead_code)]
pub(crate) struct IShellLinkWVtbl {
    pub QueryInterface: unsafe extern "system" fn(
        this: *mut std::ffi::c_void,
        riid: *const GUID,
        ppvObject: *mut *mut std::ffi::c_void,
    ) -> i32,
    pub AddRef: unsafe extern "system" fn(this: *mut std::ffi::c_void) -> u32,
    pub Release: unsafe extern "system" fn(this: *mut std::ffi::c_void) -> u32,
    pub GetPath: unsafe extern "system" fn(
        this: *mut std::ffi::c_void,
        pszFile: *mut u16,
        cch: i32,
        pfd: *mut std::ffi::c_void,
        fFlags: DWORD,
    ) -> i32,
    pub GetIDList: unsafe extern "system" fn(
        this: *mut std::ffi::c_void,
        ppidl: *mut *mut std::ffi::c_void,
    ) -> i32,
}

#[repr(C)]
pub(crate) struct IPersistFile {
    pub lpVtbl: *const IPersistFileVtbl,
}

#[repr(C)]
#[allow(dead_code)]
pub(crate) struct IPersistFileVtbl {
    pub QueryInterface: unsafe extern "system" fn(
        this: *mut std::ffi::c_void,
        riid: *const GUID,
        ppvObject: *mut *mut std::ffi::c_void,
    ) -> i32,
    pub AddRef: unsafe extern "system" fn(this: *mut std::ffi::c_void) -> u32,
    pub Release: unsafe extern "system" fn(this: *mut std::ffi::c_void) -> u32,
    pub GetClassID:
        unsafe extern "system" fn(this: *mut std::ffi::c_void, pClassID: *mut GUID) -> i32,
    pub IsDirty: unsafe extern "system" fn(this: *mut std::ffi::c_void) -> i32,
    pub Load: unsafe extern "system" fn(
        this: *mut std::ffi::c_void,
        pszFileName: *const u16,
        dwMode: DWORD,
    ) -> i32,
}
