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
use helpers::{focus_and_select_all, get_window_text, set_window_text, to_pcwstr};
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

fn init_common_controls() -> Result<(), String> {
    let icce = INITCOMMONCONTROLSEX {
        dwSize: std::mem::size_of::<INITCOMMONCONTROLSEX>() as DWORD,
        dwICC: ICC_LISTVIEW_CLASSES | ICC_BAR_CLASSES | ICC_PROGRESS_CLASS,
    };
    if unsafe { InitCommonControlsEx(&raw const icce) } == 0 {
        return Err("InitCommonControlsEx に失敗しました".to_string());
    }
    Ok(())
}

fn register_main_window_class(hinst: HINSTANCE, class_name: &[u16]) -> Result<(), String> {
    let hicon_big = unsafe {
        LoadImageW(
            hinst,
            IDI_APP_ICON as *const u16,
            IMAGE_ICON,
            32,
            32,
            LR_SHARED,
        )
    };
    let hicon_small = unsafe {
        LoadImageW(
            hinst,
            IDI_APP_ICON as *const u16,
            IMAGE_ICON,
            16,
            16,
            LR_SHARED,
        )
    };

    let wnd_class = WNDCLASSEXW {
        lpfnWndProc: Some(wndproc::wnd_proc),
        hInstance: hinst,
        hIcon: hicon_big,
        hIconSm: hicon_small,
        hCursor: unsafe { LoadCursorW(0, IDC_ARROW as *const u16) },
        hbrBackground: (COLOR_BTNFACE + 1) as HBRUSH,
        lpszClassName: class_name.as_ptr(),
        ..Default::default()
    };

    let reg = unsafe { RegisterClassExW(&raw const wnd_class) };
    if reg == 0 {
        return Err("RegisterClassExW に失敗しました".to_string());
    }
    Ok(())
}

fn create_main_window(
    hinst: HINSTANCE,
    class_name: &[u16],
    config: &crate::config::AppConfig,
) -> Result<HWND, String> {
    let title = to_pcwstr("P2F - 2-Pane Filer");
    let (win_x, win_y, win_w, win_h) = resolve_initial_window_rect(
        config.window_x,
        config.window_y,
        config.window_width,
        config.window_height,
    );
    let hwnd_main = unsafe {
        CreateWindowExW(
            WS_EX_CLIENTEDGE,
            class_name.as_ptr(),
            title.as_ptr(),
            WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN,
            win_x,
            win_y,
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
    Ok(hwnd_main)
}

fn run_message_loop(hwnd_main: HWND) {
    let mut msg = MSG::default();
    loop {
        let ret = unsafe { GetMessageW(&mut msg, 0, 0, 0) };
        if ret <= 0 {
            break;
        }
        // キーボードメッセージの先行インターセプト
        if (msg.message == WM_KEYDOWN || msg.message == WM_SYSKEYDOWN)
            && handle_pre_translate_key(hwnd_main, &msg)
        {
            continue;
        }
        unsafe {
            TranslateMessage(&raw const msg);
            DispatchMessageW(&raw const msg);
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

    init_common_controls()?;

    let hinst = unsafe { GetModuleHandleW(null_mut()) };
    let class_name = to_pcwstr("P2F_MainWindowClass");
    register_main_window_class(hinst, &class_name)?;

    // 前回異常終了時などに残留した終了済みPIDの一時作業フォルダを清掃
    crate::fs::cleanup_stale_p2f_temp_dirs();

    // 設定読み込み（前回の左右パスを復元し、起動時パス引数があれば優先適用）
    let mut config = crate::config::AppConfig::load();
    let cli_args: Vec<std::ffi::OsString> = std::env::args_os().skip(1).collect();
    config.apply_cli_paths(&cli_args);

    // CreateWindowExW呼出時に同期的に送られるWM_CREATEでon_createが呼ばれるため、
    // CreateWindowExWより前にAPP_STATEを初期化しておく
    APP_STATE.with(|cell| {
        *cell.borrow_mut() = Some(AppState::from_config(0, &config));
    });

    let hwnd_main = create_main_window(hinst, &class_name, &config)?;
    let show_cmd = if config.window_maximized {
        SW_MAXIMIZE
    } else {
        SW_SHOW
    };
    unsafe {
        ShowWindow(hwnd_main, show_cmd);
        UpdateWindow(hwnd_main);
    }

    // 表示完了後に左ペインListViewへ初期フォーカスを明示的に設定
    with_state(|state| {
        state.left_pane.set_focus();
    });

    run_message_loop(hwnd_main);
    Ok(())
}

enum FocusTarget {
    AddressEdit(PaneSide),
    ListView,
    Other,
}

fn handle_pre_translate_key(hwnd_main: HWND, msg: &MSG) -> bool {
    if hwnd_main == 0 || unsafe { IsWindowEnabled(hwnd_main) == 0 } {
        return false;
    }
    if msg.hwnd != hwnd_main && unsafe { IsChild(hwnd_main, msg.hwnd) == 0 } {
        return false;
    }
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
            let _ = actions::navigate_pane_to(side, &target_path, "パス移動エラー", None, true);
        }
        return true;
    }
    if vkey == VK_ESCAPE {
        with_state(|state| {
            let pane = state.pane(side);
            set_window_text(hwnd_edit, &pane.current_path.to_string_lossy());
            pane.set_focus();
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
        VK_H if is_ctrl && is_shift && !is_alt => actions::action_show_file_hashes(),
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

fn parse_user_path(input: &str) -> PathBuf {
    crate::fs::normalize_user_path(input)
}

fn clamp_window_rect_to_work_area(
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    work: RECT,
    dpi: u32,
) -> (i32, i32, i32, i32) {
    let min_w = dialogs::scale_for_dpi(crate::config::MIN_WINDOW_WIDTH, dpi);
    let min_h = dialogs::scale_for_dpi(crate::config::MIN_WINDOW_HEIGHT, dpi);
    let work_w = (work.right - work.left).max(1);
    let work_h = (work.bottom - work.top).max(1);
    let effective_min_w = min_w.min(work_w);
    let effective_min_h = min_h.min(work_h);
    let clamped_w = w.clamp(effective_min_w, work_w);
    let clamped_h = h.clamp(effective_min_h, work_h);
    let max_x = (work.right - clamped_w).max(work.left);
    let max_y = (work.bottom - clamped_h).max(work.top);
    let clamped_x = x.clamp(work.left, max_x);
    let clamped_y = y.clamp(work.top, max_y);
    (clamped_x, clamped_y, clamped_w, clamped_h)
}

fn resolve_initial_window_rect(
    saved_x: Option<i32>,
    saved_y: Option<i32>,
    saved_w: i32,
    saved_h: i32,
) -> (i32, i32, i32, i32) {
    let (Some(x), Some(y)) = (saved_x, saved_y) else {
        return (CW_USEDEFAULT, CW_USEDEFAULT, saved_w, saved_h);
    };
    let rc = RECT {
        left: x,
        top: y,
        right: x.saturating_add(saved_w),
        bottom: y.saturating_add(saved_h),
    };
    let hmon = unsafe { MonitorFromRect(&raw const rc, MONITOR_DEFAULTTONEAREST) };
    if hmon == 0 {
        return (CW_USEDEFAULT, CW_USEDEFAULT, saved_w, saved_h);
    }
    let mut mi = MONITORINFO::default();
    if unsafe { GetMonitorInfoW(hmon, &raw mut mi) } == 0 {
        return (CW_USEDEFAULT, CW_USEDEFAULT, saved_w, saved_h);
    }
    let dpi = unsafe { GetDpiForSystem() }.max(96);
    clamp_window_rect_to_work_area(x, y, saved_w, saved_h, mi.rcWork, dpi)
}

#[cfg(test)]
mod tests {
    use super::{RECT, clamp_window_rect_to_work_area, parse_user_path};
    use std::path::PathBuf;

    #[test]
    fn test_clamp_window_rect_to_work_area() {
        let work = RECT {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1040,
        };
        // 通常範囲内はそのまま
        assert_eq!(
            clamp_window_rect_to_work_area(100, 80, 1000, 650, work, 96),
            (100, 80, 1000, 650)
        );
        // 画面外（マルチモニタ切断後など）は可視領域へ安全クランプ
        assert_eq!(
            clamp_window_rect_to_work_area(3000, -500, 1000, 650, work, 96),
            (920, 0, 1000, 650)
        );
        // 作業領域を超えるサイズは作業領域に収める
        assert_eq!(
            clamp_window_rect_to_work_area(0, 0, 2500, 1500, work, 96),
            (0, 0, 1920, 1040)
        );
        // 高 DPI（144 = 150%）では最小幅・最小高さも DPI スケーリングされてクランプされる
        let (_, _, w144, h144) = clamp_window_rect_to_work_area(0, 0, 100, 100, work, 144);
        assert_eq!(
            w144,
            super::dialogs::scale_for_dpi(crate::config::MIN_WINDOW_WIDTH, 144)
        );
        assert_eq!(
            h144,
            super::dialogs::scale_for_dpi(crate::config::MIN_WINDOW_HEIGHT, 144)
        );
        // 狭小高 DPI モニタ（800x560 @ 150% DPI: min_w=960 > 800）でもはみ出さずパニックしない
        let narrow_work = RECT {
            left: 0,
            top: 40,
            right: 800,
            bottom: 600,
        };
        assert_eq!(
            clamp_window_rect_to_work_area(100, 100, 1000, 700, narrow_work, 144),
            (0, 40, 800, 560)
        );
    }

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
        assert_eq!(parse_user_path(r"\\"), PathBuf::from(r"\\"));
        assert_eq!(parse_user_path(r"\\NAS01\"), PathBuf::from(r"\\NAS01"));
        assert_eq!(
            parse_user_path(r"\\NAS01\Share\Sub\.."),
            PathBuf::from(r"\\NAS01\Share")
        );
    }
}
