use std::sync::atomic::{AtomicU8, Ordering};

use super::super::ffi::*;
use super::text::to_pcwstr;

// 0 = 未取得, 1 = false, 2 = true
static HIGH_CONTRAST_CACHE: AtomicU8 = AtomicU8::new(0);
static DARK_MODE_CACHE: AtomicU8 = AtomicU8::new(0);

pub(crate) fn invalidate_theme_cache() {
    HIGH_CONTRAST_CACHE.store(0, Ordering::Release);
    DARK_MODE_CACHE.store(0, Ordering::Release);
}

fn query_high_contrast_uncached() -> bool {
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

pub(crate) fn is_high_contrast() -> bool {
    match HIGH_CONTRAST_CACHE.load(Ordering::Acquire) {
        1 => false,
        2 => true,
        _ => {
            let val = query_high_contrast_uncached();
            HIGH_CONTRAST_CACHE.store(if val { 2 } else { 1 }, Ordering::Release);
            val
        }
    }
}

fn query_dark_mode_uncached() -> bool {
    if is_high_contrast() {
        return false;
    }
    let subkey = to_pcwstr(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize");
    let value_name = to_pcwstr("AppsUseLightTheme");
    let mut data: DWORD = 1;
    let mut size: DWORD = std::mem::size_of::<DWORD>() as DWORD;
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            subkey.as_ptr(),
            value_name.as_ptr(),
            RRF_RT_REG_DWORD,
            std::ptr::null_mut(),
            (&raw mut data).cast::<std::ffi::c_void>(),
            &raw mut size,
        )
    };
    status == 0 && data == 0
}

/// Windows 10/11 のアプリ表示モードがダークモードかを返す。
/// ハイコントラストモード有効時は OS 標準描画へ委譲するため常に `false` を返す。
pub(crate) fn is_dark_mode() -> bool {
    match DARK_MODE_CACHE.load(Ordering::Acquire) {
        1 => false,
        2 => true,
        _ => {
            let val = query_dark_mode_uncached();
            DARK_MODE_CACHE.store(if val { 2 } else { 1 }, Ordering::Release);
            val
        }
    }
}

pub(crate) fn apply_window_dark_mode(hwnd: HWND, dark: bool) {
    if hwnd == 0 {
        return;
    }
    let enabled: BOOL = i32::from(dark);
    let hr = unsafe {
        DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            (&raw const enabled).cast::<std::ffi::c_void>(),
            std::mem::size_of::<BOOL>() as DWORD,
        )
    };
    if hr != 0 {
        unsafe {
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_USE_IMMERSIVE_DARK_MODE_OLD,
                (&raw const enabled).cast::<std::ffi::c_void>(),
                std::mem::size_of::<BOOL>() as DWORD,
            );
        }
    }
}

pub(crate) fn apply_control_theme(hwnd: HWND, dark: bool) {
    if hwnd == 0 {
        return;
    }
    if is_high_contrast() {
        unsafe {
            let _ = SetWindowTheme(hwnd, std::ptr::null(), std::ptr::null());
        }
        return;
    }
    let theme_name = to_pcwstr(if dark {
        "DarkMode_Explorer"
    } else {
        "Explorer"
    });
    unsafe {
        let _ = SetWindowTheme(hwnd, theme_name.as_ptr(), std::ptr::null());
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
    pub is_dark: bool,
    pub window_bg: COLORREF,
    pub accent_border: COLORREF,
    pub active_bg: COLORREF,
    pub active_fg: COLORREF,
    pub active_sel_bg: COLORREF,
    pub active_sel_fg: COLORREF,
    pub inactive_bg: COLORREF,
    pub inactive_fg: COLORREF,
    pub inactive_sel_bg: COLORREF,
    pub inactive_sel_fg: COLORREF,
    pub header_bg: COLORREF,
    pub header_fg: COLORREF,
    pub header_border: COLORREF,
    pub status_bg: COLORREF,
    pub status_fg: COLORREF,
    pub status_border: COLORREF,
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
    let inactive_fg = blend_colorref(window_fg, inactive_bg, 35);
    let inactive_sel_bg = blend_colorref(inactive_bg, shadow_3d, 35);
    let inactive_sel_fg = blend_colorref(window_fg, inactive_sel_bg, 35);
    PaneThemeColors {
        is_dark: false,
        window_bg: btn_face,
        accent_border: highlight_bg,
        active_bg: window_bg,
        active_fg: window_fg,
        active_sel_bg: highlight_bg,
        active_sel_fg: highlight_fg,
        inactive_bg,
        inactive_fg,
        inactive_sel_bg,
        inactive_sel_fg,
        header_bg: btn_face,
        header_fg: window_fg,
        header_border: shadow_3d,
        status_bg: btn_face,
        status_fg: window_fg,
        status_border: shadow_3d,
    }
}

pub(crate) fn compute_dark_pane_theme_colors() -> PaneThemeColors {
    // COLORREF は 0x00BBGGRR 順
    PaneThemeColors {
        is_dark: true,
        window_bg: 0x001E_1E1E,       // #1E1E1E
        accent_border: 0x00FF_A84C,   // #4CA8FF
        active_bg: 0x0020_2020,       // #202020
        active_fg: 0x00F0_F0F0,       // #F0F0F0
        active_sel_bg: 0x00A8_5F1A,   // #1A5FA8
        active_sel_fg: 0x00FF_FFFF,   // #FFFFFF
        inactive_bg: 0x0014_1414,     // #141414
        inactive_fg: 0x00B8_B8B8,     // #B8B8B8
        inactive_sel_bg: 0x0042_3832, // #323842
        inactive_sel_fg: 0x00EA_E4E0, // #E0E4EA
        header_bg: 0x0026_2525,       // #252526
        header_fg: 0x00F0_F0F0,       // #F0F0F0
        header_border: 0x0042_3E3E,   // #3E3E42
        status_bg: 0x0026_2525,       // #252526
        status_fg: 0x00F0_F0F0,       // #F0F0F0
        status_border: 0x0042_3E3E,   // #3E3E42
    }
}

pub(crate) fn current_pane_theme_colors() -> PaneThemeColors {
    if is_dark_mode() {
        return compute_dark_pane_theme_colors();
    }
    unsafe {
        compute_pane_theme_colors(
            GetSysColor(COLOR_WINDOW),
            GetSysColor(COLOR_WINDOWTEXT),
            GetSysColor(COLOR_HIGHLIGHT),
            GetSysColor(COLOR_HIGHLIGHTTEXT),
            GetSysColor(COLOR_BTNFACE),
            GetSysColor(COLOR_3DSHADOW),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::{blend_colorref, compute_dark_pane_theme_colors, compute_pane_theme_colors};

    #[test]
    fn test_blend_colorref() {
        assert_eq!(blend_colorref(0x0000_0000, 0x0064_6464, 0), 0x0000_0000);
        assert_eq!(blend_colorref(0x0000_0000, 0x0064_6464, 100), 0x0064_6464);
        assert_eq!(blend_colorref(0x0000_0000, 0x0064_6464, 50), 0x0032_3232);
    }

    fn relative_luminance(c: crate::ui::ffi::COLORREF) -> f64 {
        let chan = |v: u32| {
            let s = (v & 0xFF) as f64 / 255.0;
            if s <= 0.04045 {
                s / 12.92
            } else {
                ((s + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * chan(c) + 0.7152 * chan(c >> 8) + 0.0722 * chan(c >> 16)
    }

    fn contrast_ratio(c1: crate::ui::ffi::COLORREF, c2: crate::ui::ffi::COLORREF) -> f64 {
        let l1 = relative_luminance(c1);
        let l2 = relative_luminance(c2);
        let (hi, lo) = if l1 >= l2 { (l1, l2) } else { (l2, l1) };
        (hi + 0.05) / (lo + 0.05)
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
        assert!(!pal.is_dark);
        assert_eq!(pal.active_bg, 0x00FF_FFFF);
        assert_eq!(pal.active_fg, 0x0000_0000);
        assert_ne!(pal.inactive_bg, pal.active_bg);
        assert_ne!(pal.inactive_fg, pal.active_fg);
        assert_ne!(pal.inactive_sel_bg, pal.active_sel_bg);
        // WCAG 2.2 AA (4.5:1) 以上を満たすこと
        assert!(contrast_ratio(pal.inactive_bg, pal.inactive_fg) >= 4.5);
        assert!(contrast_ratio(pal.inactive_sel_bg, pal.inactive_sel_fg) >= 4.5);
    }

    #[test]
    fn test_compute_dark_pane_theme_colors_wcag_aa() {
        let pal = compute_dark_pane_theme_colors();
        assert!(pal.is_dark);
        assert_ne!(pal.inactive_bg, pal.active_bg);
        assert_ne!(pal.inactive_fg, pal.active_fg);
        assert_ne!(pal.inactive_sel_bg, pal.active_sel_bg);
        assert!(contrast_ratio(pal.active_bg, pal.active_fg) >= 4.5);
        assert!(contrast_ratio(pal.active_sel_bg, pal.active_sel_fg) >= 4.5);
        assert!(contrast_ratio(pal.inactive_bg, pal.inactive_fg) >= 4.5);
        assert!(contrast_ratio(pal.inactive_sel_bg, pal.inactive_sel_fg) >= 4.5);
        assert!(contrast_ratio(pal.window_bg, pal.active_fg) >= 4.5);
        assert!(contrast_ratio(pal.header_bg, pal.header_fg) >= 4.5);
        assert!(contrast_ratio(pal.status_bg, pal.status_fg) >= 4.5);
    }
}
