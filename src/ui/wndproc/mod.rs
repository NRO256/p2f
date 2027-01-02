mod activate;
mod paint;
mod placement;

use std::cell::RefCell;
use std::panic::catch_unwind;
use std::path::PathBuf;

use super::actions;
use super::controls::*;
use super::ffi::*;
use super::helpers::*;
use super::layout;
use super::menu;
use super::pane::PaneSide;
use super::state::{with_state, with_state_mut};

pub(crate) use activate::{
    handle_item_activated, open_file_with_default_app, safe_shell_execute_dir,
};

thread_local! {
    static PENDING_STARTUP_NETWORK_LOADS: RefCell<Vec<(PaneSide, PathBuf)>> =
        const { RefCell::new(Vec::new()) };
}

fn set_pending_startup_network_loads(loads: Vec<(PaneSide, PathBuf)>) {
    PENDING_STARTUP_NETWORK_LOADS.with(|q| *q.borrow_mut() = loads);
}

fn take_pending_startup_network_loads() -> Vec<(PaneSide, PathBuf)> {
    PENDING_STARTUP_NETWORK_LOADS.with(|q| std::mem::take(&mut *q.borrow_mut()))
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
            paint::on_paint(hwnd);
            0
        }
        WM_ERASEBKGND => {
            if paint::on_erase_bkgnd(hwnd, wparam as HDC) {
                return 1;
            }
            unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
        }
        WM_MOVE => {
            placement::on_move(hwnd);
            0
        }
        WM_SIZE => {
            placement::on_size(hwnd, false);
            0
        }
        WM_GETMINMAXINFO => {
            placement::on_get_min_max_info(hwnd, lparam);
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
        WM_CTLCOLOREDIT => paint::on_ctl_color_edit(hwnd, msg, wparam, lparam),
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
            placement::on_dpi_changed(hwnd, lparam);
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

fn on_theme_change() {
    invalidate_theme_cache();
    with_state_mut(|state| {
        state.refresh_theme_resources();
        state.invalidate_panes();
    });
}

fn on_destroy(hwnd: HWND) {
    with_state_mut(|state| {
        placement::capture_window_placement(hwnd, state);
        state.to_config().save();
        state.resources.release_font_and_icons();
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
        state.resources.hfont = hfont;
        placement::apply_window_icons_for_dpi(hwnd, state);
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
            set_pending_startup_network_loads(deferred_network);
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
    let pending = take_pending_startup_network_loads();
    if pending.is_empty() {
        return;
    }
    let active_side = with_state(|state| state.active_side).unwrap_or(PaneSide::Left);
    for (side, dir) in pending {
        actions::load_startup_network_pane(side, &dir, side == active_side);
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
        NM_CUSTOMDRAW => paint::handle_custom_draw(side, lparam),
        LVN_COLUMNCLICK => {
            let nmlv = unsafe { &*(lparam as *const NMLISTVIEW) };
            actions::action_click_column_sort(side, nmlv.iSubItem);
            0
        }
        NM_DBLCLK => {
            let item = unsafe { &*(lparam as *const NMITEMACTIVATE) };
            if item.iItem >= 0 {
                activate::handle_item_activated(side);
            }
            0
        }
        NM_RETURN => {
            let has_modifier = unsafe {
                GetKeyState(VK_CONTROL) < 0 || GetKeyState(VK_MENU) < 0 || GetKeyState(VK_SHIFT) < 0
            };
            if !has_modifier {
                activate::handle_item_activated(side);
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
            activate::handle_listview_keydown(side, nmlv.wVKey as usize);
            0
        }
        _ => 0,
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

#[cfg(test)]
mod tests {
    use super::super::ffi::{POINT, RECT, SPI_SETHIGHCONTRAST};
    use super::{clamp_point_to_rect, should_handle_setting_change};

    #[test]
    fn test_clamp_point_to_rect() {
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
}
