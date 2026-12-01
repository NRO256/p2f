#![allow(clippy::upper_case_acronyms)]
#![allow(non_snake_case)]

use std::ptr::null_mut;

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

pub(crate) const FOLDERID_DESKTOP: GUID = GUID {
    data1: 0xB4BFCC3A,
    data2: 0xDB2C,
    data3: 0x424C,
    data4: [0xB0, 0x29, 0x7F, 0xE9, 0x9A, 0x87, 0xC6, 0x41],
};

pub(crate) const FOLDERID_PROFILE: GUID = GUID {
    data1: 0x5E6C858F,
    data2: 0x0E22,
    data3: 0x4760,
    data4: [0x9A, 0xFE, 0xEA, 0x33, 0x17, 0xB6, 0x71, 0x73],
};

pub(crate) const CLSID_SHELL_LINK: GUID = GUID {
    data1: 0x00021401,
    data2: 0x0000,
    data3: 0x0000,
    data4: [0xC0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46],
};

pub(crate) const IID_ISHELL_LINK_W: GUID = GUID {
    data1: 0x000214F9,
    data2: 0x0000,
    data3: 0x0000,
    data4: [0xC0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46],
};

pub(crate) const IID_IPERSIST_FILE: GUID = GUID {
    data1: 0x0000010b,
    data2: 0x0000,
    data3: 0x0000,
    data4: [0xC0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46],
};

pub(crate) const CLSCTX_INPROC_SERVER: DWORD = 1;
pub(crate) const STGM_READ: DWORD = 0;
pub(crate) const COINIT_APARTMENTTHREADED: DWORD = 0x2;
pub(crate) const RPC_E_CHANGED_MODE: i32 = 0x8001_0106_u32 as i32;

pub(crate) const WS_OVERLAPPEDWINDOW: DWORD = 0x00CF_0000;
pub(crate) const WS_CLIPCHILDREN: DWORD = 0x0200_0000;
pub(crate) const WS_CHILD: DWORD = 0x4000_0000;
pub(crate) const WS_VISIBLE: DWORD = 0x1000_0000;
pub(crate) const WS_TABSTOP: DWORD = 0x0001_0000;
pub(crate) const WS_BORDER: DWORD = 0x0080_0000;
pub(crate) const WS_THICKFRAME: DWORD = 0x0004_0000;
pub(crate) const WS_MAXIMIZEBOX: DWORD = 0x0001_0000;
pub(crate) const WS_EX_CLIENTEDGE: DWORD = 0x0000_0200;

pub(crate) const ES_AUTOHSCROLL: DWORD = 0x0080;
pub(crate) const EM_SETSEL: UINT = 0x00B1;
pub(crate) const EN_SETFOCUS: usize = 0x0100;
pub(crate) const EN_CHANGE: usize = 0x0300;
pub(crate) const SS_NOPREFIX: DWORD = 0x0080;

pub(crate) const GMEM_MOVEABLE: UINT = 0x0002;
pub(crate) const GMEM_ZEROINIT: UINT = 0x0040;
pub(crate) const CF_UNICODETEXT: UINT = 13;
pub(crate) const CF_HDROP: UINT = 15;
pub(crate) const DROPEFFECT_COPY: DWORD = 1;
pub(crate) const DROPEFFECT_MOVE: DWORD = 2;

pub(crate) const BS_DEFPUSHBUTTON: DWORD = 0x0001;
pub(crate) const IDOK: usize = 1;
pub(crate) const IDCANCEL: usize = 2;

pub(crate) const LVS_REPORT: DWORD = 0x0001;
pub(crate) const LVS_SHOWSELALWAYS: DWORD = 0x0008;
pub(crate) const LVS_EX_FULLROWSELECT: DWORD = 0x0000_0020;
pub(crate) const LVS_EX_GRIDLINES: DWORD = 0x0000_0001;
pub(crate) const LVS_EX_DOUBLEBUFFER: DWORD = 0x0001_0000;

pub(crate) const WM_CREATE: UINT = 0x0001;
pub(crate) const WM_DESTROY: UINT = 0x0002;
pub(crate) const WM_SIZE: UINT = 0x0005;
pub(crate) const WM_ACTIVATE: UINT = 0x0006;
pub(crate) const WM_SETFOCUS: UINT = 0x0007;
pub(crate) const WA_INACTIVE: usize = 0;
pub(crate) const WM_SETREDRAW: UINT = 0x000B;
pub(crate) const WM_PAINT: UINT = 0x000F;
pub(crate) const WM_CLOSE: UINT = 0x0010;
pub(crate) const WM_SYSCOLORCHANGE: UINT = 0x0015;
pub(crate) const WM_SETTINGCHANGE: UINT = 0x001A;
pub(crate) const WM_SETFONT: UINT = 0x0030;
pub(crate) const WM_NOTIFY: UINT = 0x004E;
pub(crate) const WM_KEYDOWN: UINT = 0x0100;
pub(crate) const WM_SYSKEYDOWN: UINT = 0x0104;
pub(crate) const WM_COMMAND: UINT = 0x0111;
pub(crate) const WM_INITMENUPOPUP: UINT = 0x0117;
pub(crate) const WM_CTLCOLOREDIT: UINT = 0x0133;
pub(crate) const WM_DROPFILES: UINT = 0x0233;
pub(crate) const WM_CONTEXTMENU: UINT = 0x007B;
pub(crate) const WM_DPICHANGED: UINT = 0x02E0;
pub(crate) const WM_USER: UINT = 0x0400;
pub(crate) const WM_APP_WORKER_WAKEUP: UINT = 0x8001;
pub(crate) const GWLP_USERDATA: i32 = -21;
pub(crate) const DM_GETDEFID: UINT = WM_USER;
pub(crate) const DM_SETDEFID: UINT = WM_USER + 1;
pub(crate) const DC_HASDEFID: usize = 0x534B;

pub(crate) const SW_SHOWNORMAL: i32 = 1;
pub(crate) const SW_MAXIMIZE: i32 = 3;
pub(crate) const SW_SHOW: i32 = 5;
pub(crate) const CW_USEDEFAULT: i32 = 0x8000_0000_u32 as i32;

pub(crate) const COLOR_WINDOW: i32 = 5;
pub(crate) const COLOR_WINDOWTEXT: i32 = 8;
pub(crate) const COLOR_HIGHLIGHT: i32 = 13;
pub(crate) const COLOR_HIGHLIGHTTEXT: i32 = 14;
pub(crate) const COLOR_BTNFACE: i32 = 15;
pub(crate) const COLOR_3DSHADOW: i32 = 16;
pub(crate) const SPI_GETHIGHCONTRAST: UINT = 0x0042;
pub(crate) const HCF_HIGHCONTRASTON: DWORD = 0x0000_0001;
pub(crate) const IDC_ARROW: usize = 32512;

pub(crate) const DEFAULT_CHARSET: u8 = 1;
pub(crate) const CLEARTYPE_QUALITY: u8 = 5;

pub(crate) const ICC_LISTVIEW_CLASSES: DWORD = 0x0000_0001;
pub(crate) const ICC_BAR_CLASSES: DWORD = 0x0000_0004;
pub(crate) const ICC_PROGRESS_CLASS: DWORD = 0x0000_0020;

#[repr(C)]
pub(crate) struct INITCOMMONCONTROLSEX {
    pub dwSize: DWORD,
    pub dwICC: DWORD,
}

// ListView Messages
pub(crate) const LVM_FIRST: UINT = 0x1000;
pub(crate) const LVM_SETBKCOLOR: UINT = LVM_FIRST + 1;
pub(crate) const LVM_SETEXTENDEDLISTVIEWSTYLE: UINT = LVM_FIRST + 54;
pub(crate) const LVM_INSERTCOLUMNW: UINT = LVM_FIRST + 97;
pub(crate) const LVM_SETCOLUMNWIDTH: UINT = LVM_FIRST + 30;
pub(crate) const LVM_INSERTITEMW: UINT = LVM_FIRST + 77;
pub(crate) const LVM_SETITEMW: UINT = LVM_FIRST + 76;
pub(crate) const LVM_DELETEALLITEMS: UINT = LVM_FIRST + 9;
pub(crate) const LVM_GETNEXTITEM: UINT = LVM_FIRST + 12;
pub(crate) const LVM_SETTEXTCOLOR: UINT = LVM_FIRST + 36;
pub(crate) const LVM_SETTEXTBKCOLOR: UINT = LVM_FIRST + 38;
pub(crate) const LVM_SETITEMSTATE: UINT = LVM_FIRST + 43;
pub(crate) const LVM_GETITEMSTATE: UINT = LVM_FIRST + 44;
pub(crate) const LVM_ENSUREVISIBLE: UINT = LVM_FIRST + 19;
pub(crate) const LVM_GETITEMRECT: UINT = LVM_FIRST + 14;
pub(crate) const LVM_GETSELECTEDCOUNT: UINT = LVM_FIRST + 50;
pub(crate) const LVIR_BOUNDS: i32 = 0;

pub(crate) const LVCF_FMT: UINT = 0x0001;
pub(crate) const LVCF_WIDTH: UINT = 0x0002;
pub(crate) const LVCF_TEXT: UINT = 0x0004;
pub(crate) const LVCF_SUBITEM: UINT = 0x0008;

pub(crate) const LVCFMT_LEFT: i32 = 0x0000;
pub(crate) const LVCFMT_RIGHT: i32 = 0x0001;

pub(crate) const LVIF_TEXT: UINT = 0x0001;
pub(crate) const LVIF_STATE: UINT = 0x0008;

pub(crate) const LVIS_FOCUSED: UINT = 0x0001;
pub(crate) const LVIS_SELECTED: UINT = 0x0002;

pub(crate) const LVNI_SELECTED: i32 = 0x0002;
pub(crate) const LVNI_FOCUSED: i32 = 0x0001;

// Notifications
pub(crate) const NM_FIRST: UINT = 0;
pub(crate) const NM_DBLCLK: UINT = NM_FIRST.wrapping_sub(3);
pub(crate) const NM_RETURN: UINT = NM_FIRST.wrapping_sub(4);
pub(crate) const NM_SETFOCUS: UINT = NM_FIRST.wrapping_sub(7);
pub(crate) const NM_CUSTOMDRAW: UINT = NM_FIRST.wrapping_sub(12);
pub(crate) const LVN_FIRST: UINT = 0u32.wrapping_sub(100);
pub(crate) const LVN_ITEMCHANGED: UINT = LVN_FIRST.wrapping_sub(1);
pub(crate) const LVN_KEYDOWN: UINT = LVN_FIRST.wrapping_sub(55);
pub(crate) const LVN_COLUMNCLICK: UINT = LVN_FIRST.wrapping_sub(8);

pub(crate) const CDDS_PREPAINT: DWORD = 0x0000_0001;
pub(crate) const CDDS_ITEM: DWORD = 0x0001_0000;
pub(crate) const CDDS_ITEMPREPAINT: DWORD = CDDS_ITEM | CDDS_PREPAINT;
pub(crate) const CDRF_DODEFAULT: LRESULT = 0x0000_0000;
pub(crate) const CDRF_NEWFONT: LRESULT = 0x0000_0002;
pub(crate) const CDRF_NOTIFYITEMDRAW: LRESULT = 0x0000_0020;
pub(crate) const CDIS_SELECTED: UINT = 0x0001;

// StatusBar / ProgressBar Messages
pub(crate) const SB_SETTEXTW: UINT = WM_USER + 11;
pub(crate) const SB_SETPARTS: UINT = WM_USER + 4;
pub(crate) const PBM_SETPOS: UINT = WM_USER + 2;
pub(crate) const PBM_SETRANGE32: UINT = WM_USER + 6;

// Virtual Keys
pub(crate) const VK_BACK: usize = 0x08;
pub(crate) const VK_TAB: usize = 0x09;
pub(crate) const VK_RETURN: usize = 0x0D;
pub(crate) const VK_SHIFT: i32 = 0x10;
pub(crate) const VK_CONTROL: i32 = 0x11;
pub(crate) const VK_MENU: i32 = 0x12;
pub(crate) const VK_ESCAPE: usize = 0x1B;
pub(crate) const VK_SPACE: usize = 0x20;
pub(crate) const VK_LEFT: usize = 0x25;
pub(crate) const VK_UP: usize = 0x26;
pub(crate) const VK_RIGHT: usize = 0x27;
pub(crate) const VK_DELETE: usize = 0x2E;
pub(crate) const VK_1: usize = 0x31;
pub(crate) const VK_2: usize = 0x32;
pub(crate) const VK_9: usize = 0x39;
pub(crate) const VK_A: usize = 0x41;
pub(crate) const VK_C: usize = 0x43;
pub(crate) const VK_D: usize = 0x44;
pub(crate) const VK_F: usize = 0x46;
pub(crate) const VK_H: usize = 0x48;
pub(crate) const VK_I: usize = 0x49;
pub(crate) const VK_L: usize = 0x4C;
pub(crate) const VK_N: usize = 0x4E;
pub(crate) const VK_R: usize = 0x52;
pub(crate) const VK_T: usize = 0x54;
pub(crate) const VK_U: usize = 0x55;
pub(crate) const VK_V: usize = 0x56;
pub(crate) const VK_X: usize = 0x58;
pub(crate) const VK_OEM_PLUS: usize = 0xBB;
pub(crate) const VK_OEM_MINUS: usize = 0xBD;
pub(crate) const VK_F2: usize = 0x71;
pub(crate) const VK_F5: usize = 0x74;
pub(crate) const VK_F6: usize = 0x75;
pub(crate) const VK_F7: usize = 0x76;

pub(crate) const MB_OK: UINT = 0x0000_0000;
pub(crate) const MB_YESNO: UINT = 0x0000_0004;
pub(crate) const MB_ICONERROR: UINT = 0x0000_0010;
pub(crate) const MB_ICONQUESTION: UINT = 0x0000_0020;
pub(crate) const MB_ICONWARNING: UINT = 0x0000_0030;
pub(crate) const MB_ICONINFORMATION: UINT = 0x0000_0040;
pub(crate) const MB_DEFBUTTON2: UINT = 0x0000_0100;
pub(crate) const IDYES: i32 = 6;

// Power / ExitWindowsEx / Privilege Flags
pub(crate) const EWX_LOGOFF: UINT = 0x0000_0000;
pub(crate) const EWX_SHUTDOWN: UINT = 0x0000_0001;
pub(crate) const EWX_REBOOT: UINT = 0x0000_0002;
pub(crate) const EWX_POWEROFF: UINT = 0x0000_0008;
pub(crate) const SHTDN_REASON_FLAG_PLANNED: DWORD = 0x8000_0000;
pub(crate) const TOKEN_ADJUST_PRIVILEGES: DWORD = 0x0020;
pub(crate) const TOKEN_QUERY: DWORD = 0x0008;
pub(crate) const SE_PRIVILEGE_ENABLED: DWORD = 0x0000_0002;
pub(crate) const ERROR_SUCCESS: DWORD = 0;
pub(crate) const ERROR_CANCELLED: DWORD = 1223;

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

// Menu Flags
pub(crate) const MF_STRING: UINT = 0x0000_0000;
pub(crate) const MF_UNCHECKED: UINT = 0x0000_0000;
pub(crate) const MF_CHECKED: UINT = 0x0000_0008;
pub(crate) const MF_POPUP: UINT = 0x0000_0010;
pub(crate) const MF_BYPOSITION: UINT = 0x0000_0400;
pub(crate) const MF_SEPARATOR: UINT = 0x0000_0800;
pub(crate) const MF_BYCOMMAND: UINT = 0x0000_0000;
pub(crate) const MF_ENABLED: UINT = 0x0000_0000;
pub(crate) const MF_GRAYED: UINT = 0x0000_0001;

pub(crate) const TPM_LEFTALIGN: UINT = 0x0000;
pub(crate) const TPM_RIGHTBUTTON: UINT = 0x0002;
pub(crate) const TPM_RETURNCMD: UINT = 0x0100;

pub(crate) const SEE_MASK_INVOKEIDLIST: DWORD = 0x0000_000C;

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

#[link(name = "user32")]
unsafe extern "system" {
    pub(crate) fn RegisterClassExW(lpwcx: *const WNDCLASSEXW) -> u16;
    pub(crate) fn CreateWindowExW(
        dwExStyle: DWORD,
        lpClassName: *const u16,
        lpWindowName: *const u16,
        dwStyle: DWORD,
        X: i32,
        Y: i32,
        nWidth: i32,
        nHeight: i32,
        hWndParent: HWND,
        hMenu: HMENU,
        hInstance: HINSTANCE,
        lpParam: *mut std::ffi::c_void,
    ) -> HWND;
    pub(crate) fn DefWindowProcW(hWnd: HWND, Msg: UINT, wParam: WPARAM, lParam: LPARAM) -> LRESULT;
    pub(crate) fn ShowWindow(hWnd: HWND, nCmdShow: i32) -> BOOL;
    pub(crate) fn UpdateWindow(hWnd: HWND) -> BOOL;
    pub(crate) fn InvalidateRect(hWnd: HWND, lpRect: *const RECT, bErase: BOOL) -> BOOL;
    pub(crate) fn GetMessageW(
        lpMsg: *mut MSG,
        hWnd: HWND,
        wMsgFilterMin: UINT,
        wMsgFilterMax: UINT,
    ) -> BOOL;
    pub(crate) fn TranslateMessage(lpMsg: *const MSG) -> BOOL;
    pub(crate) fn DispatchMessageW(lpMsg: *const MSG) -> LRESULT;
    pub(crate) fn IsDialogMessageW(hDlg: HWND, lpMsg: *const MSG) -> BOOL;
    pub(crate) fn PostQuitMessage(nExitCode: i32);
    pub(crate) fn DestroyWindow(hWnd: HWND) -> BOOL;
    pub(crate) fn EnableWindow(hWnd: HWND, bEnable: BOOL) -> BOOL;
    pub(crate) fn SetWindowTextW(hWnd: HWND, lpString: *const u16) -> BOOL;
    pub(crate) fn GetWindowTextW(hWnd: HWND, lpString: *mut u16, nMaxCount: i32) -> i32;
    pub(crate) fn GetWindowTextLengthW(hWnd: HWND) -> i32;
    pub(crate) fn GetClientRect(hWnd: HWND, lpRect: *mut RECT) -> BOOL;
    pub(crate) fn MoveWindow(
        hWnd: HWND,
        X: i32,
        Y: i32,
        nWidth: i32,
        nHeight: i32,
        bRepaint: BOOL,
    ) -> BOOL;
    pub(crate) fn SetFocus(hWnd: HWND) -> HWND;
    pub(crate) fn GetFocus() -> HWND;
    pub(crate) fn GetActiveWindow() -> HWND;
    pub(crate) fn SetForegroundWindow(hWnd: HWND) -> BOOL;
    pub(crate) fn GetWindowLongPtrW(hWnd: HWND, nIndex: i32) -> isize;
    pub(crate) fn SetWindowLongPtrW(hWnd: HWND, nIndex: i32, dwNewLong: isize) -> isize;
    pub(crate) fn IsWindow(hWnd: HWND) -> BOOL;
    pub(crate) fn IsChild(hWndParent: HWND, hWnd: HWND) -> BOOL;
    pub(crate) fn IsZoomed(hWnd: HWND) -> BOOL;
    pub(crate) fn SendMessageW(hWnd: HWND, Msg: UINT, wParam: WPARAM, lParam: LPARAM) -> LRESULT;
    pub(crate) fn PostMessageW(hWnd: HWND, Msg: UINT, wParam: WPARAM, lParam: LPARAM) -> BOOL;
    pub(crate) fn LoadCursorW(hInstance: HINSTANCE, lpCursorName: *const u16) -> HCURSOR;
    pub(crate) fn MessageBoxW(
        hWnd: HWND,
        lpText: *const u16,
        lpCaption: *const u16,
        uType: UINT,
    ) -> i32;
    pub(crate) fn MessageBeep(uType: UINT) -> BOOL;
    pub(crate) fn GetKeyState(nVirtKey: i32) -> i16;
    pub(crate) fn GetDpiForWindow(hwnd: HWND) -> UINT;
    pub(crate) fn AdjustWindowRectExForDpi(
        lpRect: *mut RECT,
        dwStyle: DWORD,
        bMenu: BOOL,
        dwExStyle: DWORD,
        dpi: UINT,
    ) -> BOOL;
    pub(crate) fn CreateMenu() -> HMENU;
    pub(crate) fn CreatePopupMenu() -> HMENU;
    pub(crate) fn AppendMenuW(
        hMenu: HMENU,
        uFlags: UINT,
        uIDNewItem: usize,
        lpNewItem: *const u16,
    ) -> BOOL;
    pub(crate) fn DeleteMenu(hMenu: HMENU, uPosition: UINT, uFlags: UINT) -> BOOL;
    pub(crate) fn GetMenuItemCount(hMenu: HMENU) -> i32;
    pub(crate) fn SetMenu(hWnd: HWND, hMenu: HMENU) -> BOOL;
    pub(crate) fn DestroyMenu(hMenu: HMENU) -> BOOL;
    pub(crate) fn EnableMenuItem(hMenu: HMENU, uIDEnableItem: UINT, uEnable: UINT) -> BOOL;
    pub(crate) fn TrackPopupMenu(
        hMenu: HMENU,
        uFlags: UINT,
        x: i32,
        y: i32,
        nReserved: i32,
        hWnd: HWND,
        prcRect: *const RECT,
    ) -> BOOL;
    pub(crate) fn ClientToScreen(hWnd: HWND, lpPoint: *mut POINT) -> BOOL;
    pub(crate) fn ScreenToClient(hWnd: HWND, lpPoint: *mut POINT) -> BOOL;
    pub(crate) fn GetWindowRect(hWnd: HWND, lpRect: *mut RECT) -> BOOL;
    pub(crate) fn BeginPaint(hWnd: HWND, lpPaint: *mut PAINTSTRUCT) -> HDC;
    pub(crate) fn EndPaint(hWnd: HWND, lpPaint: *const PAINTSTRUCT) -> BOOL;
    pub(crate) fn FrameRect(hDC: HDC, lprc: *const RECT, hbr: HANDLE) -> i32;
    pub(crate) fn GetSysColor(nIndex: i32) -> DWORD;
    pub(crate) fn GetSysColorBrush(nIndex: i32) -> HANDLE;
    pub(crate) fn SystemParametersInfoW(
        uiAction: UINT,
        uiParam: UINT,
        pvParam: *mut std::ffi::c_void,
        fWinIni: UINT,
    ) -> BOOL;
    pub(crate) fn ExitWindowsEx(uFlags: UINT, dwReason: DWORD) -> BOOL;
    pub(crate) fn LockWorkStation() -> BOOL;
    pub(crate) fn OpenClipboard(hWndNewOwner: HWND) -> BOOL;
    pub(crate) fn CloseClipboard() -> BOOL;
    pub(crate) fn EmptyClipboard() -> BOOL;
    pub(crate) fn SetClipboardData(uFormat: UINT, hMem: HANDLE) -> HANDLE;
    pub(crate) fn GetClipboardData(uFormat: UINT) -> HANDLE;
    pub(crate) fn IsClipboardFormatAvailable(format: UINT) -> BOOL;
    pub(crate) fn RegisterClipboardFormatW(lpszFormat: *const u16) -> UINT;
    pub(crate) fn CheckMenuItem(hMenu: HMENU, uIDCheckItem: UINT, uCheck: UINT) -> DWORD;
}

#[link(name = "shell32")]
unsafe extern "system" {
    pub(crate) fn ShellExecuteW(
        hwnd: HWND,
        lpOperation: *const u16,
        lpFile: *const u16,
        lpParameters: *const u16,
        lpDirectory: *const u16,
        nShowCmd: i32,
    ) -> isize;
    pub(crate) fn ShellExecuteExW(pExecInfo: *mut SHELLEXECUTEINFOW) -> BOOL;
    pub(crate) fn SHGetKnownFolderPath(
        rfid: *const GUID,
        dwFlags: DWORD,
        hToken: isize,
        ppszPath: *mut *mut u16,
    ) -> i32;
    pub(crate) fn SHGetPathFromIDListW(pidl: *const std::ffi::c_void, pszPath: *mut u16) -> BOOL;
    pub(crate) fn DragAcceptFiles(hWnd: HWND, fAccept: BOOL);
    pub(crate) fn DragQueryFileW(hDrop: HANDLE, iFile: UINT, lpszFile: *mut u16, cch: UINT)
    -> UINT;
    pub(crate) fn DragQueryPoint(hDrop: HANDLE, ppt: *mut POINT) -> BOOL;
    pub(crate) fn DragFinish(hDrop: HANDLE);
}

#[link(name = "kernel32")]
unsafe extern "system" {
    pub(crate) fn GetModuleHandleW(lpModuleName: *const u16) -> HINSTANCE;
    pub(crate) fn GetCurrentProcess() -> HANDLE;
    pub(crate) fn CloseHandle(hObject: HANDLE) -> BOOL;
    pub(crate) fn GetLastError() -> DWORD;
    pub(crate) fn GlobalAlloc(uFlags: UINT, dwBytes: usize) -> HANDLE;
    pub(crate) fn GlobalSize(hMem: HANDLE) -> usize;
    pub(crate) fn GlobalLock(hMem: HANDLE) -> *mut std::ffi::c_void;
    pub(crate) fn GlobalUnlock(hMem: HANDLE) -> BOOL;
    pub(crate) fn GlobalFree(hMem: HANDLE) -> HANDLE;
}

#[link(name = "advapi32")]
unsafe extern "system" {
    pub(crate) fn OpenProcessToken(
        ProcessHandle: HANDLE,
        DesiredAccess: DWORD,
        TokenHandle: *mut HANDLE,
    ) -> BOOL;
    pub(crate) fn LookupPrivilegeValueW(
        lpSystemName: *const u16,
        lpName: *const u16,
        lpLuid: *mut LUID,
    ) -> BOOL;
    pub(crate) fn AdjustTokenPrivileges(
        TokenHandle: HANDLE,
        DisableAllPrivileges: BOOL,
        NewState: *const TOKEN_PRIVILEGES,
        BufferLength: DWORD,
        PreviousState: *mut std::ffi::c_void,
        ReturnLength: *mut DWORD,
    ) -> BOOL;
}

#[link(name = "powrprof")]
unsafe extern "system" {
    pub(crate) fn SetSuspendState(
        bHibernate: BOOLEAN,
        bForce: BOOLEAN,
        bWakeupEventsDisabled: BOOLEAN,
    ) -> BOOLEAN;
}

#[link(name = "gdi32")]
unsafe extern "system" {
    pub(crate) fn CreateFontIndirectW(lplf: *const LOGFONTW) -> HFONT;
    pub(crate) fn CreateSolidBrush(color: COLORREF) -> HBRUSH;
    pub(crate) fn SetBkColor(hdc: HDC, color: COLORREF) -> COLORREF;
    pub(crate) fn SetTextColor(hdc: HDC, color: COLORREF) -> COLORREF;
    pub(crate) fn DeleteObject(ho: isize) -> BOOL;
}

#[link(name = "comctl32")]
unsafe extern "system" {
    pub(crate) fn InitCommonControlsEx(picce: *const INITCOMMONCONTROLSEX) -> BOOL;
}

#[link(name = "ole32")]
unsafe extern "system" {
    pub(crate) fn OleInitialize(pvReserved: *mut std::ffi::c_void) -> i32;
    pub(crate) fn OleUninitialize();
    pub(crate) fn CoInitializeEx(pvReserved: *mut std::ffi::c_void, dwCoInit: DWORD) -> i32;
    pub(crate) fn CoUninitialize();
    pub(crate) fn CoCreateInstance(
        rclsid: *const GUID,
        pUnkOuter: *mut std::ffi::c_void,
        dwClsContext: DWORD,
        riid: *const GUID,
        ppv: *mut *mut std::ffi::c_void,
    ) -> i32;
    pub(crate) fn CoTaskMemFree(pv: *mut std::ffi::c_void);
}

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
