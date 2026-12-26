use super::types::{DWORD, GUID, LRESULT, UINT};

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
pub(crate) const WS_VSCROLL: DWORD = 0x0020_0000;
pub(crate) const WS_BORDER: DWORD = 0x0080_0000;
pub(crate) const WS_THICKFRAME: DWORD = 0x0004_0000;
pub(crate) const WS_MAXIMIZEBOX: DWORD = 0x0001_0000;
pub(crate) const WS_MINIMIZEBOX: DWORD = 0x0002_0000;
pub(crate) const WS_EX_CLIENTEDGE: DWORD = 0x0000_0200;
pub(crate) const SPI_SETHIGHCONTRAST: usize = 0x0043;

pub(crate) const ES_MULTILINE: DWORD = 0x0004;
pub(crate) const ES_AUTOVSCROLL: DWORD = 0x0040;
pub(crate) const ES_AUTOHSCROLL: DWORD = 0x0080;
pub(crate) const ES_READONLY: DWORD = 0x0800;
pub(crate) const EM_SETSEL: UINT = 0x00B1;
pub(crate) const EM_SETLIMITTEXT: UINT = 0x00C5;
pub(crate) const EN_SETFOCUS: usize = 0x0100;
pub(crate) const EN_CHANGE: usize = 0x0300;
pub(crate) const SS_NOPREFIX: DWORD = 0x0080;

pub(crate) const GMEM_MOVEABLE: UINT = 0x0002;
pub(crate) const GMEM_ZEROINIT: UINT = 0x0040;
pub(crate) const CF_UNICODETEXT: UINT = 13;
pub(crate) const CF_HDROP: UINT = 15;
pub(crate) const DROPEFFECT_COPY: DWORD = 1;
pub(crate) const DROPEFFECT_MOVE: DWORD = 2;

pub(crate) const BS_PUSHBUTTON: DWORD = 0x0000;
pub(crate) const BS_DEFPUSHBUTTON: DWORD = 0x0001;
pub(crate) const BS_TYPEMASK: DWORD = 0x000F;
pub(crate) const BM_SETSTYLE: UINT = 0x00F4;
pub(crate) const IDOK: usize = 1;
pub(crate) const IDCANCEL: usize = 2;

pub(crate) const LVS_REPORT: DWORD = 0x0001;
pub(crate) const LVS_SHOWSELALWAYS: DWORD = 0x0008;
pub(crate) const LVS_EX_FULLROWSELECT: DWORD = 0x0000_0020;
pub(crate) const LVS_EX_GRIDLINES: DWORD = 0x0000_0001;
pub(crate) const LVS_EX_DOUBLEBUFFER: DWORD = 0x0001_0000;

pub(crate) const WM_CREATE: UINT = 0x0001;
pub(crate) const WM_DESTROY: UINT = 0x0002;
pub(crate) const WM_MOVE: UINT = 0x0003;
pub(crate) const WM_SIZE: UINT = 0x0005;
pub(crate) const WM_ACTIVATE: UINT = 0x0006;
pub(crate) const WM_SETFOCUS: UINT = 0x0007;
pub(crate) const WA_INACTIVE: usize = 0;
pub(crate) const WM_SETREDRAW: UINT = 0x000B;
pub(crate) const WM_PAINT: UINT = 0x000F;
pub(crate) const WM_CLOSE: UINT = 0x0010;
pub(crate) const WM_ERASEBKGND: UINT = 0x0014;
pub(crate) const WM_SYSCOLORCHANGE: UINT = 0x0015;
pub(crate) const WM_SETTINGCHANGE: UINT = 0x001A;
pub(crate) const WM_SETFONT: UINT = 0x0030;
pub(crate) const WM_GETFONT: UINT = 0x0031;
pub(crate) const WM_NOTIFY: UINT = 0x004E;
pub(crate) const WM_KEYDOWN: UINT = 0x0100;
pub(crate) const WM_SYSKEYDOWN: UINT = 0x0104;
pub(crate) const WM_COMMAND: UINT = 0x0111;
pub(crate) const WM_TIMER: UINT = 0x0113;
pub(crate) const WM_INITMENUPOPUP: UINT = 0x0117;
pub(crate) const WM_CTLCOLOREDIT: UINT = 0x0133;
pub(crate) const WM_CTLCOLORBTN: UINT = 0x0135;
pub(crate) const WM_CTLCOLORDLG: UINT = 0x0136;
pub(crate) const WM_CTLCOLORSTATIC: UINT = 0x0138;
pub(crate) const DWMWA_USE_IMMERSIVE_DARK_MODE_OLD: DWORD = 19;
pub(crate) const DWMWA_USE_IMMERSIVE_DARK_MODE: DWORD = 20;
pub(crate) const HKEY_CURRENT_USER: isize = 0x8000_0001_u32 as i32 as isize;
pub(crate) const RRF_RT_REG_DWORD: DWORD = 0x0000_0010;
pub(crate) const WM_DROPFILES: UINT = 0x0233;
pub(crate) const WM_CONTEXTMENU: UINT = 0x007B;
pub(crate) const WM_SETICON: UINT = 0x0080;
pub(crate) const WM_NCDESTROY: UINT = 0x0082;
pub(crate) const ICON_SMALL: usize = 0;
pub(crate) const ICON_BIG: usize = 1;
pub(crate) const IMAGE_ICON: UINT = 1;
pub(crate) const LR_DEFAULTCOLOR: UINT = 0x0000;
pub(crate) const LR_SHARED: UINT = 0x8000;
pub(crate) const IDI_APP_ICON: usize = 1;
pub(crate) const WM_DPICHANGED: UINT = 0x02E0;
pub(crate) const WM_USER: UINT = 0x0400;
pub(crate) const WM_APP_WORKER_WAKEUP: UINT = 0x8001;
pub(crate) const WM_APP_STARTUP_LOAD: UINT = 0x8002;
pub(crate) const GWLP_USERDATA: i32 = -21;
pub(crate) const DM_GETDEFID: UINT = WM_USER;
pub(crate) const DM_SETDEFID: UINT = WM_USER + 1;
pub(crate) const DC_HASDEFID: usize = 0x534B;

pub(crate) const SW_SHOWNORMAL: i32 = 1;
pub(crate) const SW_SHOWMINIMIZED: UINT = 2;
pub(crate) const SW_SHOWMAXIMIZED: UINT = 3;
pub(crate) const SW_MAXIMIZE: i32 = 3;
pub(crate) const SW_SHOW: i32 = 5;
pub(crate) const WPF_RESTORETOMAXIMIZED: UINT = 0x0002;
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
pub(crate) const LVM_SETITEMCOUNT: UINT = LVM_FIRST + 47;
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
pub(crate) const CDRF_SKIPDEFAULT: LRESULT = 0x0000_0004;
pub(crate) const CDRF_NOTIFYITEMDRAW: LRESULT = 0x0000_0020;

pub(crate) const TRANSPARENT: i32 = 1;
pub(crate) const PS_SOLID: i32 = 0;
pub(crate) const DT_LEFT: UINT = 0x0000_0000;
pub(crate) const DT_RIGHT: UINT = 0x0000_0002;
pub(crate) const DT_VCENTER: UINT = 0x0000_0004;
pub(crate) const DT_SINGLELINE: UINT = 0x0000_0020;
pub(crate) const DT_NOPREFIX: UINT = 0x0000_0800;
pub(crate) const DT_END_ELLIPSIS: UINT = 0x0000_8000;

// StatusBar / ProgressBar Messages
pub(crate) const SB_SETPARTS: UINT = WM_USER + 4;
pub(crate) const SB_GETPARTS: UINT = WM_USER + 6;
pub(crate) const SB_SETTEXTW: UINT = WM_USER + 11;
pub(crate) const SB_GETTEXTLENGTHW: UINT = WM_USER + 12;
pub(crate) const SB_GETTEXTW: UINT = WM_USER + 13;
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

// PlaySoundW Flags
pub(crate) const SND_ASYNC: DWORD = 0x0001;
pub(crate) const SND_NODEFAULT: DWORD = 0x0002;
pub(crate) const SND_MEMORY: DWORD = 0x0004;

// Window / MinMax / Subclass
pub(crate) const WM_GETMINMAXINFO: UINT = 0x0024;
pub(crate) const WM_CHAR: UINT = 0x0102;
pub(crate) const GWLP_WNDPROC: i32 = -4;
pub(crate) const GWL_STYLE: i32 = -16;

// ListView / Header
pub(crate) const LVM_GETCOLUMNWIDTH: UINT = LVM_FIRST + 29;
pub(crate) const LVM_GETHEADER: UINT = LVM_FIRST + 31;
pub(crate) const HDM_FIRST: UINT = 0x1200;
pub(crate) const HDM_GETITEMW: UINT = HDM_FIRST + 11;
pub(crate) const HDM_SETITEMW: UINT = HDM_FIRST + 12;
pub(crate) const HDI_TEXT: UINT = 0x0002;
pub(crate) const HDI_FORMAT: UINT = 0x0004;
pub(crate) const HDF_RIGHT: i32 = 0x0001;
pub(crate) const HDF_SORTDOWN: i32 = 0x0200;
pub(crate) const HDF_SORTUP: i32 = 0x0400;

// Monitor
pub(crate) const MONITOR_DEFAULTTONEAREST: DWORD = 0x0000_0002;
