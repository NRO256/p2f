use std::path::PathBuf;
use std::sync::OnceLock;

use super::ffi::*;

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
    super::state::APP_STATE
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

struct GlobalMemGuard(HANDLE);

impl GlobalMemGuard {
    fn disarm(mut self) {
        self.0 = 0;
    }
}

impl Drop for GlobalMemGuard {
    fn drop(&mut self) {
        if self.0 != 0 {
            unsafe {
                GlobalFree(self.0);
            }
        }
    }
}

struct ClipboardGuard;

impl Drop for ClipboardGuard {
    fn drop(&mut self) {
        unsafe {
            CloseClipboard();
        }
    }
}

unsafe fn alloc_global_from_slice<T: Copy>(
    slice: &[T],
    flags: UINT,
) -> Result<GlobalMemGuard, String> {
    let byte_len = slice
        .len()
        .checked_mul(std::mem::size_of::<T>())
        .ok_or_else(|| "クリップボード用のデータが大きすぎます。".to_string())?;

    let hmem = unsafe { GlobalAlloc(flags, byte_len) };
    if hmem == 0 {
        return Err("クリップボード用のメモリ確保に失敗しました。".to_string());
    }
    let mem_guard = GlobalMemGuard(hmem);

    let locked = unsafe { GlobalLock(hmem) };
    if locked.is_null() {
        return Err("クリップボード用メモリのロックに失敗しました。".to_string());
    }
    unsafe {
        std::ptr::copy_nonoverlapping(slice.as_ptr(), locked.cast::<T>(), slice.len());
        GlobalUnlock(hmem);
    }
    Ok(mem_guard)
}

pub(crate) fn copy_text_to_clipboard(hwnd: HWND, text: &str) -> Result<(), String> {
    let wide = to_pcwstr(text);
    let mem_guard = unsafe { alloc_global_from_slice(&wide, GMEM_MOVEABLE)? };

    if unsafe { OpenClipboard(hwnd) } == 0 {
        return Err("クリップボードを開けませんでした。".to_string());
    }
    let _clip_guard = ClipboardGuard;

    if unsafe { EmptyClipboard() } == 0 {
        return Err("クリップボードの初期化に失敗しました。".to_string());
    }
    if unsafe { SetClipboardData(CF_UNICODETEXT, mem_guard.0) } == 0 {
        return Err("クリップボードへの書き込みに失敗しました。".to_string());
    }

    // SetClipboardData 成功後は OS がメモリを管理するため解放しない
    mem_guard.disarm();
    Ok(())
}

pub(crate) fn build_dropfiles_payload(paths: &[PathBuf]) -> Result<Vec<u8>, String> {
    if paths.is_empty() {
        return Err("クリップボードへコピーする対象がありません。".to_string());
    }

    let header = DROPFILES {
        pFiles: std::mem::size_of::<DROPFILES>() as DWORD,
        pt: POINT::default(),
        fNC: 0,
        fWide: 1,
    };

    let header_bytes = unsafe {
        std::slice::from_raw_parts(
            (&raw const header).cast::<u8>(),
            std::mem::size_of::<DROPFILES>(),
        )
    };

    let mut payload = Vec::with_capacity(header_bytes.len() + paths.len() * 64 + 2);
    payload.extend_from_slice(header_bytes);

    for path in paths {
        let wide_str = path.to_string_lossy();
        for unit in wide_str.encode_utf16() {
            payload.extend_from_slice(&unit.to_le_bytes());
        }
        payload.extend_from_slice(&0u16.to_le_bytes());
    }
    payload.extend_from_slice(&0u16.to_le_bytes());

    Ok(payload)
}

fn preferred_drop_effect_format() -> UINT {
    static FMT: OnceLock<UINT> = OnceLock::new();
    *FMT.get_or_init(|| {
        let name_w = to_pcwstr("Preferred DropEffect");
        unsafe { RegisterClipboardFormatW(name_w.as_ptr()) }
    })
}

pub(crate) fn copy_files_to_clipboard(
    hwnd: HWND,
    paths: &[PathBuf],
    is_cut: bool,
) -> Result<(), String> {
    let payload = build_dropfiles_payload(paths)?;
    let drop_guard = unsafe { alloc_global_from_slice(&payload, GMEM_MOVEABLE | GMEM_ZEROINIT)? };

    let effect: DWORD = if is_cut {
        DROPEFFECT_MOVE
    } else {
        DROPEFFECT_COPY
    };
    let eff_guard = unsafe {
        alloc_global_from_slice(&effect.to_le_bytes(), GMEM_MOVEABLE | GMEM_ZEROINIT).ok()
    };

    if unsafe { OpenClipboard(hwnd) } == 0 {
        return Err("クリップボードを開けませんでした。".to_string());
    }
    let _clip_guard = ClipboardGuard;

    if unsafe { EmptyClipboard() } == 0 {
        return Err("クリップボードの初期化に失敗しました。".to_string());
    }
    if unsafe { SetClipboardData(CF_HDROP, drop_guard.0) } == 0 {
        return Err("クリップボードへの書き込みに失敗しました。".to_string());
    }
    drop_guard.disarm();

    if let Some(guard) = eff_guard {
        let fmt = preferred_drop_effect_format();
        if fmt != 0 && unsafe { SetClipboardData(fmt, guard.0) } != 0 {
            guard.disarm();
        }
    }

    Ok(())
}

pub(crate) fn has_clipboard_files() -> bool {
    unsafe { IsClipboardFormatAvailable(CF_HDROP) != 0 }
}

/// # Safety
/// `h_drop` must be a valid `HDROP` handle from clipboard or `WM_DROPFILES`.
pub(crate) unsafe fn query_hdrop_paths(h_drop: HANDLE) -> Vec<PathBuf> {
    let count = unsafe { DragQueryFileW(h_drop, 0xFFFF_FFFF, std::ptr::null_mut(), 0) };
    if count == 0 {
        return Vec::new();
    }

    let mut paths = Vec::with_capacity(count as usize);
    let mut buf: Vec<u16> = Vec::new();
    for idx in 0..count {
        let len = unsafe { DragQueryFileW(h_drop, idx, std::ptr::null_mut(), 0) };
        if len == 0 {
            continue;
        }
        buf.resize(len as usize + 1, 0);
        let copied = unsafe { DragQueryFileW(h_drop, idx, buf.as_mut_ptr(), len + 1) };
        if copied > 0 {
            let s = String::from_utf16_lossy(&buf[..copied as usize]);
            if !s.is_empty() {
                paths.push(PathBuf::from(s));
            }
        }
    }
    paths
}

pub(crate) fn read_files_from_clipboard(hwnd: HWND) -> Option<(Vec<PathBuf>, bool)> {
    if !has_clipboard_files() {
        return None;
    }
    if unsafe { OpenClipboard(hwnd) } == 0 {
        return None;
    }
    let _clip_guard = ClipboardGuard;

    let h_drop = unsafe { GetClipboardData(CF_HDROP) };
    if h_drop == 0 {
        return None;
    }

    let paths = unsafe { query_hdrop_paths(h_drop) };
    if paths.is_empty() {
        return None;
    }

    let mut is_cut = false;
    let fmt = preferred_drop_effect_format();
    if fmt != 0 {
        let h_eff = unsafe { GetClipboardData(fmt) };
        if h_eff != 0 && unsafe { GlobalSize(h_eff) } >= std::mem::size_of::<DWORD>() {
            let locked = unsafe { GlobalLock(h_eff) };
            if !locked.is_null() {
                let effect = unsafe { std::ptr::read_unaligned(locked.cast::<DWORD>()) };
                unsafe {
                    GlobalUnlock(h_eff);
                }
                is_cut = (effect & DROPEFFECT_MOVE) != 0 && (effect & DROPEFFECT_COPY) == 0;
            }
        }
    }

    Some((paths, is_cut))
}

pub(crate) fn clear_clipboard(hwnd: HWND) {
    if unsafe { OpenClipboard(hwnd) } != 0 {
        let _clip_guard = ClipboardGuard;
        unsafe {
            EmptyClipboard();
        }
    }
}

pub(crate) fn is_high_contrast() -> bool {
    let mut hc = HIGHCONTRASTW::default();
    unsafe {
        SystemParametersInfoW(
            SPI_GETHIGHCONTRAST,
            hc.cbSize,
            (&raw mut hc).cast::<std::ffi::c_void>(),
            0,
        ) != 0
            && (hc.dwFlags & HCF_HIGHCONTRASTON) != 0
    }
}

pub(crate) fn blend_colorref(c1: COLORREF, c2: COLORREF, ratio_c2_percent: u32) -> COLORREF {
    let p2 = ratio_c2_percent.min(100);
    let p1 = 100 - p2;
    let r1 = c1 & 0xFF;
    let g1 = (c1 >> 8) & 0xFF;
    let b1 = (c1 >> 16) & 0xFF;
    let r2 = c2 & 0xFF;
    let g2 = (c2 >> 8) & 0xFF;
    let b2 = (c2 >> 16) & 0xFF;
    let r = (r1 * p1 + r2 * p2) / 100;
    let g = (g1 * p1 + g2 * p2) / 100;
    let b = (b1 * p1 + b2 * p2) / 100;
    r | (g << 8) | (b << 16)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct PaneThemeColors {
    pub active_bg: COLORREF,
    pub active_fg: COLORREF,
    pub active_sel_bg: COLORREF,
    pub active_sel_fg: COLORREF,
    pub inactive_bg: COLORREF,
    pub inactive_fg: COLORREF,
    pub inactive_sel_bg: COLORREF,
    pub inactive_sel_fg: COLORREF,
}

pub(crate) fn compute_pane_theme_colors(
    window_bg: COLORREF,
    window_fg: COLORREF,
    highlight_bg: COLORREF,
    highlight_fg: COLORREF,
    btn_face: COLORREF,
    shadow_3d: COLORREF,
) -> PaneThemeColors {
    let base_gray = blend_colorref(btn_face, shadow_3d, 35);
    let inactive_bg = blend_colorref(window_bg, base_gray, 85);
    let inactive_fg = blend_colorref(window_fg, inactive_bg, 50);
    let inactive_sel_bg = blend_colorref(inactive_bg, shadow_3d, 35);
    let inactive_sel_fg = blend_colorref(window_fg, inactive_sel_bg, 35);
    PaneThemeColors {
        active_bg: window_bg,
        active_fg: window_fg,
        active_sel_bg: highlight_bg,
        active_sel_fg: highlight_fg,
        inactive_bg,
        inactive_fg,
        inactive_sel_bg,
        inactive_sel_fg,
    }
}

pub(crate) const RGB_WHITE: COLORREF = 0x00FF_FFFF;

pub(crate) fn current_pane_theme_colors() -> PaneThemeColors {
    unsafe {
        let mut colors = compute_pane_theme_colors(
            GetSysColor(COLOR_WINDOW),
            GetSysColor(COLOR_WINDOWTEXT),
            GetSysColor(COLOR_HIGHLIGHT),
            GetSysColor(COLOR_HIGHLIGHTTEXT),
            GetSysColor(COLOR_BTNFACE),
            GetSysColor(COLOR_3DSHADOW),
        );
        colors.active_bg = RGB_WHITE;
        colors
    }
}

pub(crate) fn format_paths_for_clipboard(
    selected_paths: &[&std::path::Path],
    fallback_dir: &std::path::Path,
) -> (String, usize) {
    if selected_paths.is_empty() {
        return (fallback_dir.to_string_lossy().into_owned(), 1);
    }
    let mut text = String::with_capacity(selected_paths.len() * 64);
    for (idx, path) in selected_paths.iter().enumerate() {
        if idx > 0 {
            text.push_str("\r\n");
        }
        text.push_str(&path.to_string_lossy());
    }
    (text, selected_paths.len())
}

struct ComInitGuard {
    should_uninit: bool,
}

impl ComInitGuard {
    fn new() -> Option<Self> {
        let hr = unsafe { CoInitializeEx(std::ptr::null_mut(), COINIT_APARTMENTTHREADED) };
        if hr >= 0 {
            Some(Self {
                should_uninit: true,
            })
        } else if hr == RPC_E_CHANGED_MODE {
            Some(Self {
                should_uninit: false,
            })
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
        (shell_vtbl.QueryInterface)(shell_link_raw, &IID_IPERSIST_FILE, &raw mut persist_raw)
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

    let mut buf = [0u16; 1024];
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

#[cfg(test)]
mod tests {
    use super::{
        blend_colorref, build_dropfiles_payload, compute_pane_theme_colors,
        format_paths_for_clipboard,
    };
    use std::path::{Path, PathBuf};

    #[test]
    fn test_format_paths_for_clipboard() {
        let fallback = Path::new("C:\\Work");
        assert_eq!(
            format_paths_for_clipboard(&[], fallback),
            ("C:\\Work".to_string(), 1)
        );

        let p1 = Path::new("C:\\Work\\a.txt");
        let p2 = Path::new("C:\\Work\\b.txt");
        assert_eq!(
            format_paths_for_clipboard(&[p1], fallback),
            ("C:\\Work\\a.txt".to_string(), 1)
        );
        assert_eq!(
            format_paths_for_clipboard(&[p1, p2], fallback),
            ("C:\\Work\\a.txt\r\nC:\\Work\\b.txt".to_string(), 2)
        );
    }

    #[test]
    fn test_build_dropfiles_payload() {
        assert!(build_dropfiles_payload(&[]).is_err());

        let paths = vec![PathBuf::from("C:\\a.txt"), PathBuf::from("D:\\b")];
        let bytes = build_dropfiles_payload(&paths).expect("payload build");
        // DROPFILES ヘッダ(20バイト): pFiles=20, fWide=1
        assert_eq!(u32::from_le_bytes(bytes[0..4].try_into().unwrap()), 20);
        assert_eq!(u32::from_le_bytes(bytes[16..20].try_into().unwrap()), 1);

        let wide_units: Vec<u16> = bytes[20..]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|&c| u16::from_le_bytes(c))
            .collect();
        let expected: Vec<u16> = "C:\\a.txt\0D:\\b\0\0".encode_utf16().collect();
        assert_eq!(wide_units, expected);
    }

    #[test]
    fn test_blend_colorref() {
        assert_eq!(blend_colorref(0x0000_0000, 0x0064_6464, 0), 0x0000_0000);
        assert_eq!(blend_colorref(0x0000_0000, 0x0064_6464, 100), 0x0064_6464);
        assert_eq!(blend_colorref(0x0000_0000, 0x0064_6464, 50), 0x0032_3232);
    }

    #[test]
    fn test_compute_pane_theme_colors() {
        // 標準ライトテーマ相当 (白背景, 黒文字, 青ハイライト, 灰色BtnFace/3DShadow)
        let pal = compute_pane_theme_colors(
            0x00FF_FFFF,
            0x0000_0000,
            0x00D7_7800,
            0x00FF_FFFF,
            0x00F0_F0F0,
            0x00A0_A0A0,
        );
        assert_eq!(pal.active_bg, 0x00FF_FFFF);
        assert_eq!(pal.active_fg, 0x0000_0000);
        assert_ne!(pal.inactive_bg, pal.active_bg);
        assert_ne!(pal.inactive_fg, pal.active_fg);
        assert_ne!(pal.inactive_sel_bg, pal.active_sel_bg);
    }
}
