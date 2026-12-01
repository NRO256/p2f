use std::panic::catch_unwind;
use std::path::Path;

use super::actions;
use super::controls::*;
use super::ffi::*;
use super::helpers::*;
use super::layout;
use super::menu;
use super::pane::PaneSide;
use super::state::{ui_render_snapshot, with_state, with_state_mut};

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
        WM_SIZE => {
            on_size(hwnd);
            0
        }
        WM_ACTIVATE => {
            if (wparam & 0xFFFF) == WA_INACTIVE {
                let h_focus = unsafe { GetFocus() };
                if h_focus != 0 && unsafe { IsChild(hwnd, h_focus) != 0 } {
                    with_state_mut(|state| {
                        state.last_focus = h_focus;
                    });
                }
            }
            unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
        }
        WM_SETFOCUS => {
            let target = with_state(|state| {
                if state.last_focus != 0
                    && unsafe {
                        IsWindow(state.last_focus) != 0 && IsChild(hwnd, state.last_focus) != 0
                    }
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
            0
        }
        WM_NOTIFY => on_notify(hwnd, lparam),
        WM_COMMAND => {
            if lparam == 0 {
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
        WM_CTLCOLOREDIT => {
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
        WM_SYSCOLORCHANGE | WM_SETTINGCHANGE => {
            with_state_mut(|state| {
                state.refresh_theme_resources();
                state.invalidate_panes();
            });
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
        WM_DESTROY => {
            with_state_mut(|state| {
                capture_window_placement(hwnd, state);
                state.to_config().save();
                if state.hfont != 0 {
                    unsafe {
                        DeleteObject(state.hfont);
                    }
                    state.hfont = 0;
                }
                state.release_theme_brushes();
                state.sync_render_snapshot();
            });
            crate::fs::cleanup_p2f_temp_dirs_in(&std::env::temp_dir(), std::process::id());
            unsafe {
                PostQuitMessage(0);
            }
            0
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    });

    result.unwrap_or_else(|_| unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) })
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
        state.h_drive_menu = h_drive_menu;
        state.h_bookmark_menu = h_bookmark_menu;
        state.left_pane.hwnd_edit = h_left_edit;
        state.left_pane.hwnd_list = h_left_list;
        state.right_pane.hwnd_edit = h_right_edit;
        state.right_pane.hwnd_list = h_right_list;
        state.hwnd_status = h_status;

        // テーマ用ブラシ・ペイン色同期
        state.refresh_theme_resources();

        // 初期フォルダ読み込み
        let left_dir = state.left_pane.current_path.clone();
        let right_dir = state.right_pane.current_path.clone();

        let _ = state.left_pane.load_directory(&left_dir);
        let _ = state.right_pane.load_directory(&right_dir);

        state.update_title_and_status();
    });

    unsafe {
        DragAcceptFiles(hwnd, 1);
    }

    // 初期レイアウト
    layout::relayout(
        hwnd,
        h_left_edit,
        h_left_list,
        h_right_edit,
        h_right_list,
        h_status,
    );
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

fn paint_pane_focus_frame(hwnd_main: HWND, hdc: HDC, hwnd_edit: HWND, hwnd_list: HWND) {
    let Some(list_rc) = window_rect_in_client(hwnd_main, hwnd_list) else {
        return;
    };
    let h_brush = unsafe { GetSysColorBrush(COLOR_HIGHLIGHT) };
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
    }
    paint_rect_outline(hdc, &list_rc, thickness, h_brush);
}

fn capture_window_placement(hwnd: HWND, state: &mut super::state::AppState) {
    if hwnd == 0 {
        return;
    }
    let zoomed = unsafe { IsZoomed(hwnd) != 0 };
    state.window_maximized = zoomed;
    if !zoomed {
        let mut rc = RECT::default();
        if unsafe { GetWindowRect(hwnd, &raw mut rc) } != 0 {
            let w = rc.right - rc.left;
            let h = rc.bottom - rc.top;
            if (crate::config::MIN_WINDOW_WIDTH..=crate::config::MAX_WINDOW_DIM).contains(&w) {
                state.window_width = w;
            }
            if (crate::config::MIN_WINDOW_HEIGHT..=crate::config::MAX_WINDOW_DIM).contains(&h) {
                state.window_height = h;
            }
        }
    }
}

fn on_size(hwnd: HWND) {
    with_state_mut(|state| {
        capture_window_placement(hwnd, state);
        layout::relayout(
            hwnd,
            state.left_pane.hwnd_edit,
            state.left_pane.hwnd_list,
            state.right_pane.hwnd_edit,
            state.right_pane.hwnd_list,
            state.hwnd_status,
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

    // フォント再生成（PerMonitorV2対応: 先に新フォントを適用してから旧フォントを破棄）
    let new_font = create_default_font(hwnd);
    if new_font != 0 {
        with_state_mut(|state| {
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
        });
    }

    on_size(hwnd);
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
            handle_item_activated(side);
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
            // 選択変更（フォーカス移動時はステータスバーのみ更新し、スクリーンリーダーの読み上げ競合を防ぐためタイトルは変更しない）
            let nmlv = unsafe { &*(lparam as *const NMLISTVIEW) };
            if (nmlv.uChanged & LVIF_STATE) != 0
                && (nmlv.uNewState & (LVIS_SELECTED | LVIS_FOCUSED)) != 0
            {
                with_state_mut(|state| {
                    if state.active_side == side {
                        if nmlv.iItem >= 0 {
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
            let is_selected = (lvcd.nmcd.uItemState & CDIS_SELECTED) != 0;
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

pub(crate) fn handle_item_activated(side: PaneSide) {
    enum ActivatedOutcome {
        None,
        OpenFile(std::path::PathBuf),
        OpenArchiveFile(crate::fs::ArchiveLocation, String),
        NavError(String),
    }

    let outcome = with_state_mut(|state| {
        state.set_active_side_without_list_focus(side);
        state.status_notice = None;
        let mut res = ActivatedOutcome::None;

        let target_info = {
            let pane = state.active_pane();
            let in_archive = pane.archive_location();
            pane.get_selected_entry()
                .map(|e| (e.name.clone(), e.path.clone(), e.is_dir, in_archive))
        };

        if let Some((entry_name, entry_path, is_dir, in_archive)) = target_info {
            let pane = state.active_pane_mut();
            if is_dir && entry_name == ".." {
                if let Err(e) = pane.go_parent() {
                    res = ActivatedOutcome::NavError(e);
                }
            } else if let Some(loc) = in_archive {
                if is_dir {
                    if let Err(e) = pane.load_directory(&entry_path) {
                        res = ActivatedOutcome::NavError(e);
                    } else {
                        pane.set_focus();
                    }
                } else {
                    res = ActivatedOutcome::OpenArchiveFile(loc, entry_name);
                }
            } else if let Some(target_dir) = if is_dir
                || (crate::fs::is_archive_file_name(&entry_name) && entry_path.is_file())
            {
                Some(entry_path.clone())
            } else {
                // フォルダや書庫へのショートカット（.lnk）はExplorerではなくP2F内で開く
                resolve_shortcut_target(&entry_path).filter(|p| crate::fs::is_navigable_path(p))
            } {
                if let Err(e) = pane.load_directory(&target_dir) {
                    res = ActivatedOutcome::NavError(e);
                } else {
                    pane.set_focus();
                }
            } else {
                res = ActivatedOutcome::OpenFile(entry_path);
            }
        }
        state.update_title_and_status();
        res
    })
    .unwrap_or(ActivatedOutcome::None);

    match outcome {
        ActivatedOutcome::None => {}
        ActivatedOutcome::OpenFile(path) => open_file_with_default_app(&path),
        ActivatedOutcome::OpenArchiveFile(loc, name) => {
            actions::action_open_archive_file(&loc, &name);
        }
        ActivatedOutcome::NavError(err) => show_error_dialog("フォルダ移動エラー", &err),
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

fn resolve_context_menu_pos(hwnd_list: HWND, sel_idx: i32, lparam: LPARAM) -> (i32, i32) {
    if lparam != -1 {
        // マウス右クリック座標（スクリーン座標、マルチモニタの負座標対応のため i16 キャスト）
        let x = (lparam & 0xFFFF) as i16 as i32;
        let y = ((lparam >> 16) & 0xFFFF) as i16 as i32;
        return (x, y);
    }

    // キーボード操作（Applicationsキー / Shift+F10）
    let mut pt = POINT::default();
    let mut rc = RECT {
        left: LVIR_BOUNDS,
        ..Default::default()
    };
    let got_rect = sel_idx >= 0
        && unsafe {
            SendMessageW(
                hwnd_list,
                LVM_GETITEMRECT,
                sel_idx as WPARAM,
                &raw mut rc as LPARAM,
            ) != 0
        };

    if got_rect {
        pt.x = rc.left + 20;
        pt.y = (rc.top + rc.bottom) / 2;
    } else {
        let mut client_rc = RECT::default();
        unsafe {
            GetClientRect(hwnd_list, &raw mut client_rc);
        }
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

pub(crate) fn open_file_with_default_app(path: &Path) {
    let file_w = to_pcwstr(&path.to_string_lossy());
    let dir_w = path.parent().map(|p| to_pcwstr(&p.to_string_lossy()));
    let dir_ptr = dir_w.as_ref().map_or(std::ptr::null(), |v| v.as_ptr());

    let res = unsafe {
        ShellExecuteW(
            0,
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
