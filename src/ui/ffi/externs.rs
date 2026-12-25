use super::types::*;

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
    pub(crate) fn IsWindowEnabled(hWnd: HWND) -> BOOL;
    pub(crate) fn IsChild(hWndParent: HWND, hWnd: HWND) -> BOOL;
    pub(crate) fn GetClassNameW(hWnd: HWND, lpClassName: *mut u16, nMaxCount: i32) -> i32;
    pub(crate) fn GetDlgCtrlID(hWnd: HWND) -> i32;
    pub(crate) fn GetDlgItem(hDlg: HWND, nIDDlgItem: i32) -> HWND;
    pub(crate) fn GetWindowPlacement(hWnd: HWND, lpwndpl: *mut WINDOWPLACEMENT) -> BOOL;
    pub(crate) fn SetTimer(
        hWnd: HWND,
        nIDEvent: usize,
        uElapse: UINT,
        lpTimerFunc: *mut std::ffi::c_void,
    ) -> usize;
    pub(crate) fn KillTimer(hWnd: HWND, uIDEvent: usize) -> BOOL;
    pub(crate) fn SendMessageW(hWnd: HWND, Msg: UINT, wParam: WPARAM, lParam: LPARAM) -> LRESULT;
    pub(crate) fn PostMessageW(hWnd: HWND, Msg: UINT, wParam: WPARAM, lParam: LPARAM) -> BOOL;
    pub(crate) fn LoadCursorW(hInstance: HINSTANCE, lpCursorName: *const u16) -> HCURSOR;
    pub(crate) fn LoadImageW(
        hInst: HINSTANCE,
        name: *const u16,
        img_type: UINT,
        cx: i32,
        cy: i32,
        fuLoad: UINT,
    ) -> HANDLE;
    pub(crate) fn DestroyIcon(hIcon: HICON) -> BOOL;
    pub(crate) fn MessageBoxW(
        hWnd: HWND,
        lpText: *const u16,
        lpCaption: *const u16,
        uType: UINT,
    ) -> i32;
    pub(crate) fn GetKeyState(nVirtKey: i32) -> i16;
    pub(crate) fn GetDpiForSystem() -> UINT;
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
    pub(crate) fn FillRect(hDC: HDC, lprc: *const RECT, hbr: HBRUSH) -> i32;
    pub(crate) fn FrameRect(hDC: HDC, lprc: *const RECT, hbr: HANDLE) -> i32;
    pub(crate) fn DrawTextW(
        hdc: HDC,
        lpchText: *const u16,
        cchText: i32,
        lprc: *mut RECT,
        format: UINT,
    ) -> i32;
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
    pub(crate) fn GetNextDlgTabItem(hDlg: HWND, hCtl: HWND, bPrevious: BOOL) -> HWND;
    pub(crate) fn CallWindowProcW(
        lpPrevWndFunc: isize,
        hWnd: HWND,
        Msg: UINT,
        wParam: WPARAM,
        lParam: LPARAM,
    ) -> LRESULT;
    pub(crate) fn MonitorFromWindow(hwnd: HWND, dwFlags: DWORD) -> HANDLE;
    pub(crate) fn MonitorFromRect(lprc: *const RECT, dwFlags: DWORD) -> HANDLE;
    pub(crate) fn GetMonitorInfoW(hMonitor: HANDLE, lpmi: *mut MONITORINFO) -> BOOL;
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
    pub(crate) fn RegGetValueW(
        hkey: isize,
        lpSubKey: *const u16,
        lpValue: *const u16,
        dwFlags: DWORD,
        pdwType: *mut DWORD,
        pvData: *mut std::ffi::c_void,
        pcbData: *mut DWORD,
    ) -> i32;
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
    pub(crate) fn CreatePen(iStyle: i32, cWidth: i32, color: COLORREF) -> HANDLE;
    pub(crate) fn SelectObject(hdc: HDC, h: isize) -> isize;
    pub(crate) fn SetBkMode(hdc: HDC, mode: i32) -> i32;
    pub(crate) fn SetBkColor(hdc: HDC, color: COLORREF) -> COLORREF;
    pub(crate) fn SetTextColor(hdc: HDC, color: COLORREF) -> COLORREF;
    pub(crate) fn Polygon(hdc: HDC, apt: *const POINT, cpt: i32) -> BOOL;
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

#[link(name = "winmm")]
unsafe extern "system" {
    pub(crate) fn PlaySoundW(pszSound: *const u16, hmod: HINSTANCE, fdwSound: DWORD) -> BOOL;
}

#[link(name = "dwmapi")]
unsafe extern "system" {
    pub(crate) fn DwmSetWindowAttribute(
        hwnd: HWND,
        dwAttribute: DWORD,
        pvAttribute: *const std::ffi::c_void,
        cbAttribute: DWORD,
    ) -> i32;
}

#[link(name = "uxtheme")]
unsafe extern "system" {
    pub(crate) fn SetWindowTheme(
        hwnd: HWND,
        pszSubAppName: *const u16,
        pszSubIdList: *const u16,
    ) -> i32;
}
