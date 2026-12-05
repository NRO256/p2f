pub(crate) mod a11y;
pub(crate) mod actions;
pub(crate) mod controls;
pub(crate) mod dialogs;
pub(crate) mod ffi;
pub mod helpers;
pub(crate) mod layout;
pub(crate) mod menu;
pub(crate) mod pane;
pub(crate) mod state;
pub(crate) mod wndproc;

use std::path::PathBuf;
use std::ptr::null_mut;

use ffi::*;
use helpers::{focus_and_select_all, get_window_text, show_error_dialog, to_pcwstr};
use pane::PaneSide;
use state::{APP_STATE, AppState, with_state, with_state_mut};

struct OleGuard;

impl Drop for OleGuard {
    fn drop(&mut self) {
        unsafe {
            OleUninitialize();
        }
    }
}

pub fn run_app() -> Result<(), String> {
    unsafe {
        // COM/OLE STA初期化
        let ole_res = OleInitialize(null_mut());
        if ole_res < 0 {
            return Err(format!("OleInitialize failed: {ole_res}"));
        }
    }
    let _ole_guard = OleGuard;

    unsafe {
        let icce = INITCOMMONCONTROLSEX {
            dwSize: std::mem::size_of::<INITCOMMONCONTROLSEX>() as DWORD,
            dwICC: ICC_LISTVIEW_CLASSES | ICC_BAR_CLASSES | ICC_PROGRESS_CLASS | ICC_LINK_CLASS,
        };
        if InitCommonControlsEx(&raw const icce) == 0 {
            return Err("InitCommonControlsEx に失敗しました".to_string());
        }
    }

    let hinst = unsafe { GetModuleHandleW(null_mut()) };
    let class_name = to_pcwstr("P2F_MainWindowClass");

    let wnd_class = WNDCLASSEXW {
        lpfnWndProc: Some(wndproc::wnd_proc),
        hInstance: hinst,
        hCursor: unsafe { LoadCursorW(0, IDC_ARROW as *const u16) },
        hbrBackground: (COLOR_BTNFACE + 1) as HBRUSH,
        lpszClassName: class_name.as_ptr(),
        ..Default::default()
    };

    let reg = unsafe { RegisterClassExW(&raw const wnd_class) };
    if reg == 0 {
        return Err("RegisterClassExW に失敗しました".to_string());
    }

    // 前回異常終了時などに残留した終了済みPIDの一時作業フォルダを清掃
    crate::fs::cleanup_stale_p2f_temp_dirs();

    // 設定読み込み（前回の左右パスを復元）
    let config = crate::config::AppConfig::load();

    // CreateWindowExW呼出時に同期的に送られるWM_CREATEでon_createが呼ばれるため、
    // CreateWindowExWより前にAPP_STATEを初期化しておく
    APP_STATE.with(|cell| {
        *cell.borrow_mut() = Some(AppState::from_config(0, &config));
    });

    let title = to_pcwstr("P2F - 2-Pane Filer");
    let (win_w, win_h, win_max) = (
        config.window_width,
        config.window_height,
        config.window_maximized,
    );
    let hwnd_main = unsafe {
        CreateWindowExW(
            WS_EX_CLIENTEDGE,
            class_name.as_ptr(),
            title.as_ptr(),
            WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            win_w,
            win_h,
            0,
            0,
            hinst,
            null_mut(),
        )
    };

    if hwnd_main == 0 {
        return Err("メインウィンドウの作成に失敗しました".to_string());
    }

    let show_cmd = if win_max { SW_MAXIMIZE } else { SW_SHOW };
    unsafe {
        ShowWindow(hwnd_main, show_cmd);
        UpdateWindow(hwnd_main);
    }

    // 表示完了後に左ペインListViewへ初期フォーカスを明示的に設定
    with_state(|state| {
        state.left_pane.set_focus();
    });

    // メッセージループ（先行キーボードインターセプト）
    let mut msg = MSG::default();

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

    Ok(())
}

enum FocusTarget {
    AddressEdit(PaneSide),
    ListView,
    Other,
}

fn handle_pre_translate_key(msg: &MSG) -> bool {
    let vkey = msg.wParam;
    let is_alt = unsafe { GetKeyState(VK_MENU) < 0 };
    let is_ctrl = unsafe { GetKeyState(VK_CONTROL) < 0 };
    let is_shift = unsafe { GetKeyState(VK_SHIFT) < 0 };

    // グローバルショートカット
    if is_alt && !is_ctrl && !is_shift && vkey == VK_1 {
        with_state_mut(|state| state.switch_to_side(PaneSide::Left));
        return true;
    }
    if is_alt && !is_ctrl && !is_shift && vkey == VK_2 {
        with_state_mut(|state| state.switch_to_side(PaneSide::Right));
        return true;
    }
    if is_alt && !is_ctrl && !is_shift && vkey == VK_UP {
        actions::action_go_parent();
        return true;
    }
    if is_alt && !is_ctrl && !is_shift && vkey == VK_LEFT {
        actions::action_go_back();
        return true;
    }
    if is_alt && !is_ctrl && !is_shift && vkey == VK_RIGHT {
        actions::action_go_forward();
        return true;
    }
    if !is_alt && !is_ctrl && vkey == VK_TAB {
        with_state_mut(|state| state.toggle_active_pane());
        return true;
    }
    if is_ctrl && !is_alt && !is_shift && vkey == VK_L {
        actions::action_focus_address();
        return true;
    }

    let current_focus = unsafe { GetFocus() };
    let target = with_state(|state| {
        if state.left_pane.hwnd_edit == current_focus {
            FocusTarget::AddressEdit(PaneSide::Left)
        } else if state.right_pane.hwnd_edit == current_focus {
            FocusTarget::AddressEdit(PaneSide::Right)
        } else if state.left_pane.hwnd_list == current_focus
            || state.right_pane.hwnd_list == current_focus
        {
            FocusTarget::ListView
        } else {
            FocusTarget::Other
        }
    })
    .unwrap_or(FocusTarget::Other);

    match target {
        FocusTarget::AddressEdit(side) => {
            handle_address_edit_key(side, current_focus, vkey, is_ctrl, is_alt, is_shift)
        }
        FocusTarget::ListView => handle_listview_shortcut(vkey, is_ctrl, is_alt, is_shift),
        FocusTarget::Other => false,
    }
}

fn handle_address_edit_key(
    side: PaneSide,
    hwnd_edit: HWND,
    vkey: usize,
    is_ctrl: bool,
    is_alt: bool,
    is_shift: bool,
) -> bool {
    if vkey == VK_RETURN {
        let input_path_str = get_window_text(hwnd_edit);
        if !input_path_str.trim().is_empty() {
            let target_path = parse_user_path(&input_path_str);
            let nav_err = with_state_mut(|state| {
                state.status_notice = None;
                let res = {
                    let pane = state.pane_mut(side);
                    let r = pane.load_directory(&target_path);
                    if r.is_ok() {
                        pane.set_focus();
                    }
                    r
                };
                state.update_title_and_status();
                res.err()
            })
            .flatten();
            if let Some(e) = nav_err {
                show_error_dialog("パス移動エラー", &e);
            }
        }
        return true;
    }
    if vkey == VK_ESCAPE {
        with_state(|state| {
            state.pane(side).set_focus();
        });
        return true;
    }
    if is_ctrl && !is_alt && !is_shift && vkey == VK_A {
        focus_and_select_all(hwnd_edit);
        return true;
    }
    false
}

fn handle_listview_shortcut(vkey: usize, is_ctrl: bool, is_alt: bool, is_shift: bool) -> bool {
    // Enter: フォルダを開く / ファイルをWindowsの規定値で実行
    if !is_alt && !is_ctrl && !is_shift && vkey == VK_RETURN {
        let active_side = with_state(|state| state.active_side).unwrap_or(PaneSide::Left);
        wndproc::handle_item_activated(active_side);
        return true;
    }

    match vkey {
        VK_SPACE if !is_ctrl && !is_alt && !is_shift => actions::action_toggle_mark_item(),
        VK_F2 if !is_ctrl && !is_alt && !is_shift => actions::action_rename(),
        VK_F5 if !is_alt && !is_ctrl && !is_shift => actions::action_transfer_to_opposite(false),
        VK_F6 if !is_alt && !is_ctrl && !is_shift => actions::action_transfer_to_opposite(true),
        VK_F7 if !is_ctrl && !is_alt && !is_shift => actions::action_new_folder(),
        VK_N if is_ctrl && is_shift && !is_alt => actions::action_new_folder(),
        VK_F7 if !is_ctrl && !is_alt && is_shift => actions::action_new_file(),
        VK_N if is_ctrl && is_alt && !is_shift => actions::action_new_file(),
        VK_DELETE if !is_ctrl && !is_alt => actions::action_delete(is_shift),
        VK_C if is_ctrl && !is_alt && !is_shift => actions::action_clipboard_copy(false),
        VK_C if is_ctrl && is_shift && !is_alt => actions::action_copy_full_paths(),
        VK_X if is_ctrl && !is_alt && !is_shift => actions::action_clipboard_copy(true),
        VK_V if is_ctrl && !is_alt && !is_shift => actions::action_paste(),
        VK_F if is_ctrl && !is_alt && !is_shift => actions::action_filter_folder(),
        VK_ESCAPE if !is_ctrl && !is_alt && !is_shift => {
            return actions::action_clear_filter_if_active();
        }
        VK_I if is_ctrl && !is_alt && !is_shift => actions::action_show_selection_info(),
        VK_U if is_ctrl && !is_alt && !is_shift => actions::action_swap_panes(),
        VK_D if is_ctrl && !is_alt && !is_shift => actions::action_add_bookmark(),
        VK_H if is_ctrl && !is_alt && !is_shift => actions::action_toggle_show_hidden(),
        VK_T if is_ctrl && !is_alt && !is_shift => actions::action_open_powershell(),
        v if is_ctrl && !is_alt && !is_shift && (VK_1..=VK_9).contains(&v) => {
            actions::action_jump_bookmark(v - VK_1);
        }
        VK_OEM_PLUS if is_ctrl && !is_alt => actions::action_sync_opposite_pane(),
        VK_OEM_MINUS if is_ctrl && is_shift && !is_alt => actions::action_sync_opposite_pane(),
        VK_R if is_ctrl && !is_alt && !is_shift => actions::action_refresh(),
        VK_A if is_ctrl && !is_alt && !is_shift => actions::action_select_all(),
        _ => return false,
    }
    true
}

fn normalize_lexical_path(path: &std::path::Path) -> PathBuf {
    use std::path::Component;
    let mut out = PathBuf::new();
    for comp in path.components() {
        match comp {
            Component::CurDir => {}
            Component::ParentDir => {
                if !matches!(
                    out.components().next_back(),
                    Some(Component::RootDir | Component::Prefix(_)) | None
                ) {
                    out.pop();
                }
            }
            other => out.push(other),
        }
    }
    out
}

fn parse_user_path(input: &str) -> PathBuf {
    let trimmed = input.trim();
    // "c:" または "d:" の場合はルート "C:\" に正規化
    if trimmed.len() == 2 && trimmed.ends_with(':') && trimmed.as_bytes()[0].is_ascii_alphabetic() {
        let drive = (trimmed.as_bytes()[0] as char).to_ascii_uppercase();
        return PathBuf::from(format!("{drive}:\\"));
    }
    let raw = PathBuf::from(trimmed);
    normalize_lexical_path(&raw)
}

#[cfg(test)]
mod tests {
    use super::parse_user_path;
    use std::path::PathBuf;

    #[test]
    fn test_parse_user_path() {
        assert_eq!(parse_user_path("c:"), PathBuf::from("C:\\"));
        assert_eq!(parse_user_path("  d: "), PathBuf::from("D:\\"));
        assert_eq!(parse_user_path("C:\\Windows"), PathBuf::from("C:\\Windows"));
        assert_eq!(
            parse_user_path("C:\\Windows\\System32\\..\\System"),
            PathBuf::from("C:\\Windows\\System")
        );
        assert_eq!(
            parse_user_path("C:\\Windows\\.\\Fonts"),
            PathBuf::from("C:\\Windows\\Fonts")
        );
    }
}
