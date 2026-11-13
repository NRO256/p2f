use std::panic::catch_unwind;
use std::path::Path;

use super::actions;
use super::controls::*;
use super::ffi::*;
use super::helpers::*;
use super::layout;
use super::menu;
use super::pane::PaneSide;
use super::state::{with_state, with_state_mut};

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
            let mut target = 0;
            with_state(|state| {
                if state.last_focus != 0
                    && unsafe { IsWindow(state.last_focus) != 0 && IsChild(hwnd, state.last_focus) != 0 }
                {
                    target = state.last_focus;
                } else {
                    target = state.active_pane().hwnd_list;
                }
            });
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
            unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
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
            with_state(|state| {
                let config = crate::config::AppConfig {
                    left_path: state.left_pane.current_path.clone(),
                    right_path: state.right_pane.current_path.clone(),
                };
                config.save();
            });
            unsafe { PostQuitMessage(0); }
            0
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    });

    result.unwrap_or_else(|_| unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) })
}

fn on_create(hwnd: HWND) {
    let (_h_menubar, h_drive_menu) = menu::create_main_menu_bar(hwnd);
    let hinst = unsafe { GetModuleHandleW(std::ptr::null_mut()) };

    // コントロール作成
    let h_left_edit = create_edit_control(hwnd, IDC_LEFT_EDIT, hinst);
    let h_left_list = create_listview_control(hwnd, IDC_LEFT_LIST, hinst);
    let h_right_edit = create_edit_control(hwnd, IDC_RIGHT_EDIT, hinst);
    let h_right_list = create_listview_control(hwnd, IDC_RIGHT_LIST, hinst);
    let h_status = create_statusbar_control(hwnd, IDC_STATUSBAR, hinst);

    // フォント設定
    let hfont = create_default_font(hwnd);
    let controls = [
        h_left_edit,
        h_left_list,
        h_right_edit,
        h_right_list,
        h_status,
    ];
    for &ctl in &controls {
        if ctl != 0 {
            unsafe {
                SendMessageW(ctl, WM_SETFONT, hfont as WPARAM, 1);
            }
        }
    }

    with_state_mut(|state| {
        state.hwnd_main = hwnd;
        state.hfont = hfont;
        state.h_drive_menu = h_drive_menu;
        state.left_pane.hwnd_edit = h_left_edit;
        state.left_pane.hwnd_list = h_left_list;
        state.right_pane.hwnd_edit = h_right_edit;
        state.right_pane.hwnd_list = h_right_list;
        state.hwnd_status = h_status;

        // 初期フォルダ読み込み
        let left_dir = state.left_pane.current_path.clone();
        let right_dir = state.right_pane.current_path.clone();

        let _ = state.left_pane.load_directory(&left_dir);
        let _ = state.right_pane.load_directory(&right_dir);

        state.update_title_and_status();
    });

    // 初期レイアウト
    layout::relayout(
        hwnd,
        h_left_edit,
        h_left_list,
        h_right_edit,
        h_right_list,
        h_status,
    );

    // 初期フォーカス（左ペインListView）
    with_state(|state| {
        state.left_pane.set_focus();
    });
}

fn on_size(hwnd: HWND) {
    with_state(|state| {
        layout::relayout(
            hwnd,
            state.left_pane.hwnd_edit,
            state.left_pane.hwnd_list,
            state.right_pane.hwnd_edit,
            state.right_pane.hwnd_list,
            state.hwnd_status,
        );
    });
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

    // フォント再生成
    let new_font = create_default_font(hwnd);
    with_state_mut(|state| {
        if state.hfont != 0 {
            unsafe {
                DeleteObject(state.hfont);
            }
        }
        state.hfont = new_font;

        let controls = [
            state.left_pane.hwnd_edit,
            state.left_pane.hwnd_list,
            state.right_pane.hwnd_edit,
            state.right_pane.hwnd_list,
            state.hwnd_status,
        ];
        for &ctl in &controls {
            if ctl != 0 {
                unsafe {
                    SendMessageW(ctl, WM_SETFONT, new_font as WPARAM, 1);
                }
            }
        }
    });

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
                if state.active_side != side {
                    state.active_side = side;
                    state.update_title_and_status();
                }
            });
            0
        }
        NM_DBLCLK | NM_RETURN => {
            // ダブルクリックまたはEnterキー
            handle_item_activated(side);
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

pub fn handle_item_activated(side: PaneSide) {
    let mut file_to_open: Option<std::path::PathBuf> = None;

    with_state_mut(|state| {
        state.active_side = side;
        let pane = state.active_pane_mut();
        if let Some(entry) = pane.get_selected_entry() {
            let entry_name = entry.name.clone();
            let entry_path = entry.path.clone();
            let is_dir = entry.is_dir;

            if is_dir && entry_name == ".." {
                pane.go_parent();
            } else if let Some(target_dir) = if is_dir {
                Some(entry_path.clone())
            } else {
                // フォルダへのショートカット（.lnk）はExplorerではなくP2F内で開く
                resolve_shortcut_target(&entry_path).filter(|p| p.is_dir())
            } {
                if let Err(e) = pane.load_directory(&target_dir) {
                    show_error_dialog("フォルダ移動エラー", &e);
                } else {
                    pane.set_focus();
                }
            } else {
                file_to_open = Some(entry_path);
            }
        }
        state.update_title_and_status();
    });

    if let Some(path) = file_to_open {
        open_file_with_default_app(&path);
    }
}

pub fn handle_listview_keydown(side: PaneSide, vkey: usize) {
    if vkey == VK_BACK {
        // BackSpace: 親フォルダへ戻る
        with_state_mut(|state| {
            state.active_side = side;
        });
        actions::action_go_parent();
    }
}

fn on_context_menu(hwnd_main: HWND, hwnd_target: HWND, lparam: LPARAM) -> bool {
    let mut target_info: Option<(PaneSide, HWND, i32)> = None;

    with_state_mut(|state| {
        let side = if hwnd_target == state.left_pane.hwnd_list {
            Some(PaneSide::Left)
        } else if hwnd_target == state.right_pane.hwnd_list {
            Some(PaneSide::Right)
        } else {
            None
        };

        if let Some(s) = side {
            if state.active_side != s {
                state.active_side = s;
                state.update_title_and_status();
            }
            let pane = state.active_pane();
            let sel_idx = if pane.entries.is_empty() {
                -1
            } else {
                pane.cursor_idx as i32
            };
            target_info = Some((s, pane.hwnd_list, sel_idx));
        }
    });

    let (side, hwnd_list, sel_idx) = match target_info {
        Some(info) => info,
        None => return false,
    };

    let (x, y) = if lparam == -1 {
        // キーボード操作（Applicationsキー / Shift+F10）
        let mut pt = POINT::default();
        let mut rc = RECT {
            left: LVIR_BOUNDS,
            ..Default::default()
        };
        let got_rect = if sel_idx >= 0 {
            unsafe { SendMessageW(hwnd_list, LVM_GETITEMRECT, sel_idx as WPARAM, &raw mut rc as LPARAM) != 0 }
        } else {
            false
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
    } else {
        // マウス右クリック座標（スクリーン座標、マルチモニタの負座標対応のため i16 キャスト）
        let x = (lparam & 0xFFFF) as i16 as i32;
        let y = ((lparam >> 16) & 0xFFFF) as i16 as i32;
        (x, y)
    };

    menu::show_context_menu(hwnd_main, side, x, y);
    true
}

fn open_file_with_default_app(path: &Path) {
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
        show_error_dialog("ファイルの実行エラー", &format!("{detail}\n(コード: {res})"));
    }
}
