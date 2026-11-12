use std::panic::catch_unwind;
use std::path::Path;

use super::controls::*;
use super::ffi::*;
use super::helpers::*;
use super::layout;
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
        WM_NOTIFY => on_notify(hwnd, lparam),
        WM_SYSKEYDOWN => {
            // Alt+1: 左ペイン, Alt+2: 右ペイン
            if wparam == 0x31 {
                // '1'
                with_state_mut(|state| {
                    state.switch_to_side(PaneSide::Left);
                });
                return 0;
            } else if wparam == 0x32 {
                // '2'
                with_state_mut(|state| {
                    state.switch_to_side(PaneSide::Right);
                });
                return 0;
            }
            unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
        }
        WM_COMMAND => {
            // エディットコントロールでのEnter等の通知
            unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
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
    with_state_mut(|state| {
        state.active_side = side;
        let pane = state.active_pane_mut();
        if let Some(entry) = pane.get_selected_entry() {
            let entry_name = entry.name.clone();
            let entry_path = entry.path.clone();
            let is_dir = entry.is_dir;

            if is_dir {
                if entry_name == ".." {
                    // 親フォルダへ戻る
                    let current = pane.current_path.clone();
                    if let Some(parent) = current.parent() {
                        let cur_dir_name = current
                            .file_name()
                            .map(|n| n.to_string_lossy().to_string());
                        pane.last_entered_dir_name = cur_dir_name;
                        let p = parent.to_path_buf();
                        if let Err(e) = pane.load_directory(&p) {
                            show_error_dialog("フォルダ移動エラー", &e);
                        } else {
                            pane.set_focus();
                        }
                    }
                } else {
                    // フォルダに入る
                    if let Err(e) = pane.load_directory(&entry_path) {
                        show_error_dialog("フォルダ移動エラー", &e);
                    } else {
                        pane.set_focus();
                    }
                }
            } else {
                // ファイル実行（関連付け起動）
                open_file_with_default_app(&entry_path);
            }
        }
        state.update_title_and_status();
    });
}

pub fn handle_listview_keydown(side: PaneSide, vkey: usize) {
    match vkey {
        VK_BACK => {
            // BackSpace: 親フォルダへ戻る
            with_state_mut(|state| {
                state.active_side = side;
                let pane = state.active_pane_mut();
                let current = pane.current_path.clone();
                if let Some(parent) = current.parent() {
                    let cur_dir_name = current
                        .file_name()
                        .map(|n| n.to_string_lossy().to_string());
                    pane.last_entered_dir_name = cur_dir_name;
                    let p = parent.to_path_buf();
                    if let Err(e) = pane.load_directory(&p) {
                        show_error_dialog("フォルダ移動エラー", &e);
                    } else {
                        pane.set_focus();
                    }
                }
                state.update_title_and_status();
            });
        }
        VK_F5 => {
            // F5: リフレッシュ
            with_state_mut(|state| {
                state.active_side = side;
                let _ = state.active_pane_mut().refresh();
                state.update_title_and_status();
            });
        }
        _ => {}
    }
}

fn open_file_with_default_app(path: &Path) {
    let path_str = path.to_string_lossy();
    let _ = std::process::Command::new("explorer")
        .arg(path_str.as_ref())
        .spawn();
}
