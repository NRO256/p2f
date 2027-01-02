use super::super::controls::{apply_font_to_controls, create_default_font};
use super::super::dialogs;
use super::super::ffi::*;
use super::super::helpers::get_window_dpi;
use super::super::layout;
use super::super::state::{AppState, with_state_mut};

pub(super) fn apply_window_icons_for_dpi(hwnd: HWND, state: &mut AppState) {
    let hinst = unsafe { GetModuleHandleW(std::ptr::null_mut()) };
    let dpi = get_window_dpi(hwnd);
    let big_px = dialogs::scale_for_dpi(32, dpi);
    let small_px = dialogs::scale_for_dpi(16, dpi);
    let new_big = unsafe {
        LoadImageW(
            hinst,
            IDI_APP_ICON as *const u16,
            IMAGE_ICON,
            big_px,
            big_px,
            LR_DEFAULTCOLOR,
        )
    };
    let new_small = unsafe {
        LoadImageW(
            hinst,
            IDI_APP_ICON as *const u16,
            IMAGE_ICON,
            small_px,
            small_px,
            LR_DEFAULTCOLOR,
        )
    };
    if new_big != 0 {
        unsafe {
            SendMessageW(hwnd, WM_SETICON, ICON_BIG, new_big);
        }
        let old = std::mem::replace(&mut state.resources.hicon_big, new_big);
        if old != 0 {
            unsafe {
                DestroyIcon(old);
            }
        }
    }
    if new_small != 0 {
        unsafe {
            SendMessageW(hwnd, WM_SETICON, ICON_SMALL, new_small);
        }
        let old = std::mem::replace(&mut state.resources.hicon_small, new_small);
        if old != 0 {
            unsafe {
                DestroyIcon(old);
            }
        }
    }
}

fn workspace_rect_to_screen_rect(rc: RECT, rc_monitor: RECT, rc_work: RECT) -> RECT {
    let dx = rc_work.left - rc_monitor.left;
    let dy = rc_work.top - rc_monitor.top;
    RECT {
        left: rc.left.saturating_add(dx),
        top: rc.top.saturating_add(dy),
        right: rc.right.saturating_add(dx),
        bottom: rc.bottom.saturating_add(dy),
    }
}

fn extract_window_rect_dims(rc: RECT) -> (Option<i32>, Option<i32>, Option<i32>, Option<i32>) {
    let x = rc.left;
    let y = rc.top;
    let w = rc.right - rc.left;
    let h = rc.bottom - rc.top;
    let coord_x = (crate::config::MIN_WINDOW_COORD..=crate::config::MAX_WINDOW_COORD)
        .contains(&x)
        .then_some(x);
    let coord_y = (crate::config::MIN_WINDOW_COORD..=crate::config::MAX_WINDOW_COORD)
        .contains(&y)
        .then_some(y);
    let width = (crate::config::MIN_WINDOW_WIDTH..=crate::config::MAX_WINDOW_DIM)
        .contains(&w)
        .then_some(w);
    let height = (crate::config::MIN_WINDOW_HEIGHT..=crate::config::MAX_WINDOW_DIM)
        .contains(&h)
        .then_some(h);
    (coord_x, coord_y, width, height)
}

fn extract_window_placement_dims(
    wp: &WINDOWPLACEMENT,
    screen_rc: RECT,
) -> (bool, Option<i32>, Option<i32>, Option<i32>, Option<i32>) {
    let maximized = wp.showCmd == SW_SHOWMAXIMIZED
        || (wp.showCmd == SW_SHOWMINIMIZED && (wp.flags & WPF_RESTORETOMAXIMIZED) != 0);
    let (coord_x, coord_y, width, height) = extract_window_rect_dims(screen_rc);
    (maximized, coord_x, coord_y, width, height)
}

pub(super) fn capture_window_placement(hwnd: HWND, state: &mut AppState) {
    if hwnd == 0 {
        return;
    }
    let mut wp = WINDOWPLACEMENT::default();
    if unsafe { GetWindowPlacement(hwnd, &raw mut wp) } != 0 {
        let is_normal = wp.showCmd != SW_SHOWMAXIMIZED && wp.showCmd != SW_SHOWMINIMIZED;
        let screen_rc = if is_normal {
            let mut rect = RECT::default();
            if unsafe { GetWindowRect(hwnd, &raw mut rect) } != 0 {
                rect
            } else {
                wp.rcNormalPosition
            }
        } else {
            let hmon = unsafe {
                MonitorFromRect(&raw const wp.rcNormalPosition, MONITOR_DEFAULTTONEAREST)
            };
            let mut mi = MONITORINFO::default();
            if hmon != 0 && unsafe { GetMonitorInfoW(hmon, &raw mut mi) } != 0 {
                workspace_rect_to_screen_rect(wp.rcNormalPosition, mi.rcMonitor, mi.rcWork)
            } else {
                wp.rcNormalPosition
            }
        };
        let (maximized, coord_x, coord_y, width, height) =
            extract_window_placement_dims(&wp, screen_rc);
        state.window.maximized = maximized;
        if let (Some(x), Some(y)) = (coord_x, coord_y) {
            state.window.x = Some(x);
            state.window.y = Some(y);
        }
        if let Some(w) = width {
            state.window.width = w;
        }
        if let Some(h) = height {
            state.window.height = h;
        }
    }
}

fn cap_min_track_size_to_work_area(min_w: i32, min_h: i32, work: RECT) -> (i32, i32) {
    let work_w = (work.right - work.left).max(1);
    let work_h = (work.bottom - work.top).max(1);
    (min_w.min(work_w), min_h.min(work_h))
}

pub(super) fn on_move(hwnd: HWND) {
    with_state_mut(|state| {
        capture_window_placement(hwnd, state);
    });
}

pub(super) fn on_get_min_max_info(hwnd: HWND, lparam: LPARAM) {
    if lparam == 0 {
        return;
    }
    let dpi = get_window_dpi(hwnd);
    let mut min_w = dialogs::scale_for_dpi(crate::config::MIN_WINDOW_WIDTH, dpi);
    let mut min_h = dialogs::scale_for_dpi(crate::config::MIN_WINDOW_HEIGHT, dpi);
    let hmon = unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) };
    let mut mi = MONITORINFO::default();
    if hmon != 0 && unsafe { GetMonitorInfoW(hmon, &raw mut mi) } != 0 {
        let (capped_w, capped_h) = cap_min_track_size_to_work_area(min_w, min_h, mi.rcWork);
        min_w = capped_w;
        min_h = capped_h;
    }
    let mmi = unsafe { &mut *(lparam as *mut MINMAXINFO) };
    mmi.ptMinTrackSize.x = min_w;
    mmi.ptMinTrackSize.y = min_h;
}

pub(super) fn on_size(hwnd: HWND, reset_columns: bool) {
    with_state_mut(|state| {
        capture_window_placement(hwnd, state);
        layout::relayout(
            hwnd,
            state.left_pane.hwnd_edit,
            state.left_pane.hwnd_list,
            state.right_pane.hwnd_edit,
            state.right_pane.hwnd_list,
            state.hwnd_status,
            reset_columns,
        );
    });
    unsafe {
        InvalidateRect(hwnd, std::ptr::null(), 1);
    }
}

pub(super) fn on_dpi_changed(hwnd: HWND, lparam: LPARAM) {
    if lparam == 0 {
        return;
    }
    let rect = unsafe { &*(lparam as *const RECT) };
    let w = rect.right - rect.left;
    let h = rect.bottom - rect.top;
    unsafe {
        MoveWindow(hwnd, rect.left, rect.top, w, h, 1);
    }

    // フォント・アイコン再生成（PerMonitorV2対応: 先に新リソースを適用してから旧リソースを破棄）
    let new_font = create_default_font(hwnd);
    with_state_mut(|state| {
        apply_window_icons_for_dpi(hwnd, state);
        if new_font != 0 {
            apply_font_to_controls(
                &[
                    state.left_pane.hwnd_edit,
                    state.left_pane.hwnd_list,
                    state.right_pane.hwnd_edit,
                    state.right_pane.hwnd_list,
                    state.hwnd_status,
                ],
                new_font,
            );
            let old_font = std::mem::replace(&mut state.resources.hfont, new_font);
            if old_font != 0 {
                unsafe {
                    DeleteObject(old_font);
                }
            }
        }
    });

    on_size(hwnd, true);
}

#[cfg(test)]
mod tests {
    use super::super::super::ffi::{
        RECT, SW_SHOWMAXIMIZED, SW_SHOWMINIMIZED, SW_SHOWNORMAL, WINDOWPLACEMENT,
        WPF_RESTORETOMAXIMIZED,
    };
    use super::{
        cap_min_track_size_to_work_area, extract_window_placement_dims,
        workspace_rect_to_screen_rect,
    };

    #[test]
    fn test_window_placement_dims_and_minimized_maximized_preservation() {
        assert_eq!(std::mem::size_of::<WINDOWPLACEMENT>(), 44);

        let normal = WINDOWPLACEMENT {
            showCmd: SW_SHOWNORMAL as u32,
            rcNormalPosition: RECT {
                left: 100,
                top: 80,
                right: 1200,
                bottom: 800,
            },
            ..Default::default()
        };
        assert_eq!(
            extract_window_placement_dims(&normal, normal.rcNormalPosition),
            (false, Some(100), Some(80), Some(1100), Some(720))
        );

        let maximized = WINDOWPLACEMENT {
            showCmd: SW_SHOWMAXIMIZED,
            rcNormalPosition: RECT {
                left: 50,
                top: 50,
                right: 1050,
                bottom: 700,
            },
            ..Default::default()
        };
        assert_eq!(
            extract_window_placement_dims(&maximized, maximized.rcNormalPosition),
            (true, Some(50), Some(50), Some(1000), Some(650))
        );

        // 最大化状態から最小化した場合も maximized = true と通常サイズを保持する
        let minimized_from_max = WINDOWPLACEMENT {
            showCmd: SW_SHOWMINIMIZED,
            flags: WPF_RESTORETOMAXIMIZED,
            rcNormalPosition: RECT {
                left: 0,
                top: 0,
                right: 1280,
                bottom: 760,
            },
            ..Default::default()
        };
        assert_eq!(
            extract_window_placement_dims(&minimized_from_max, minimized_from_max.rcNormalPosition),
            (true, Some(0), Some(0), Some(1280), Some(760))
        );

        // 通常状態から最小化した場合は maximized = false
        let minimized_from_normal = WINDOWPLACEMENT {
            showCmd: SW_SHOWMINIMIZED,
            flags: 0,
            rcNormalPosition: RECT {
                left: 0,
                top: 0,
                right: 900,
                bottom: 600,
            },
            ..Default::default()
        };
        assert_eq!(
            extract_window_placement_dims(
                &minimized_from_normal,
                minimized_from_normal.rcNormalPosition
            ),
            (false, Some(0), Some(0), Some(900), Some(600))
        );
    }

    #[test]
    fn test_workspace_rect_to_screen_rect_and_min_track_cap() {
        // 上タスクバー (高さ 48px)
        let rc_ws = RECT {
            left: 100,
            top: 20,
            right: 1100,
            bottom: 670,
        };
        let mon_top = RECT {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1080,
        };
        let work_top = RECT {
            left: 0,
            top: 48,
            right: 1920,
            bottom: 1080,
        };
        let scr_top = workspace_rect_to_screen_rect(rc_ws, mon_top, work_top);
        assert_eq!(
            (scr_top.left, scr_top.top, scr_top.right, scr_top.bottom),
            (100, 68, 1100, 718)
        );

        // 左タスクバー (幅 64px)
        let work_left = RECT {
            left: 64,
            top: 0,
            right: 1920,
            bottom: 1080,
        };
        let scr_left = workspace_rect_to_screen_rect(rc_ws, mon_top, work_left);
        assert_eq!(
            (scr_left.left, scr_left.top, scr_left.right, scr_left.bottom),
            (164, 20, 1164, 670)
        );

        // 狭小ワークエリアに対する最小トラックサイズの上限キャップ
        let narrow = RECT {
            left: 0,
            top: 0,
            right: 800,
            bottom: 560,
        };
        assert_eq!(
            cap_min_track_size_to_work_area(960, 630, narrow),
            (800, 560)
        );
        assert_eq!(
            cap_min_track_size_to_work_area(640, 420, narrow),
            (640, 420)
        );
    }
}
