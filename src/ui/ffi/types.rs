//! Win32 C ABI 構造体・基本型定義。
//!
//! 本ファイル内の `#[repr(C)]` 構造体および `#[allow(dead_code)]` が付されたフィールドは、
//! Win32 API と正確なメモリレイアウト・サイズ・アライメントを一致させるために必須である。
//! 未使用に見えるフィールドを削除・並べ替えすると未定義動作やメモリ破壊を招くため、
//! 構造体フィールドは絶対に削除しないこと。

use std::ptr::null_mut;

use super::consts::SW_SHOWNORMAL;

pub(crate) type HWND = isize;
pub(crate) type HINSTANCE = isize;
pub(crate) type HFONT = isize;
pub(crate) type HICON = isize;
pub(crate) type HCURSOR = isize;
pub(crate) type HBRUSH = isize;
pub(crate) type HMENU = isize;
pub(crate) type WPARAM = usize;
pub(crate) type LPARAM = isize;
pub(crate) type LRESULT = isize;
pub(crate) type BOOL = i32;
pub(crate) type BOOLEAN = u8;
pub(crate) type UINT = u32;
pub(crate) type DWORD = u32;
pub(crate) type HANDLE = isize;
pub(crate) type HDC = isize;
pub(crate) type COLORREF = u32;

#[repr(C)]
pub(crate) struct GUID {
    pub data1: u32,
    pub data2: u16,
    pub data3: u16,
    pub data4: [u8; 8],
}

#[repr(C)]
pub(crate) struct INITCOMMONCONTROLSEX {
    pub dwSize: DWORD,
    pub dwICC: DWORD,
}

#[repr(C)]
#[derive(Default)]
pub(crate) struct LUID {
    pub LowPart: DWORD,
    pub HighPart: i32,
}

#[repr(C)]
#[derive(Default)]
pub(crate) struct LUID_AND_ATTRIBUTES {
    pub Luid: LUID,
    pub Attributes: DWORD,
}

#[repr(C)]
#[derive(Default)]
pub(crate) struct TOKEN_PRIVILEGES {
    pub PrivilegeCount: DWORD,
    pub Privileges: [LUID_AND_ATTRIBUTES; 1],
}

#[repr(C)]
#[allow(dead_code)]
pub(crate) struct WNDCLASSEXW {
    pub cbSize: UINT,
    pub style: UINT,
    pub lpfnWndProc: Option<unsafe extern "system" fn(HWND, UINT, WPARAM, LPARAM) -> LRESULT>,
    pub cbClsExtra: i32,
    pub cbWndExtra: i32,
    pub hInstance: HINSTANCE,
    pub hIcon: HICON,
    pub hCursor: HCURSOR,
    pub hbrBackground: HBRUSH,
    pub lpszMenuName: *const u16,
    pub lpszClassName: *const u16,
    pub hIconSm: HICON,
}

impl Default for WNDCLASSEXW {
    fn default() -> Self {
        Self {
            cbSize: std::mem::size_of::<Self>() as UINT,
            style: 0,
            lpfnWndProc: None,
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: 0,
            hIcon: 0,
            hCursor: 0,
            hbrBackground: 0,
            lpszMenuName: null_mut(),
            lpszClassName: null_mut(),
            hIconSm: 0,
        }
    }
}

#[repr(C)]
#[derive(Default)]
#[allow(dead_code)]
pub(crate) struct MSG {
    pub hwnd: HWND,
    pub message: UINT,
    pub wParam: WPARAM,
    pub lParam: LPARAM,
    pub time: DWORD,
    pub pt: POINT,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub(crate) struct POINT {
    pub x: i32,
    pub y: i32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub(crate) struct RECT {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

#[repr(C)]
#[allow(dead_code)]
pub(crate) struct NMHDR {
    pub hwndFrom: HWND,
    pub idFrom: usize,
    pub code: UINT,
}

#[repr(C)]
#[allow(dead_code)]
pub(crate) struct NMLISTVIEW {
    pub hdr: NMHDR,
    pub iItem: i32,
    pub iSubItem: i32,
    pub uNewState: UINT,
    pub uOldState: UINT,
    pub uChanged: UINT,
    pub ptAction: POINT,
    pub lParam: LPARAM,
}

#[repr(C)]
#[allow(dead_code)]
pub(crate) struct NMITEMACTIVATE {
    pub hdr: NMHDR,
    pub iItem: i32,
    pub iSubItem: i32,
    pub uNewState: UINT,
    pub uOldState: UINT,
    pub uChanged: UINT,
    pub ptAction: POINT,
    pub lParam: LPARAM,
    pub uKeyFlags: UINT,
}

#[repr(C, packed(1))]
#[allow(dead_code)]
pub(crate) struct NMLVKEYDOWN {
    pub hdr: NMHDR,
    pub wVKey: u16,
    pub flags: UINT,
}

#[repr(C)]
#[allow(dead_code)]
pub(crate) struct DROPFILES {
    pub pFiles: DWORD,
    pub pt: POINT,
    pub fNC: BOOL,
    pub fWide: BOOL,
}

#[repr(C)]
#[allow(dead_code)]
pub(crate) struct HIGHCONTRASTW {
    pub cbSize: UINT,
    pub dwFlags: DWORD,
    pub lpszDefaultScheme: *mut u16,
}

impl Default for HIGHCONTRASTW {
    fn default() -> Self {
        Self {
            cbSize: std::mem::size_of::<Self>() as UINT,
            dwFlags: 0,
            lpszDefaultScheme: std::ptr::null_mut(),
        }
    }
}

#[repr(C)]
#[derive(Default)]
#[allow(dead_code)]
pub(crate) struct PAINTSTRUCT {
    pub hdc: HDC,
    pub fErase: BOOL,
    pub rcPaint: RECT,
    pub fRestore: BOOL,
    pub fIncUpdate: BOOL,
    pub rgbReserved: [u8; 32],
}

#[repr(C)]
#[allow(dead_code)]
pub(crate) struct NMCUSTOMDRAW {
    pub hdr: NMHDR,
    pub dwDrawStage: DWORD,
    pub hdc: HDC,
    pub rc: RECT,
    pub dwItemSpec: usize,
    pub uItemState: UINT,
    pub lItemlParam: LPARAM,
}

#[repr(C)]
#[allow(dead_code)]
pub(crate) struct NMLVCUSTOMDRAW {
    pub nmcd: NMCUSTOMDRAW,
    pub clrText: COLORREF,
    pub clrTextBk: COLORREF,
    pub iSubItem: i32,
    pub dwItemType: DWORD,
    pub clrFace: COLORREF,
    pub iIconEffect: i32,
    pub iIconPhase: i32,
    pub iPartId: i32,
    pub iStateId: i32,
    pub rcText: RECT,
    pub uAlign: UINT,
}

#[repr(C)]
#[allow(dead_code)]
pub(crate) struct LVCOLUMNW {
    pub mask: UINT,
    pub fmt: i32,
    pub cx: i32,
    pub pszText: *mut u16,
    pub cchTextMax: i32,
    pub iSubItem: i32,
    pub iImage: i32,
    pub iOrder: i32,
    pub cxMin: i32,
    pub cxDefault: i32,
    pub cxIdeal: i32,
}

impl Default for LVCOLUMNW {
    fn default() -> Self {
        Self {
            mask: 0,
            fmt: 0,
            cx: 0,
            pszText: null_mut(),
            cchTextMax: 0,
            iSubItem: 0,
            iImage: 0,
            iOrder: 0,
            cxMin: 0,
            cxDefault: 0,
            cxIdeal: 0,
        }
    }
}

#[repr(C)]
#[allow(dead_code)]
pub(crate) struct LVITEMW {
    pub mask: UINT,
    pub iItem: i32,
    pub iSubItem: i32,
    pub state: UINT,
    pub stateMask: UINT,
    pub pszText: *mut u16,
    pub cchTextMax: i32,
    pub iImage: i32,
    pub lParam: LPARAM,
    pub iIndent: i32,
    pub iGroupId: i32,
    pub cColumns: UINT,
    pub puColumns: *mut UINT,
    pub piColFmt: *mut i32,
    pub iGroup: i32,
}

impl Default for LVITEMW {
    fn default() -> Self {
        Self {
            mask: 0,
            iItem: 0,
            iSubItem: 0,
            state: 0,
            stateMask: 0,
            pszText: null_mut(),
            cchTextMax: 0,
            iImage: 0,
            lParam: 0,
            iIndent: 0,
            iGroupId: 0,
            cColumns: 0,
            puColumns: null_mut(),
            piColFmt: null_mut(),
            iGroup: 0,
        }
    }
}

#[repr(C)]
#[derive(Default)]
#[allow(dead_code)]
pub(crate) struct LOGFONTW {
    pub lfHeight: i32,
    pub lfWidth: i32,
    pub lfEscapement: i32,
    pub lfOrientation: i32,
    pub lfWeight: i32,
    pub lfItalic: u8,
    pub lfUnderline: u8,
    pub lfStrikeOut: u8,
    pub lfCharSet: u8,
    pub lfOutPrecision: u8,
    pub lfClipPrecision: u8,
    pub lfQuality: u8,
    pub lfPitchAndFamily: u8,
    pub lfFaceName: [u16; 32],
}

#[repr(C)]
#[allow(dead_code)]
pub(crate) struct SHELLEXECUTEINFOW {
    pub cbSize: DWORD,
    pub fMask: DWORD,
    pub hwnd: HWND,
    pub lpVerb: *const u16,
    pub lpFile: *const u16,
    pub lpParameters: *const u16,
    pub lpDirectory: *const u16,
    pub nShow: i32,
    pub hInstApp: isize,
    pub lpIDList: *mut std::ffi::c_void,
    pub lpClass: *const u16,
    pub hkeyClass: isize,
    pub dwHotKey: DWORD,
    pub hIconOrMonitor: isize,
    pub hProcess: isize,
}

impl Default for SHELLEXECUTEINFOW {
    fn default() -> Self {
        Self {
            cbSize: std::mem::size_of::<Self>() as DWORD,
            fMask: 0,
            hwnd: 0,
            lpVerb: null_mut(),
            lpFile: null_mut(),
            lpParameters: null_mut(),
            lpDirectory: null_mut(),
            nShow: SW_SHOWNORMAL,
            hInstApp: 0,
            lpIDList: null_mut(),
            lpClass: null_mut(),
            hkeyClass: 0,
            dwHotKey: 0,
            hIconOrMonitor: 0,
            hProcess: 0,
        }
    }
}

#[repr(C)]
#[derive(Default)]
#[allow(dead_code)]
pub(crate) struct MINMAXINFO {
    pub ptReserved: POINT,
    pub ptMaxSize: POINT,
    pub ptMaxPosition: POINT,
    pub ptMinTrackSize: POINT,
    pub ptMaxTrackSize: POINT,
}

#[repr(C)]
#[allow(dead_code)]
pub(crate) struct WINDOWPLACEMENT {
    pub length: UINT,
    pub flags: UINT,
    pub showCmd: UINT,
    pub ptMinPosition: POINT,
    pub ptMaxPosition: POINT,
    pub rcNormalPosition: RECT,
}

impl Default for WINDOWPLACEMENT {
    fn default() -> Self {
        Self {
            length: std::mem::size_of::<Self>() as UINT,
            flags: 0,
            showCmd: 0,
            ptMinPosition: POINT::default(),
            ptMaxPosition: POINT::default(),
            rcNormalPosition: RECT::default(),
        }
    }
}

#[repr(C)]
#[allow(dead_code)]
pub(crate) struct MONITORINFO {
    pub cbSize: DWORD,
    pub rcMonitor: RECT,
    pub rcWork: RECT,
    pub dwFlags: DWORD,
}

impl Default for MONITORINFO {
    fn default() -> Self {
        Self {
            cbSize: std::mem::size_of::<Self>() as DWORD,
            rcMonitor: RECT::default(),
            rcWork: RECT::default(),
            dwFlags: 0,
        }
    }
}

#[repr(C)]
#[allow(dead_code)]
pub(crate) struct HDITEMW {
    pub mask: UINT,
    pub cxy: i32,
    pub pszText: *mut u16,
    pub hbm: HANDLE,
    pub cchTextMax: i32,
    pub fmt: i32,
    pub lParam: LPARAM,
    pub iImage: i32,
    pub iOrder: i32,
    pub type_: UINT,
    pub pvFilter: *mut std::ffi::c_void,
    pub state: UINT,
}

impl Default for HDITEMW {
    fn default() -> Self {
        Self {
            mask: 0,
            cxy: 0,
            pszText: null_mut(),
            hbm: 0,
            cchTextMax: 0,
            fmt: 0,
            lParam: 0,
            iImage: 0,
            iOrder: 0,
            type_: 0,
            pvFilter: null_mut(),
            state: 0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::mem::{align_of, offset_of, size_of};

    #[test]
    fn test_nmlvkeydown_packed_abi() {
        assert_eq!(align_of::<NMLVKEYDOWN>(), 1);
        assert_eq!(offset_of!(NMLVKEYDOWN, wVKey), size_of::<NMHDR>());
        assert_eq!(offset_of!(NMLVKEYDOWN, flags), size_of::<NMHDR>() + 2);
        assert_eq!(size_of::<NMLVKEYDOWN>(), size_of::<NMHDR>() + 2 + 4);
    }

    #[test]
    fn test_nmitemactivate_abi_x64() {
        assert_eq!(size_of::<NMHDR>(), 24);
        assert_eq!(offset_of!(NMITEMACTIVATE, iItem), 24);
        assert_eq!(offset_of!(NMITEMACTIVATE, iSubItem), 28);
        assert_eq!(offset_of!(NMITEMACTIVATE, ptAction), 44);
        assert_eq!(offset_of!(NMITEMACTIVATE, lParam), 56);
        assert_eq!(offset_of!(NMITEMACTIVATE, uKeyFlags), 64);
        assert_eq!(size_of::<NMITEMACTIVATE>(), 72);
    }
}
