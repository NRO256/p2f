use super::super::ffi::*;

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
    let inactive_fg = blend_colorref(window_fg, inactive_bg, 35);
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

pub(crate) fn current_pane_theme_colors() -> PaneThemeColors {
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
    use super::{blend_colorref, compute_pane_theme_colors};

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
        assert_eq!(pal.active_bg, 0x00FF_FFFF);
        assert_eq!(pal.active_fg, 0x0000_0000);
        assert_ne!(pal.inactive_bg, pal.active_bg);
        assert_ne!(pal.inactive_fg, pal.active_fg);
        assert_ne!(pal.inactive_sel_bg, pal.active_sel_bg);
        // WCAG 2.2 AA (4.5:1) 以上を満たすこと
        assert!(contrast_ratio(pal.inactive_bg, pal.inactive_fg) >= 4.5);
        assert!(contrast_ratio(pal.inactive_sel_bg, pal.inactive_sel_fg) >= 4.5);
    }
}
