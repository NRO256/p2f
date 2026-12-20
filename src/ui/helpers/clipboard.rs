use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use super::super::ffi::*;
use super::text::to_pcwstr;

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

fn retry_open_clipboard_with<F>(mut open_fn: F) -> bool
where
    F: FnMut() -> bool,
{
    const MAX_ATTEMPTS: usize = 3;
    const RETRY_DELAY: std::time::Duration = std::time::Duration::from_millis(15);

    for attempt in 0..MAX_ATTEMPTS {
        if open_fn() {
            return true;
        }
        if attempt + 1 < MAX_ATTEMPTS {
            std::thread::sleep(RETRY_DELAY);
        }
    }
    false
}

fn open_clipboard_with_retry(hwnd: HWND) -> bool {
    retry_open_clipboard_with(|| unsafe { OpenClipboard(hwnd) != 0 })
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

    if !open_clipboard_with_retry(hwnd) {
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

    if !open_clipboard_with_retry(hwnd) {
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
    if !open_clipboard_with_retry(hwnd) {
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
    if open_clipboard_with_retry(hwnd) {
        let _clip_guard = ClipboardGuard;
        unsafe {
            EmptyClipboard();
        }
    }
}

pub(crate) fn format_paths_for_clipboard(
    selected_paths: &[&Path],
    fallback_dir: &Path,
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

#[cfg(test)]
mod tests {
    use super::{build_dropfiles_payload, format_paths_for_clipboard, retry_open_clipboard_with};
    use std::path::{Path, PathBuf};

    #[test]
    fn test_retry_open_clipboard_with() {
        let mut attempts = 0usize;
        assert!(retry_open_clipboard_with(|| {
            attempts += 1;
            attempts == 3
        }));
        assert_eq!(attempts, 3);

        let mut fail_attempts = 0usize;
        assert!(!retry_open_clipboard_with(|| {
            fail_attempts += 1;
            false
        }));
        assert_eq!(fail_attempts, 3);
    }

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
}
