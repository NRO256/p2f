pub mod actions;
pub mod controls;
pub mod dialogs;
pub mod ffi;
pub mod helpers;
pub mod layout;
pub mod menu;
pub mod pane;
pub mod state;
pub mod wndproc;

use std::path::PathBuf;
use std::ptr::null_mut;

use ffi::*;
use helpers::{from_wide_ptr, show_error_dialog, to_pcwstr};
use pane::PaneSide;
use state::{with_state, with_state_mut, AppState, APP_STATE};

pub fn run_app() -> Result<(), String> {
    unsafe {
        // COM/OLE STA初期化
        let ole_res = OleInitialize(null_mut());
        if ole_res < 0 {
            return Err(format!("OleInitialize failed: {ole_res}"));
        }
        InitCommonControls();
    }

    let hinst = unsafe { GetModuleHandleW(null_mut()) };
    let class_name = to_pcwstr("P2F_MainWindowClass");

    let wnd_class = WNDCLASSEXW {
        cbSize: std::mem::size_of::<WNDCLASSEXW>() as UINT,
        style: 0,
        lpfnWndProc: Some(wndproc::wnd_proc),
        cbClsExtra: 0,
        cbWndExtra: 0,
        hInstance: hinst,
        hIcon: 0,
        hCursor: unsafe { LoadCursorW(0, IDC_ARROW as *const u16) },
        hbrBackground: (COLOR_BTNFACE + 1) as HBRUSH,
        lpszMenuName: null_mut(),
        lpszClassName: class_name.as_ptr(),
        hIconSm: 0,
    };

    let reg = unsafe { RegisterClassExW(&raw const wnd_class) };
    if reg == 0 {
        return Err("RegisterClassExW に失敗しました".to_string());
    }

    // 設定読み込み（前回の左右パスを復元）
    let config = crate::config::AppConfig::load();

    // CreateWindowExW呼出時に同期的に送られるWM_CREATEでon_createが呼ばれるため、
    // CreateWindowExWより前にAPP_STATEを初期化しておく
    APP_STATE.with(|cell| {
        *cell.borrow_mut() = Some(AppState::new(
            0,
            &config.left_path,
            &config.right_path,
        ));
    });

    let title = to_pcwstr("P2F - 2-Pane Filer");
    let hwnd_main = unsafe {
        CreateWindowExW(
            WS_EX_CLIENTEDGE,
            class_name.as_ptr(),
            title.as_ptr(),
            WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            1000,
            650,
            0,
            0,
            hinst,
            null_mut(),
        )
    };

    if hwnd_main == 0 {
        return Err("メインウィンドウの作成に失敗しました".to_string());
    }

    with_state_mut(|state| {
        state.hwnd_main = hwnd_main;
        state.update_title_and_status();
    });

    unsafe {
        ShowWindow(hwnd_main, SW_SHOW);
        UpdateWindow(hwnd_main);
    }

    // 表示完了後に左ペインListViewへ初期フォーカスを明示的に設定
    with_state(|state| {
        state.left_pane.set_focus();
    });

    // メッセージループ（先行キーボードインターセプト）
    let mut msg = MSG {
        hwnd: 0,
        message: 0,
        wParam: 0,
        lParam: 0,
        time: 0,
        pt: POINT::default(),
    };

    loop {
        let ret = unsafe { GetMessageW(&mut msg, 0, 0, 0) };
        if ret <= 0 {
            break;
        }

        // キーボードメッセージの先行インターセプト
        if (msg.message == WM_KEYDOWN || msg.message == WM_SYSKEYDOWN)
            && handle_pre_translate_key(&msg)
        {
            continue; // アプリ側で処理完了したためDispatchをスキップ
        }

        unsafe {
            TranslateMessage(&raw const msg);
            DispatchMessageW(&raw const msg);
        }
    }

    unsafe {
        OleUninitialize();
    }

    Ok(())
}

fn handle_pre_translate_key(msg: &MSG) -> bool {
    let vkey = msg.wParam;
    let is_alt = unsafe { GetKeyState(0x12) < 0 }; // VK_MENU
    let is_ctrl = unsafe { GetKeyState(0x11) < 0 }; // VK_CONTROL
    let is_shift = unsafe { GetKeyState(0x10) < 0 }; // VK_SHIFT

    // Alt+1: 左ペインへフォーカス
    if is_alt && vkey == 0x31 {
        with_state_mut(|state| {
            state.switch_to_side(PaneSide::Left);
        });
        return true;
    }

    // Alt+2: 右ペインへフォーカス
    if is_alt && vkey == 0x32 {
        with_state_mut(|state| {
            state.switch_to_side(PaneSide::Right);
        });
        return true;
    }

    // Alt+上矢印: 親フォルダへ移動
    if is_alt && !is_ctrl && !is_shift && vkey == VK_UP {
        actions::action_go_parent();
        return true;
    }

    // Tabキー: ペイン切り替え（左右リスト間）
    if !is_alt && !is_ctrl && vkey == VK_TAB {
        with_state_mut(|state| {
            state.toggle_active_pane();
        });
        return true;
    }

    // Ctrl+L: アドレス欄へフォーカス（Alt+Dはドライブメニューと競合するため廃止）
    if is_ctrl && !is_alt && !is_shift && vkey == 0x4C {
        with_state(|state| {
            let active = state.active_pane();
            if active.hwnd_edit != 0 {
                unsafe {
                    SetFocus(active.hwnd_edit);
                    // 全選択: EM_SETSEL (0, -1)
                    SendMessageW(active.hwnd_edit, 0x00B1, 0, -1);
                }
            }
        });
        return true;
    }

    let current_focus = unsafe { GetFocus() };

    // 1. アドレス欄にフォーカスがある時の Enter と Escape の特別処理
    let mut edit_handled = false;
    with_state_mut(|state| {
        let is_left_edit = state.left_pane.hwnd_edit == current_focus;
        let is_right_edit = state.right_pane.hwnd_edit == current_focus;

        if is_left_edit || is_right_edit {
            let side = if is_left_edit {
                PaneSide::Left
            } else {
                PaneSide::Right
            };

            if vkey == VK_RETURN {
                // Enter: パス移動
                let hwnd_edit = current_focus;
                let len = unsafe { GetWindowTextLengthW(hwnd_edit) };
                if len > 0 {
                    let mut buf: Vec<u16> = vec![0; (len + 1) as usize];
                    unsafe {
                        GetWindowTextW(hwnd_edit, buf.as_mut_ptr(), len + 1);
                    }
                    let input_path_str = unsafe { from_wide_ptr(buf.as_ptr()) };
                    let target_path = parse_user_path(&input_path_str);

                    let pane = if side == PaneSide::Left {
                        &mut state.left_pane
                    } else {
                        &mut state.right_pane
                    };

                    if let Err(e) = pane.load_directory(&target_path) {
                        show_error_dialog("パス移動エラー", &e);
                    } else {
                        pane.set_focus();
                    }
                    state.update_title_and_status();
                }
                edit_handled = true;
            } else if vkey == VK_ESCAPE {
                // Escape: リストビューへフォーカス復帰
                let pane = if side == PaneSide::Left {
                    &state.left_pane
                } else {
                    &state.right_pane
                };
                pane.set_focus();
                edit_handled = true;
            } else if is_ctrl && !is_alt && !is_shift && vkey == 0x41 {
                // Ctrl+A: アドレス欄テキスト全選択
                unsafe {
                    SendMessageW(current_focus, 0x00B1, 0, -1); // EM_SETSEL
                }
                edit_handled = true;
            }
        }
    });

    if edit_handled {
        return true;
    }

    // 2. リストビューにフォーカスがある時のファイル操作ショートカット
    let mut is_list_focus = false;
    with_state(|state| {
        is_list_focus = state.left_pane.hwnd_list == current_focus
            || state.right_pane.hwnd_list == current_focus;
    });

    if is_list_focus {
        // Enter: フォルダを開く / ファイルをWindowsの規定値で実行
        if !is_alt && !is_ctrl && !is_shift && vkey == VK_RETURN {
            let active_side = with_state(|state| state.active_side).unwrap_or(PaneSide::Left);
            wndproc::handle_item_activated(active_side);
            return true;
        }

        // F2: リネーム
        if vkey == VK_F2 {
            actions::action_rename();
            return true;
        }

        // F5: 反対ペインへ直接コピー
        if !is_alt && !is_ctrl && !is_shift && vkey == VK_F5 {
            actions::action_copy_to_opposite();
            return true;
        }

        // F6: 反対ペインへ直接移動
        if !is_alt && !is_ctrl && vkey == VK_F6 {
            actions::action_move_to_opposite();
            return true;
        }

        // F7 または Ctrl+Shift+N: 新規フォルダ作成
        if (!is_shift && vkey == VK_F7) || (is_ctrl && is_shift && vkey == 0x4E) {
            actions::action_new_folder();
            return true;
        }

        // Shift+F7 または Ctrl+Alt+N: 新規空ファイル作成
        if (is_shift && vkey == VK_F7) || (is_ctrl && is_alt && vkey == 0x4E) {
            actions::action_new_file();
            return true;
        }

        // Delete: 削除（Shift併用で完全削除）
        if vkey == VK_DELETE {
            actions::action_delete(is_shift);
            return true;
        }

        // Ctrl+C: コピー
        if is_ctrl && !is_alt && !is_shift && vkey == 0x43 {
            actions::action_copy_selection();
            return true;
        }

        // Ctrl+X: 切り取り
        if is_ctrl && !is_alt && !is_shift && vkey == 0x58 {
            actions::action_cut_selection();
            return true;
        }

        // Ctrl+V: 貼り付け
        if is_ctrl && !is_alt && !is_shift && vkey == 0x56 {
            actions::action_paste();
            return true;
        }

        // Ctrl+R: 最新の情報に更新（リフレッシュ）
        if is_ctrl && !is_alt && vkey == 0x52 {
            actions::action_refresh();
            return true;
        }

        // Ctrl+A: すべて選択
        if is_ctrl && !is_alt && !is_shift && vkey == 0x41 {
            actions::action_select_all();
            return true;
        }
    }

    false
}

fn parse_user_path(input: &str) -> PathBuf {
    let trimmed = input.trim();
    // "c:" または "d:" の場合はルート "C:\" に正規化
    if trimmed.len() == 2 && trimmed.ends_with(':') && trimmed.as_bytes()[0].is_ascii_alphabetic() {
        let drive = trimmed.chars().next().unwrap().to_ascii_uppercase();
        return PathBuf::from(format!("{drive}:\\"));
    }
    PathBuf::from(trimmed)
}
