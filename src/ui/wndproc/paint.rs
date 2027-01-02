use std::cell::Cell;

use super::super::dialogs;
use super::super::ffi::*;
use super::super::helpers::{
    PaneThemeColors, current_pane_theme_colors, get_window_dpi, is_high_contrast,
};
use super::super::pane::PaneSide;
use super::super::state::ui_render_snapshot;

#[derive(Clone, Copy)]
struct CustomDrawPalette {
    is_active: bool,
    colors: PaneThemeColors,
}

thread_local! {
    static CUSTOM_DRAW_PALETTE: Cell<Option<CustomDrawPalette>> = const { Cell::new(None) };
}

pub(super) fn on_ctl_color_edit(hwnd: HWND, msg: UINT, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let hdc = wparam as HDC;
    let h_edit = lparam as HWND;
    if !is_high_contrast() {
        let snap = ui_render_snapshot();
        let colors = current_pane_theme_colors();
        if h_edit == snap.inactive_edit() && snap.hbr_inactive_edit != 0 {
            unsafe {
                SetBkColor(hdc, colors.inactive_bg);
                SetTextColor(hdc, colors.inactive_fg);
            }
            return snap.hbr_inactive_edit as LRESULT;
        }
        if h_edit == snap.active_edit() && snap.hbr_active_edit != 0 {
            unsafe {
                SetBkColor(hdc, colors.active_bg);
                SetTextColor(hdc, colors.active_fg);
            }
            return snap.hbr_active_edit as LRESULT;
        }
    }
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

pub(super) fn on_paint(hwnd: HWND) {
    let mut ps = PAINTSTRUCT::default();
    let hdc = unsafe { BeginPaint(hwnd, &raw mut ps) };
    if hdc == 0 {
        return;
    }

    if !is_high_contrast() {
        let (active_edit, active_list) = ui_render_snapshot().active_handles();
        if active_list != 0 {
            paint_pane_focus_frame(hwnd, hdc, active_edit, active_list);
        }
    }

    unsafe {
        EndPaint(hwnd, &raw const ps);
    }
}

fn window_rect_in_client(hwnd_main: HWND, hwnd_child: HWND) -> Option<RECT> {
    if hwnd_child == 0 {
        return None;
    }
    let mut rc = RECT::default();
    if unsafe { GetWindowRect(hwnd_child, &raw mut rc) } == 0 {
        return None;
    }
    let mut tl = POINT {
        x: rc.left,
        y: rc.top,
    };
    let mut br = POINT {
        x: rc.right,
        y: rc.bottom,
    };
    unsafe {
        ScreenToClient(hwnd_main, &raw mut tl);
        ScreenToClient(hwnd_main, &raw mut br);
    }
    Some(RECT {
        left: tl.x,
        top: tl.y,
        right: br.x,
        bottom: br.y,
    })
}

fn paint_rect_outline(hdc: HDC, rect: &RECT, thickness: i32, h_brush: HANDLE) {
    for i in 1..=thickness {
        let r = RECT {
            left: rect.left - i,
            top: rect.top - i,
            right: rect.right + i,
            bottom: rect.bottom + i,
        };
        unsafe {
            FrameRect(hdc, &raw const r, h_brush);
        }
    }
}

pub(super) fn on_erase_bkgnd(hwnd: HWND, hdc: HDC) -> bool {
    if hdc == 0 || is_high_contrast() {
        return false;
    }
    let hbr = ui_render_snapshot().hbr_window_bg;
    if hbr == 0 {
        return false;
    }
    let mut rc = RECT::default();
    if unsafe { GetClientRect(hwnd, &raw mut rc) } == 0 {
        return false;
    }
    unsafe {
        FillRect(hdc, &raw const rc, hbr);
    }
    true
}

fn paint_pane_focus_frame(hwnd_main: HWND, hdc: HDC, hwnd_edit: HWND, hwnd_list: HWND) {
    let Some(list_rc) = window_rect_in_client(hwnd_main, hwnd_list) else {
        return;
    };
    let h_brush = {
        let custom = ui_render_snapshot().hbr_accent_border;
        if custom != 0 {
            custom
        } else {
            unsafe { GetSysColorBrush(COLOR_HIGHLIGHT) }
        }
    };
    if h_brush == 0 {
        return;
    }

    let dpi = get_window_dpi(hwnd_main);
    let thickness = dialogs::scale_for_dpi(2, dpi).clamp(2, 3);

    if let Some(edit_rc) = window_rect_in_client(hwnd_main, hwnd_edit) {
        let pane_rc = RECT {
            left: edit_rc.left.min(list_rc.left),
            top: edit_rc.top.min(list_rc.top),
            right: edit_rc.right.max(list_rc.right),
            bottom: edit_rc.bottom.max(list_rc.bottom),
        };
        paint_rect_outline(hdc, &pane_rc, thickness, h_brush);
    } else {
        paint_rect_outline(hdc, &list_rc, thickness, h_brush);
    }
}

pub(super) fn handle_custom_draw(side: PaneSide, lparam: LPARAM) -> LRESULT {
    let lvcd = unsafe { &mut *(lparam as *mut NMLVCUSTOMDRAW) };
    match lvcd.nmcd.dwDrawStage {
        CDDS_PREPAINT => {
            // ハイコントラストモード有効時はOSの標準描画へ完全委譲
            if is_high_contrast() {
                CUSTOM_DRAW_PALETTE.with(|c| c.set(None));
                return CDRF_DODEFAULT;
            }
            let is_active = ui_render_snapshot().active_side == side;
            let colors = current_pane_theme_colors();
            CUSTOM_DRAW_PALETTE.with(|c| {
                c.set(Some(CustomDrawPalette { is_active, colors }));
            });
            CDRF_NOTIFYITEMDRAW
        }
        CDDS_ITEMPREPAINT => {
            let Some(pal) = CUSTOM_DRAW_PALETTE.with(Cell::get) else {
                return CDRF_DODEFAULT;
            };
            // ComCtl32 v6 では uItemState の CDIS_SELECTED が全行に立つ場合があるため
            // LVM_GETITEMSTATE で実選択状態を直接取得する
            let item_state = unsafe {
                SendMessageW(
                    lvcd.nmcd.hdr.hwndFrom,
                    LVM_GETITEMSTATE,
                    lvcd.nmcd.dwItemSpec,
                    LVIS_SELECTED as LPARAM,
                ) as UINT
            };
            let is_selected = (item_state & LVIS_SELECTED) != 0;
            let (bg, fg) = match (pal.is_active, is_selected) {
                (true, true) => (pal.colors.active_sel_bg, pal.colors.active_sel_fg),
                (true, false) => (pal.colors.active_bg, pal.colors.active_fg),
                (false, true) => (pal.colors.inactive_sel_bg, pal.colors.inactive_sel_fg),
                (false, false) => (pal.colors.inactive_bg, pal.colors.inactive_fg),
            };
            lvcd.clrTextBk = bg;
            lvcd.clrText = fg;
            CDRF_NEWFONT
        }
        _ => CDRF_DODEFAULT,
    }
}
