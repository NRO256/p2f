use std::cell::RefCell;
use std::panic::catch_unwind;
use std::path::{Path, PathBuf};

use super::actions;
use super::controls::*;
use super::ffi::*;
use super::helpers::*;
use super::layout;
use super::menu;
use super::pane::PaneSide;
use super::state::{ui_render_snapshot, with_state, with_state_mut};

thread_local! {
    static PENDING_STARTUP_NETWORK_LOADS: RefCell<Vec<(PaneSide, PathBuf)>> =
        const { RefCell::new(Vec::new()) };
}

pub(crate) unsafe extern "system" fn wnd_proc(
    hwnd: HWND,
    msg: UINT,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let result = catch_unwind(|| match msg {
        WM_CREATE => {
            on_create(hwnd);
            0
        }
        WM_PAINT => {
            on_paint(hwnd);
            0
        }
        WM_ERASEBKGND => {
            if on_erase_bkgnd(hwnd, wparam as HDC) {
                return 1;
            }
            unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
        }
        WM_MOVE => {
            on_move(hwnd);
            0
        }
        WM_SIZE => {
            on_size(hwnd, false);
            0
        }
        WM_GETMINMAXINFO => {
            on_get_min_max_info(hwnd, lparam);
            0
        }
        WM_ACTIVATE => {
            on_activate(hwnd, wparam);
            unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
        }
        WM_SETFOCUS => {
            on_set_focus(hwnd);
            0
        }
        WM_NOTIFY => on_notify(hwnd, lparam),
        WM_COMMAND => on_command(hwnd, msg, wparam, lparam),
        WM_CTLCOLOREDIT => on_ctl_color_edit(hwnd, msg, wparam, lparam),
        WM_SYSCOLORCHANGE => {
            on_theme_change();
            unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
        }
        WM_SETTINGCHANGE => {
            if should_handle_setting_change(wparam, lparam) {
                on_theme_change();
            }
            unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
        }
        WM_DROPFILES => {
            on_drop_files(hwnd, wparam as HANDLE);
            0
        }
        WM_INITMENUPOPUP => {
            menu::update_menu_states(wparam as HMENU);
            0
        }
        WM_CONTEXTMENU => {
            if !on_context_menu(hwnd, wparam as HWND, lparam) {
                return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
            }
            0
        }
        WM_DPICHANGED => {
            on_dpi_changed(hwnd, lparam);
            0
        }
        WM_APP_STARTUP_LOAD => {
            on_startup_network_load();
            0
        }
        WM_CLOSE => {
            if unsafe { IsWindowEnabled(hwnd) == 0 } {
                return 0;
            }
            unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
        }
        WM_DESTROY => {
            on_destroy(hwnd);
            0
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    });

    result.unwrap_or_else(|_| unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) })
}

fn on_activate(hwnd: HWND, wparam: WPARAM) {
    if (wparam & 0xFFFF) == WA_INACTIVE {
        let h_focus = unsafe { GetFocus() };
        if h_focus != 0 && unsafe { IsChild(hwnd, h_focus) != 0 } {
            with_state_mut(|state| {
                state.last_focus = h_focus;
            });
        }
    }
}

fn on_set_focus(hwnd: HWND) {
    let target = with_state(|state| {
        if state.last_focus != 0
            && unsafe { IsWindow(state.last_focus) != 0 && IsChild(hwnd, state.last_focus) != 0 }
        {
            state.last_focus
        } else {
            state.active_pane().hwnd_list
        }
    })
    .unwrap_or(0);
    if target != 0 && unsafe { IsWindow(target) != 0 } {
        unsafe {
            SetFocus(target);
        }
    }
}

fn on_command(hwnd: HWND, msg: UINT, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if lparam == 0 {
        if unsafe { IsWindowEnabled(hwnd) == 0 } {
            return 0;
        }
        let cmd_id = wparam & 0xFFFF;
        menu::handle_menu_command(hwnd, cmd_id);
        return 0;
    }
    let code = (wparam >> 16) & 0xFFFF;
    let ctl_id = wparam & 0xFFFF;
    if code == EN_SETFOCUS {
        let side = if ctl_id == IDC_LEFT_EDIT {
            Some(PaneSide::Left)
        } else if ctl_id == IDC_RIGHT_EDIT {
            Some(PaneSide::Right)
        } else {
            None
        };
        if let Some(s) = side {
            with_state_mut(|state| {
                state.set_active_side_without_list_focus(s);
            });
        }
    }
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

fn on_ctl_color_edit(hwnd: HWND, msg: UINT, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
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

fn on_theme_change() {
    invalidate_theme_cache();
    with_state_mut(|state| {
        state.refresh_theme_resources();
        state.invalidate_panes();
    });
}

fn apply_window_icons_for_dpi(hwnd: HWND, state: &mut super::state::AppState) {
    let hinst = unsafe { GetModuleHandleW(std::ptr::null_mut()) };
    let dpi = get_window_dpi(hwnd);
    let big_px = super::dialogs::scale_for_dpi(32, dpi);
    let small_px = super::dialogs::scale_for_dpi(16, dpi);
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
        let old = std::mem::replace(&mut state.hicon_big, new_big);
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
        let old = std::mem::replace(&mut state.hicon_small, new_small);
        if old != 0 {
            unsafe {
                DestroyIcon(old);
            }
        }
    }
}

fn on_destroy(hwnd: HWND) {
    with_state_mut(|state| {
        capture_window_placement(hwnd, state);
        state.to_config().save();
        if state.hfont != 0 {
            unsafe {
                DeleteObject(state.hfont);
            }
            state.hfont = 0;
        }
        for hicon in [&mut state.hicon_big, &mut state.hicon_small] {
            if *hicon != 0 {
                unsafe {
                    DestroyIcon(*hicon);
                }
                *hicon = 0;
            }
        }
        state.release_theme_brushes();
        state.sync_render_snapshot();
    });
    crate::fs::cleanup_p2f_temp_dirs_in(&std::env::temp_dir(), std::process::id());
    stop_completion_sound();
    unsafe {
        PostQuitMessage(0);
    }
}

fn on_create(hwnd: HWND) {
    let (_h_menubar, h_drive_menu, h_bookmark_menu) = menu::create_main_menu_bar(hwnd);
    let hinst = unsafe { GetModuleHandleW(std::ptr::null_mut()) };

    // コントロール作成
    let h_left_edit = create_edit_control(hwnd, IDC_LEFT_EDIT, hinst);
    let h_left_list = create_listview_control(hwnd, IDC_LEFT_LIST, hinst);
    let h_right_edit = create_edit_control(hwnd, IDC_RIGHT_EDIT, hinst);
    let h_right_list = create_listview_control(hwnd, IDC_RIGHT_LIST, hinst);
    let h_status = create_statusbar_control(hwnd, IDC_STATUSBAR, hinst);

    // フォント設定
    let hfont = create_default_font(hwnd);
    apply_font_to_controls(
        &[
            h_left_edit,
            h_left_list,
            h_right_edit,
            h_right_list,
            h_status,
        ],
        hfont,
    );

    with_state_mut(|state| {
        state.hwnd_main = hwnd;
        state.hfont = hfont;
        apply_window_icons_for_dpi(hwnd, state);
        state.h_drive_menu = h_drive_menu;
        state.h_bookmark_menu = h_bookmark_menu;
        state.left_pane.hwnd_edit = h_left_edit;
        state.left_pane.hwnd_list = h_left_list;
        state.right_pane.hwnd_edit = h_right_edit;
        state.right_pane.hwnd_list = h_right_list;
        state.hwnd_status = h_status;

        // テーマ用ブラシ・ペイン色同期
        state.refresh_theme_resources();

        // 初期フォルダ読み込み（ネットワークパスはウィンドウ表示後に非同期ロードする）
        let left_dir = state.left_pane.current_path.clone();
        let right_dir = state.right_pane.current_path.clone();
        let mut deferred_network: Vec<(PaneSide, PathBuf)> = Vec::new();
        let mut local_err: Option<String> = None;

        for (side, dir) in [(PaneSide::Left, left_dir), (PaneSide::Right, right_dir)] {
            if crate::fs::is_network_path(&dir) {
                set_window_text(state.pane(side).hwnd_edit, &dir.to_string_lossy());
                deferred_network.push((side, dir));
            } else if let Err(e) = state.pane_mut(side).load_directory(&dir) {
                let fallback = crate::config::AppConfig::default().left_path;
                let _ = state.pane_mut(side).load_directory(&fallback);
                if local_err.is_none() {
                    local_err = Some(e);
                }
            }
        }
        if let Some(err) = local_err {
            state.status_notice = Some(format!("初期フォルダ読み込み失敗: {err}"));
        }
        if !deferred_network.is_empty() {
            PENDING_STARTUP_NETWORK_LOADS.with(|q| *q.borrow_mut() = deferred_network);
            unsafe {
                PostMessageW(hwnd, WM_APP_STARTUP_LOAD, 0, 0);
            }
        }
    });

    unsafe {
        DragAcceptFiles(hwnd, 1);
    }

    // 初期レイアウト（SB_SETPARTSを先に設定してからステータスバーへテキストを反映する）
    layout::relayout(
        hwnd,
        h_left_edit,
        h_left_list,
        h_right_edit,
        h_right_list,
        h_status,
        true,
    );

    with_state_mut(|state| {
        state.left_pane.sync_sort_header();
        state.right_pane.sync_sort_header();
        state.update_title_and_status();
    });
}

fn on_startup_network_load() {
    let pending = PENDING_STARTUP_NETWORK_LOADS.with(|q| std::mem::take(&mut *q.borrow_mut()));
    if pending.is_empty() {
        return;
    }
    let active_side = with_state(|state| state.active_side).unwrap_or(PaneSide::Left);
    for (side, dir) in pending {
        actions::load_startup_network_pane(side, &dir, side == active_side);
    }
}

fn on_paint(hwnd: HWND) {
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

fn on_erase_bkgnd(hwnd: HWND, hdc: HDC) -> bool {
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
    let thickness = super::dialogs::scale_for_dpi(2, dpi).clamp(2, 3);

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

fn capture_window_placement(hwnd: HWND, state: &mut super::state::AppState) {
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
        state.window_maximized = maximized;
        if let (Some(x), Some(y)) = (coord_x, coord_y) {
            state.window_x = Some(x);
            state.window_y = Some(y);
        }
        if let Some(w) = width {
            state.window_width = w;
        }
        if let Some(h) = height {
            state.window_height = h;
        }
    }
}

fn cap_min_track_size_to_work_area(min_w: i32, min_h: i32, work: RECT) -> (i32, i32) {
    let work_w = (work.right - work.left).max(1);
    let work_h = (work.bottom - work.top).max(1);
    (min_w.min(work_w), min_h.min(work_h))
}

fn on_move(hwnd: HWND) {
    with_state_mut(|state| {
        capture_window_placement(hwnd, state);
    });
}

fn on_get_min_max_info(hwnd: HWND, lparam: LPARAM) {
    if lparam == 0 {
        return;
    }
    let dpi = get_window_dpi(hwnd);
    let mut min_w = super::dialogs::scale_for_dpi(crate::config::MIN_WINDOW_WIDTH, dpi);
    let mut min_h = super::dialogs::scale_for_dpi(crate::config::MIN_WINDOW_HEIGHT, dpi);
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

fn on_size(hwnd: HWND, reset_columns: bool) {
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

fn on_drop_files(hwnd_main: HWND, h_drop: HANDLE) {
    if h_drop == 0 {
        return;
    }
    if unsafe { IsWindowEnabled(hwnd_main) == 0 } {
        unsafe {
            DragFinish(h_drop);
        }
        return;
    }
    let mut pt = POINT::default();
    let has_pt = unsafe { DragQueryPoint(h_drop, &raw mut pt) != 0 };
    let paths = unsafe { query_hdrop_paths(h_drop) };
    unsafe {
        DragFinish(h_drop);
    }
    if paths.is_empty() {
        return;
    }

    if has_pt {
        let mut client_rc = RECT::default();
        unsafe {
            GetClientRect(hwnd_main, &raw mut client_rc);
        }
        let mid_x = (client_rc.left + client_rc.right) / 2;
        let target_side = if pt.x >= mid_x {
            PaneSide::Right
        } else {
            PaneSide::Left
        };
        with_state_mut(|state| {
            if state.active_side != target_side {
                state.switch_to_side(target_side);
            }
        });
    }

    actions::action_accept_dropped_files(paths);
}

fn on_dpi_changed(hwnd: HWND, lparam: LPARAM) {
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
            let old_font = std::mem::replace(&mut state.hfont, new_font);
            if old_font != 0 {
                unsafe {
                    DeleteObject(old_font);
                }
            }
        }
    });

    on_size(hwnd, true);
}

fn on_notify(_hwnd: HWND, lparam: LPARAM) -> LRESULT {
    if lparam == 0 {
        return 0;
    }
    let nmhdr = unsafe { &*(lparam as *const NMHDR) };

    // 左右ペインどちらからの通知か判定
    let side = if nmhdr.idFrom == IDC_LEFT_LIST {
        PaneSide::Left
    } else if nmhdr.idFrom == IDC_RIGHT_LIST {
        PaneSide::Right
    } else {
        return 0;
    };

    match nmhdr.code {
        NM_SETFOCUS => {
            // ペインがフォーカスを得たとき、アクティブペインを同期
            with_state_mut(|state| {
                state.set_active_side_without_list_focus(side);
            });
            0
        }
        NM_CUSTOMDRAW => handle_custom_draw(side, lparam),
        LVN_COLUMNCLICK => {
            let nmlv = unsafe { &*(lparam as *const NMLISTVIEW) };
            actions::action_click_column_sort(side, nmlv.iSubItem);
            0
        }
        NM_DBLCLK => {
            let item = unsafe { &*(lparam as *const NMITEMACTIVATE) };
            if item.iItem >= 0 {
                handle_item_activated(side);
            }
            0
        }
        NM_RETURN => {
            let has_modifier = unsafe {
                GetKeyState(VK_CONTROL) < 0 || GetKeyState(VK_MENU) < 0 || GetKeyState(VK_SHIFT) < 0
            };
            if !has_modifier {
                handle_item_activated(side);
            }
            0
        }
        LVN_ITEMCHANGED => {
            if super::pane::is_listview_repopulating() {
                return 0;
            }
            // 選択変更・解除（フォーカス移動時はステータスバーのみ更新し、スクリーンリーダーの読み上げ競合を防ぐためタイトルは変更しない）
            let nmlv = unsafe { &*(lparam as *const NMLISTVIEW) };
            if (nmlv.uChanged & LVIF_STATE) != 0
                && ((nmlv.uNewState ^ nmlv.uOldState) & (LVIS_SELECTED | LVIS_FOCUSED)) != 0
            {
                with_state_mut(|state| {
                    if state.active_side == side {
                        if nmlv.iItem >= 0 && (nmlv.uNewState & (LVIS_SELECTED | LVIS_FOCUSED)) != 0
                        {
                            state.active_pane_mut().cursor_idx = nmlv.iItem as usize;
                        }
                        state.status_notice = None;
                        state.update_status();
                    }
                });
            }
            0
        }
        LVN_KEYDOWN => {
            let nmlv = unsafe { &*(lparam as *const NMLVKEYDOWN) };
            handle_listview_keydown(side, nmlv.wVKey as usize);
            0
        }
        _ => 0,
    }
}

#[derive(Clone, Copy)]
struct CustomDrawPalette {
    is_active: bool,
    colors: PaneThemeColors,
}

thread_local! {
    static CUSTOM_DRAW_PALETTE: std::cell::Cell<Option<CustomDrawPalette>> =
        const { std::cell::Cell::new(None) };
}

fn handle_custom_draw(side: PaneSide, lparam: LPARAM) -> LRESULT {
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
            let Some(pal) = CUSTOM_DRAW_PALETTE.with(std::cell::Cell::get) else {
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

pub(crate) fn should_auto_probe_shortcut_target(current_path: &Path, resolved: &Path) -> bool {
    if !crate::fs::is_network_path(resolved) {
        return true;
    }
    if !crate::fs::is_unc_share_path(current_path) {
        return false;
    }
    crate::fs::network_server_name(current_path)
        .zip(crate::fs::network_server_name(resolved))
        .is_some_and(|(cur_srv, dst_srv)| cur_srv.eq_ignore_ascii_case(&dst_srv))
}

pub(crate) fn safe_shell_execute_dir(path: &Path) -> Option<&Path> {
    if crate::fs::is_under_archive_preview_root(path) || crate::fs::is_network_path(path) {
        return None;
    }
    path.parent()
}

pub(crate) fn handle_item_activated(side: PaneSide) {
    enum ActivatedOutcome {
        None,
        GoParent,
        NavigateDir(std::path::PathBuf),
        OpenFile(std::path::PathBuf),
        ConfirmNetworkShortcut {
            hwnd_main: HWND,
            shortcut_path: std::path::PathBuf,
            resolved_target: std::path::PathBuf,
        },
        OpenArchiveFile(crate::fs::ArchiveLocation, String),
    }

    let outcome = with_state_mut(|state| {
        state.set_active_side_without_list_focus(side);
        state.status_notice = None;
        let hwnd_main = state.hwnd_main;

        let target_info = {
            let pane = state.active_pane();
            let in_archive = pane.archive_location();
            let current_path = pane.current_path.clone();
            pane.get_selected_entry().map(|e| {
                (
                    e.name.clone(),
                    e.path.clone(),
                    e.is_dir,
                    in_archive,
                    current_path,
                )
            })
        };

        let Some((entry_name, entry_path, is_dir, in_archive, current_path)) = target_info else {
            return ActivatedOutcome::None;
        };

        if is_dir && entry_name == ".." {
            return ActivatedOutcome::GoParent;
        }
        if let Some(loc) = in_archive {
            return if is_dir {
                ActivatedOutcome::NavigateDir(entry_path)
            } else {
                ActivatedOutcome::OpenArchiveFile(loc, entry_name)
            };
        }
        if is_dir || (crate::fs::is_archive_file_name(&entry_name) && entry_path.is_file()) {
            return ActivatedOutcome::NavigateDir(entry_path);
        }

        // フォルダや書庫へのショートカット（.lnk）はExplorerではなくP2F内で開く
        // ただし、ローカルまたは別ホストからネットワークパス（UNC）を指す .lnk は無確認自動 SMB 接続を防ぐため確認を挟む
        if let Some(resolved) = resolve_shortcut_target(&entry_path) {
            if !should_auto_probe_shortcut_target(&current_path, &resolved) {
                return ActivatedOutcome::ConfirmNetworkShortcut {
                    hwnd_main,
                    shortcut_path: entry_path,
                    resolved_target: resolved,
                };
            }
            if crate::fs::is_navigable_path(&resolved) {
                return ActivatedOutcome::NavigateDir(resolved);
            }
        }

        ActivatedOutcome::OpenFile(entry_path)
    })
    .unwrap_or(ActivatedOutcome::None);

    match outcome {
        ActivatedOutcome::None => {}
        ActivatedOutcome::GoParent => actions::action_go_parent(),
        ActivatedOutcome::NavigateDir(target_dir) => {
            let _ = actions::navigate_pane_to(side, &target_dir, "フォルダ移動エラー", None, true);
        }
        ActivatedOutcome::OpenFile(path) => open_file_with_default_app(&path),
        ActivatedOutcome::ConfirmNetworkShortcut {
            hwnd_main,
            shortcut_path,
            resolved_target,
        } => {
            let msg = format!(
                "ショートカットのリンク先がネットワークパスです。\n\nリンク先: {}\n\nこのネットワーク先へ接続して開きますか？",
                resolved_target.display()
            );
            if !ask_confirm_default_no_dialog(
                hwnd_main,
                "ネットワークショートカットの確認",
                &msg,
                true,
            ) {
                with_state_mut(|state| {
                    state.set_status_notice(
                        "ネットワークショートカットを開く操作をキャンセルしました",
                    );
                });
                return;
            }
            actions::open_approved_network_shortcut_target(
                hwnd_main,
                side,
                &shortcut_path,
                &resolved_target,
            );
        }
        ActivatedOutcome::OpenArchiveFile(loc, name) => {
            actions::action_open_archive_file(&loc, &name);
        }
    }
}

fn handle_listview_keydown(side: PaneSide, vkey: usize) {
    if vkey == VK_BACK {
        // BackSpace: 親フォルダへ戻る
        with_state_mut(|state| {
            state.set_active_side_without_list_focus(side);
        });
        actions::action_go_parent();
    }
}

fn clamp_point_to_rect(pt: POINT, rc: RECT) -> POINT {
    let max_x = (rc.right - 1).max(rc.left);
    let max_y = (rc.bottom - 1).max(rc.top);
    POINT {
        x: pt.x.clamp(rc.left, max_x),
        y: pt.y.clamp(rc.top, max_y),
    }
}

fn resolve_context_menu_pos(hwnd_list: HWND, sel_idx: i32, lparam: LPARAM) -> (i32, i32) {
    if lparam != -1 {
        // マウス右クリック座標（スクリーン座標、マルチモニタの負座標対応のため i16 キャスト）
        let x = (lparam & 0xFFFF) as i16 as i32;
        let y = ((lparam >> 16) & 0xFFFF) as i16 as i32;
        return (x, y);
    }

    // キーボード操作（Applicationsキー / Shift+F10）
    let mut client_rc = RECT::default();
    unsafe {
        GetClientRect(hwnd_list, &raw mut client_rc);
    }
    let mut pt = POINT::default();
    let mut rc = RECT {
        left: LVIR_BOUNDS,
        ..Default::default()
    };
    let got_rect = if sel_idx >= 0 {
        unsafe {
            SendMessageW(hwnd_list, LVM_ENSUREVISIBLE, sel_idx as WPARAM, 0);
            SendMessageW(
                hwnd_list,
                LVM_GETITEMRECT,
                sel_idx as WPARAM,
                &raw mut rc as LPARAM,
            ) != 0
        }
    } else {
        false
    };

    if got_rect {
        pt.x = rc.left + 20;
        pt.y = (rc.top + rc.bottom) / 2;
        pt = clamp_point_to_rect(pt, client_rc);
    } else {
        pt.x = (client_rc.left + client_rc.right) / 2;
        pt.y = (client_rc.top + client_rc.bottom) / 2;
    }
    unsafe {
        ClientToScreen(hwnd_list, &raw mut pt);
    }
    (pt.x, pt.y)
}

fn on_context_menu(hwnd_main: HWND, hwnd_target: HWND, lparam: LPARAM) -> bool {
    let target_info = with_state_mut(|state| {
        let side = if hwnd_target == state.left_pane.hwnd_list {
            Some(PaneSide::Left)
        } else if hwnd_target == state.right_pane.hwnd_list {
            Some(PaneSide::Right)
        } else {
            None
        }?;

        state.set_active_side_without_list_focus(side);
        let pane = state.active_pane();
        let sel_idx = if pane.entries.is_empty() {
            -1
        } else {
            pane.cursor_idx as i32
        };
        Some((side, pane.hwnd_list, sel_idx))
    })
    .flatten();

    let Some((side, hwnd_list, sel_idx)) = target_info else {
        return false;
    };

    let (x, y) = resolve_context_menu_pos(hwnd_list, sel_idx, lparam);
    menu::show_context_menu(hwnd_main, side, x, y);
    true
}

fn should_handle_setting_change(wparam: WPARAM, lparam: LPARAM) -> bool {
    if lparam == 0 || wparam == SPI_SETHIGHCONTRAST {
        return true;
    }
    const TARGET: &[u16] = &[
        b'I' as u16,
        b'm' as u16,
        b'm' as u16,
        b'e' as u16,
        b'r' as u16,
        b's' as u16,
        b'i' as u16,
        b'v' as u16,
        b'e' as u16,
        b'C' as u16,
        b'o' as u16,
        b'l' as u16,
        b'o' as u16,
        b'r' as u16,
        b'S' as u16,
        b'e' as u16,
        b't' as u16,
    ];
    let ptr = lparam as *const u16;
    for (i, &expected) in TARGET.iter().enumerate() {
        let ch = unsafe { *ptr.add(i) };
        if ch != expected {
            return false;
        }
    }
    unsafe { *ptr.add(TARGET.len()) == 0 }
}

pub(crate) fn open_file_with_default_app(path: &Path) {
    let hwnd_main = with_state(|state| state.hwnd_main).unwrap_or(0);
    let file_w = to_pcwstr(&path.to_string_lossy());
    let dir_w = safe_shell_execute_dir(path).map(|p| to_pcwstr(&p.to_string_lossy()));
    let dir_ptr = dir_w.as_ref().map_or(std::ptr::null(), |v| v.as_ptr());

    let res = unsafe {
        ShellExecuteW(
            hwnd_main,
            std::ptr::null(),
            file_w.as_ptr(),
            std::ptr::null(),
            dir_ptr,
            SW_SHOWNORMAL,
        )
    };

    if res <= 32 {
        let detail = match res {
            2 => "指定されたファイルが見つかりません。",
            3 => "指定されたパスが見つかりません。",
            5 => "アクセスが拒否されました。",
            8 => "メモリが不足しています。",
            26 => "共有違反が発生しました。",
            27 | 31 => "このファイルの種類に関連付けられたアプリケーションがありません。",
            _ => "Windowsの既定の方法でファイルを開けませんでした。",
        };
        show_error_dialog(
            "ファイルの実行エラー",
            &format!("{detail}\n(コード: {res})"),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::super::ffi::{
        RECT, SW_SHOWMAXIMIZED, SW_SHOWMINIMIZED, SW_SHOWNORMAL, WINDOWPLACEMENT,
        WPF_RESTORETOMAXIMIZED,
    };
    use super::{
        extract_window_placement_dims, safe_shell_execute_dir, should_auto_probe_shortcut_target,
    };
    use crate::fs::archive_preview_root;
    use std::path::Path;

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
    fn test_shortcut_network_auto_probe_and_safe_shell_dir() {
        // ローカル→ローカルは自動探索可
        assert!(should_auto_probe_shortcut_target(
            Path::new(r"C:\Users\demo\Downloads"),
            Path::new(r"C:\Work\Docs")
        ));
        // ローカル→UNC は無確認自動接続を禁止
        assert!(!should_auto_probe_shortcut_target(
            Path::new(r"C:\Users\demo\Downloads"),
            Path::new(r"\\evil.example\share\dir")
        ));
        assert!(!should_auto_probe_shortcut_target(
            Path::new(r"C:\Users\demo\Downloads"),
            Path::new(r"\\SERVER01")
        ));
        // UNC→別ホスト UNC は禁止
        assert!(!should_auto_probe_shortcut_target(
            Path::new(r"\\NAS01\Share"),
            Path::new(r"\\NAS02\Share\Sub")
        ));
        // 同一ホスト UNC→同一ホスト UNC は許可
        assert!(should_auto_probe_shortcut_target(
            Path::new(r"\\NAS01\Share"),
            Path::new(r"\\nas01\Share\Sub")
        ));

        // ShellExecuteW の lpDirectory 安全化: 通常ローカルは親ディレクトリ、書庫一時展開と UNC は None
        assert_eq!(
            safe_shell_execute_dir(Path::new(r"C:\Work\doc.txt")),
            Some(Path::new(r"C:\Work"))
        );
        assert_eq!(
            safe_shell_execute_dir(Path::new(r"\\NAS01\Share\doc.txt")),
            None
        );
        assert_eq!(
            safe_shell_execute_dir(&archive_preview_root().join("abc").join("doc.txt")),
            None
        );
    }

    #[test]
    fn test_clamp_point_to_rect() {
        use super::super::ffi::POINT;
        use super::clamp_point_to_rect;

        let rc = RECT {
            left: 0,
            top: 0,
            right: 400,
            bottom: 300,
        };
        let clamped_neg = clamp_point_to_rect(POINT { x: -50, y: -20 }, rc);
        assert_eq!((clamped_neg.x, clamped_neg.y), (0, 0));
        let clamped_over = clamp_point_to_rect(POINT { x: 600, y: 500 }, rc);
        assert_eq!((clamped_over.x, clamped_over.y), (399, 299));
        let inside = clamp_point_to_rect(POINT { x: 120, y: 80 }, rc);
        assert_eq!((inside.x, inside.y), (120, 80));
    }

    #[test]
    fn test_should_handle_setting_change_filtering() {
        use super::super::ffi::SPI_SETHIGHCONTRAST;
        use super::should_handle_setting_change;

        assert!(should_handle_setting_change(0, 0));
        assert!(should_handle_setting_change(SPI_SETHIGHCONTRAST, 0));

        let immersive: Vec<u16> = "ImmersiveColorSet\0".encode_utf16().collect();
        assert!(should_handle_setting_change(0, immersive.as_ptr() as isize));

        let env_change: Vec<u16> = "Environment\0".encode_utf16().collect();
        assert!(!should_handle_setting_change(
            0,
            env_change.as_ptr() as isize
        ));

        let prefix_only: Vec<u16> = "ImmersiveColorSetExtra\0".encode_utf16().collect();
        assert!(!should_handle_setting_change(
            0,
            prefix_only.as_ptr() as isize
        ));
    }

    #[test]
    fn test_workspace_rect_to_screen_rect_and_min_track_cap() {
        use super::{cap_min_track_size_to_work_area, workspace_rect_to_screen_rect};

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
