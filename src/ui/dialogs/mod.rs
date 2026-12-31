mod about;
mod filter;
mod hash;
mod input;
mod overwrite;
mod progress;
mod wait;

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::ptr::null_mut;

use super::controls::create_default_font;
use super::ffi::*;
use super::helpers::{
    apply_control_theme, apply_window_dark_mode, current_pane_theme_colors, get_window_dpi,
    is_dark_mode, to_pcwstr,
};

pub(crate) use about::show_about_dialog;
pub(crate) use filter::prompt_filter_keyword;
pub(crate) use hash::{HashDisplayEntry, show_hash_dialog};
pub(crate) use input::prompt_input;
pub(crate) use progress::{ProgressReporter, run_with_progress_dialog};
pub(crate) use wait::run_cancellable_wait_dialog;

#[derive(Clone, Copy)]
struct DialogDefIdFrame {
    base_id: usize,
    active_id: usize,
}

#[derive(Clone, Copy)]
struct SubclassedEditInfo {
    hwnd_dlg: HWND,
    old_proc: isize,
    tab_escape: bool,
}

thread_local! {
    static DIALOG_DEF_ID_STACK: RefCell<Vec<DialogDefIdFrame>> = const { RefCell::new(Vec::new()) };
    static DIALOG_EDIT_SUBCLASSES: RefCell<HashMap<HWND, SubclassedEditInfo>> =
        RefCell::new(HashMap::new());
    static DIALOG_THEME_DEPTH: Cell<usize> = const { Cell::new(0) };
    static DIALOG_BG_BRUSH: Cell<HBRUSH> = const { Cell::new(0) };
    static DIALOG_EDIT_BRUSH: Cell<HBRUSH> = const { Cell::new(0) };
}

unsafe extern "system" fn common_dialog_edit_proc(
    hwnd: HWND,
    msg: UINT,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    guard_wnd_proc(hwnd, msg, wparam, lparam, || {
        let info = DIALOG_EDIT_SUBCLASSES.with(|m| m.borrow().get(&hwnd).copied());
        if let Some(info) = info {
            if info.tab_escape && msg == WM_KEYDOWN && wparam == VK_TAB && info.hwnd_dlg != 0 {
                let shift = unsafe { GetKeyState(VK_SHIFT) < 0 };
                let next = unsafe { GetNextDlgTabItem(info.hwnd_dlg, hwnd, i32::from(shift)) };
                if next != 0 {
                    unsafe {
                        SetFocus(next);
                    }
                    return 0;
                }
            } else if info.tab_escape && msg == WM_CHAR && wparam == 0x09 {
                return 0;
            } else if msg == WM_KEYDOWN && wparam == VK_A && unsafe { GetKeyState(VK_CONTROL) < 0 }
            {
                unsafe {
                    SendMessageW(hwnd, EM_SETSEL, 0, -1);
                }
                return 0;
            } else if msg == WM_CHAR && wparam == 0x01 {
                return 0;
            }

            if msg == WM_NCDESTROY {
                DIALOG_EDIT_SUBCLASSES.with(|m| {
                    m.borrow_mut().remove(&hwnd);
                });
            }

            if info.old_proc != 0 {
                return unsafe { CallWindowProcW(info.old_proc, hwnd, msg, wparam, lparam) };
            }
        }
        unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
    })
}

pub(super) fn attach_dialog_edit_subclass(hwnd_dlg: HWND, hwnd_edit: HWND, tab_escape: bool) {
    if hwnd_edit == 0 {
        return;
    }
    let old_proc = unsafe {
        SetWindowLongPtrW(
            hwnd_edit,
            GWLP_WNDPROC,
            common_dialog_edit_proc as *const () as isize,
        )
    };
    if old_proc != 0 {
        DIALOG_EDIT_SUBCLASSES.with(|m| {
            m.borrow_mut().insert(
                hwnd_edit,
                SubclassedEditInfo {
                    hwnd_dlg,
                    old_proc,
                    tab_escape,
                },
            );
        });
    }
}

fn acquire_dialog_theme_brushes() {
    let depth = DIALOG_THEME_DEPTH.with(Cell::get);
    DIALOG_THEME_DEPTH.with(|d| d.set(depth + 1));
    if depth == 0 && is_dark_mode() {
        let colors = current_pane_theme_colors();
        let bg = unsafe { CreateSolidBrush(colors.window_bg) };
        let edit_bg = unsafe { CreateSolidBrush(colors.active_bg) };
        DIALOG_BG_BRUSH.with(|b| b.set(bg));
        DIALOG_EDIT_BRUSH.with(|b| b.set(edit_bg));
    }
}

fn release_dialog_theme_brushes() {
    let depth = DIALOG_THEME_DEPTH.with(Cell::get);
    if depth <= 1 {
        DIALOG_THEME_DEPTH.with(|d| d.set(0));
        for cell in [&DIALOG_BG_BRUSH, &DIALOG_EDIT_BRUSH] {
            let hbr = cell.with(|b| b.replace(0));
            if hbr != 0 {
                unsafe {
                    DeleteObject(hbr);
                }
            }
        }
    } else {
        DIALOG_THEME_DEPTH.with(|d| d.set(depth - 1));
    }
}

pub(super) struct DialogDefIdGuard;

impl Drop for DialogDefIdGuard {
    fn drop(&mut self) {
        DIALOG_DEF_ID_STACK.with(|stack| {
            stack.borrow_mut().pop();
        });
    }
}

pub(super) fn push_dialog_def_id(id: usize) -> DialogDefIdGuard {
    let masked = id & 0xFFFF;
    DIALOG_DEF_ID_STACK.with(|stack| {
        stack.borrow_mut().push(DialogDefIdFrame {
            base_id: masked,
            active_id: masked,
        });
    });
    DialogDefIdGuard
}

fn current_dialog_base_def_id() -> usize {
    DIALOG_DEF_ID_STACK.with(|stack| stack.borrow().last().map_or(IDOK, |f| f.base_id))
}

fn current_dialog_active_def_id() -> usize {
    DIALOG_DEF_ID_STACK.with(|stack| stack.borrow().last().map_or(IDOK, |f| f.active_id))
}

fn set_current_dialog_active_def_id(id: usize) {
    let masked = id & 0xFFFF;
    DIALOG_DEF_ID_STACK.with(|stack| {
        if let Some(top) = stack.borrow_mut().last_mut() {
            top.active_id = masked;
        }
    });
}

fn get_window_class_name_ascii_lower(hwnd: HWND) -> Option<String> {
    if hwnd == 0 {
        return None;
    }
    let mut buf = [0u16; 64];
    let len = unsafe { GetClassNameW(hwnd, buf.as_mut_ptr(), buf.len() as i32) };
    if len <= 0 {
        return None;
    }
    Some(String::from_utf16_lossy(&buf[..len as usize]).to_ascii_lowercase())
}

fn is_edit_control(hwnd: HWND) -> bool {
    get_window_class_name_ascii_lower(hwnd).is_some_and(|c| c == "edit")
}

fn is_push_button_control(hwnd: HWND) -> bool {
    if get_window_class_name_ascii_lower(hwnd).as_deref() != Some("button") {
        return false;
    }
    let style = unsafe { GetWindowLongPtrW(hwnd, GWL_STYLE) as DWORD };
    let btn_type = style & BS_TYPEMASK;
    btn_type == BS_PUSHBUTTON || btn_type == BS_DEFPUSHBUTTON
}

fn restore_default_button_visual_if_needed(hwnd_dlg: HWND) {
    let focus = unsafe { GetFocus() };
    if focus != 0 && is_push_button_control(focus) {
        return;
    }
    let base_id = current_dialog_base_def_id();
    let active_id = current_dialog_active_def_id();
    if active_id == base_id {
        return;
    }
    let h_prev = unsafe { GetDlgItem(hwnd_dlg, active_id as i32) };
    if h_prev != 0 && is_push_button_control(h_prev) {
        unsafe {
            SendMessageW(h_prev, BM_SETSTYLE, BS_PUSHBUTTON as WPARAM, 1);
        }
    }
    let h_base = unsafe { GetDlgItem(hwnd_dlg, base_id as i32) };
    if h_base != 0 && is_push_button_control(h_base) {
        unsafe {
            SendMessageW(h_base, BM_SETSTYLE, BS_DEFPUSHBUTTON as WPARAM, 1);
        }
    }
    set_current_dialog_active_def_id(base_id);
}

pub(crate) fn scale_for_dpi(px: i32, dpi: u32) -> i32 {
    ((px as i64 * dpi as i64 + 48) / 96) as i32
}

fn calc_window_size(client_w: i32, client_h: i32, style: DWORD, dpi: u32) -> (i32, i32) {
    let mut rc = RECT {
        left: 0,
        top: 0,
        right: client_w,
        bottom: client_h,
    };
    let ok = unsafe { AdjustWindowRectExForDpi(&raw mut rc, style, 0, 0, dpi) };
    if ok != 0 {
        (rc.right - rc.left, rc.bottom - rc.top)
    } else {
        (
            client_w + scale_for_dpi(16, dpi),
            client_h + scale_for_dpi(39, dpi),
        )
    }
}

pub(super) struct DialogChildSpec<'a> {
    pub class_name: &'a str,
    pub text: &'a str,
    pub style: DWORD,
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    pub id: usize,
}

pub(super) fn create_dialog_child(
    hwnd_parent: HWND,
    hinstance: HINSTANCE,
    dpi: u32,
    spec: &DialogChildSpec<'_>,
) -> HWND {
    let class_w = to_pcwstr(spec.class_name);
    let text_w = to_pcwstr(spec.text);
    let hwnd = unsafe {
        CreateWindowExW(
            0,
            class_w.as_ptr(),
            text_w.as_ptr(),
            spec.style,
            scale_for_dpi(spec.x, dpi),
            scale_for_dpi(spec.y, dpi),
            scale_for_dpi(spec.w, dpi),
            scale_for_dpi(spec.h, dpi),
            hwnd_parent,
            spec.id as HMENU,
            hinstance,
            null_mut(),
        )
    };
    if hwnd != 0 && is_dark_mode() {
        apply_control_theme(hwnd, true);
    }
    hwnd
}

fn clamp_dialog_pos_to_work_area(
    px: i32,
    py: i32,
    dlg_w: i32,
    dlg_h: i32,
    work: RECT,
) -> (i32, i32) {
    let max_x = (work.right - dlg_w).max(work.left);
    let max_y = (work.bottom - dlg_h).max(work.top);
    (px.clamp(work.left, max_x), py.clamp(work.top, max_y))
}

fn clamp_pos_to_parent_monitor(
    hwnd_parent: HWND,
    px: i32,
    py: i32,
    dlg_w: i32,
    dlg_h: i32,
) -> (i32, i32) {
    let hmon = unsafe { MonitorFromWindow(hwnd_parent, MONITOR_DEFAULTTONEAREST) };
    if hmon == 0 {
        return (px, py);
    }
    let mut mi = MONITORINFO::default();
    if unsafe { GetMonitorInfoW(hmon, &raw mut mi) } == 0 {
        return (px, py);
    }
    clamp_dialog_pos_to_work_area(px, py, dlg_w, dlg_h, mi.rcWork)
}

pub(super) fn create_modal_dialog_window(
    hwnd_parent: HWND,
    class_name_str: &str,
    wnd_proc: unsafe extern "system" fn(HWND, UINT, WPARAM, LPARAM) -> LRESULT,
    title: &str,
    base_client_w: i32,
    base_client_h: i32,
) -> Option<(HWND, HINSTANCE, HFONT, u32, HWND)> {
    let hinst = unsafe { GetModuleHandleW(null_mut()) };
    let class_name = to_pcwstr(class_name_str);

    let hicon_big = unsafe {
        LoadImageW(
            hinst,
            IDI_APP_ICON as *const u16,
            IMAGE_ICON,
            scale_for_dpi(32, get_window_dpi(hwnd_parent)),
            scale_for_dpi(32, get_window_dpi(hwnd_parent)),
            LR_SHARED,
        )
    };
    let hicon_small = unsafe {
        LoadImageW(
            hinst,
            IDI_APP_ICON as *const u16,
            IMAGE_ICON,
            scale_for_dpi(16, get_window_dpi(hwnd_parent)),
            scale_for_dpi(16, get_window_dpi(hwnd_parent)),
            LR_SHARED,
        )
    };
    let wnd_class = WNDCLASSEXW {
        lpfnWndProc: Some(wnd_proc),
        hInstance: hinst,
        hIcon: hicon_big,
        hIconSm: hicon_small,
        hCursor: unsafe { LoadCursorW(0, IDC_ARROW as *const u16) },
        hbrBackground: (COLOR_BTNFACE + 1) as HBRUSH,
        lpszClassName: class_name.as_ptr(),
        ..Default::default()
    };
    unsafe {
        RegisterClassExW(&raw const wnd_class);
    }

    let dpi = get_window_dpi(hwnd_parent);
    let style = WS_OVERLAPPEDWINDOW & !(WS_THICKFRAME | WS_MAXIMIZEBOX | WS_MINIMIZEBOX);
    let client_w = scale_for_dpi(base_client_w, dpi);
    let client_h = scale_for_dpi(base_client_h, dpi);
    let (dlg_w, dlg_h) = calc_window_size(client_w, client_h, style, dpi);

    // 親ウィンドウ中央に配置（スクリーン座標）
    let prev_focus = unsafe { GetFocus() };
    let mut parent_rect = RECT::default();
    let has_parent_rect = unsafe { GetWindowRect(hwnd_parent, &mut parent_rect) != 0 };
    let (px, py) = if has_parent_rect {
        let pw = parent_rect.right - parent_rect.left;
        let ph = parent_rect.bottom - parent_rect.top;
        clamp_pos_to_parent_monitor(
            hwnd_parent,
            parent_rect.left + (pw - dlg_w) / 2,
            parent_rect.top + (ph - dlg_h) / 2,
            dlg_w,
            dlg_h,
        )
    } else {
        (CW_USEDEFAULT, CW_USEDEFAULT)
    };

    let title_w = to_pcwstr(title);
    let hwnd_dlg = unsafe {
        CreateWindowExW(
            0,
            class_name.as_ptr(),
            title_w.as_ptr(),
            style,
            px,
            py,
            dlg_w,
            dlg_h,
            hwnd_parent,
            0,
            hinst,
            null_mut(),
        )
    };

    if hwnd_dlg == 0 {
        return None;
    }

    unsafe {
        SetWindowLongPtrW(hwnd_dlg, GWLP_USERDATA, 0);
    }

    acquire_dialog_theme_brushes();
    apply_window_dark_mode(hwnd_dlg, is_dark_mode());

    let hfont = create_default_font(hwnd_dlg);
    Some((hwnd_dlg, hinst, hfont, dpi, prev_focus))
}

pub(super) fn close_dialog(hwnd: HWND) {
    if hwnd != 0 {
        unsafe {
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, 1);
        }
    }
}

pub(super) fn cleanup_unshown_modal_dialog(hwnd_dlg: HWND, hfont: HFONT) {
    unsafe {
        if hwnd_dlg != 0 && IsWindow(hwnd_dlg) != 0 {
            SetWindowLongPtrW(hwnd_dlg, GWLP_USERDATA, 0);
            DestroyWindow(hwnd_dlg);
        }
        if hfont != 0 {
            DeleteObject(hfont);
        }
    }
    release_dialog_theme_brushes();
}

pub(super) fn run_modal_message_loop(
    hwnd_dlg: HWND,
    hwnd_parent: HWND,
    hfont: HFONT,
    initial_focus: HWND,
    prev_focus: HWND,
) {
    unsafe {
        EnableWindow(hwnd_parent, 0);
        ShowWindow(hwnd_dlg, SW_SHOW);
        UpdateWindow(hwnd_dlg);
        if initial_focus != 0 {
            SetFocus(initial_focus);
        }
    }

    let is_open =
        |dlg: HWND| unsafe { IsWindow(dlg) != 0 && GetWindowLongPtrW(dlg, GWLP_USERDATA) == 0 };

    let mut msg = MSG::default();
    let mut quit_code: Option<i32> = None;
    while is_open(hwnd_dlg) {
        let ret = unsafe { GetMessageW(&mut msg, 0, 0, 0) };
        if ret == 0 {
            quit_code = Some(msg.wParam as i32);
            break;
        }
        if ret < 0 {
            break;
        }

        if msg.message == WM_KEYDOWN
            && msg.wParam == VK_RETURN
            && unsafe {
                GetKeyState(VK_CONTROL) >= 0
                    && GetKeyState(VK_MENU) >= 0
                    && GetKeyState(VK_SHIFT) >= 0
            }
        {
            let focus = unsafe { GetFocus() };
            if focus != 0 && is_push_button_control(focus) {
                if unsafe { IsWindowEnabled(focus) != 0 } {
                    let ctrl_id = unsafe { GetDlgCtrlID(focus) } as usize;
                    if ctrl_id != 0 {
                        unsafe {
                            SendMessageW(hwnd_dlg, WM_COMMAND, ctrl_id, focus as LPARAM);
                        }
                    }
                }
                if !is_open(hwnd_dlg) {
                    break;
                }
                continue;
            }
            let def_id = current_dialog_base_def_id();
            let h_def = unsafe { GetDlgItem(hwnd_dlg, def_id as i32) };
            if h_def == 0 || unsafe { IsWindowEnabled(h_def) != 0 } {
                unsafe {
                    SendMessageW(hwnd_dlg, WM_COMMAND, def_id, h_def as LPARAM);
                }
            }
            if !is_open(hwnd_dlg) {
                break;
            }
            continue;
        }

        if unsafe { IsDialogMessageW(hwnd_dlg, &raw const msg) } != 0 {
            restore_default_button_visual_if_needed(hwnd_dlg);
            if !is_open(hwnd_dlg) {
                break;
            }
            continue;
        }

        unsafe {
            TranslateMessage(&raw const msg);
            DispatchMessageW(&raw const msg);
        }

        if !is_open(hwnd_dlg) {
            break;
        }
    }

    unsafe {
        EnableWindow(hwnd_parent, 1);
        if IsWindow(hwnd_dlg) != 0 {
            SetWindowLongPtrW(hwnd_dlg, GWLP_USERDATA, 0);
            DestroyWindow(hwnd_dlg);
        }
        if hfont != 0 {
            DeleteObject(hfont);
        }
        release_dialog_theme_brushes();
        if hwnd_parent != 0 {
            SetForegroundWindow(hwnd_parent);
        }
        if prev_focus != 0 && IsWindow(prev_focus) != 0 {
            SetFocus(prev_focus);
        } else if hwnd_parent != 0 {
            SetFocus(hwnd_parent);
        }
        if let Some(code) = quit_code {
            PostQuitMessage(code);
        }
    }
}

pub(super) fn handle_common_dialog_msg(
    hwnd: HWND,
    msg: UINT,
    wparam: WPARAM,
    lparam: LPARAM,
) -> Option<LRESULT> {
    match msg {
        DM_GETDEFID => {
            let def_id = current_dialog_active_def_id();
            Some((((DC_HASDEFID << 16) | (def_id & 0xFFFF)) as isize) as LRESULT)
        }
        DM_SETDEFID => {
            set_current_dialog_active_def_id(wparam & 0xFFFF);
            Some(1)
        }
        WM_ERASEBKGND => {
            let hbr = DIALOG_BG_BRUSH.with(Cell::get);
            let hdc = wparam as HDC;
            if hbr != 0 && hdc != 0 {
                let mut rc = RECT::default();
                if unsafe { GetClientRect(hwnd, &raw mut rc) } != 0 {
                    unsafe {
                        FillRect(hdc, &raw const rc, hbr);
                    }
                    return Some(1);
                }
            }
            None
        }
        WM_CTLCOLORSTATIC => {
            let hdc = wparam as HDC;
            if hdc != 0 {
                if is_edit_control(lparam as HWND) {
                    let hbr = DIALOG_EDIT_BRUSH.with(Cell::get);
                    if hbr != 0 {
                        let colors = current_pane_theme_colors();
                        unsafe {
                            SetBkColor(hdc, colors.active_bg);
                            SetTextColor(hdc, colors.active_fg);
                        }
                        return Some(hbr as LRESULT);
                    }
                } else {
                    let hbr = DIALOG_BG_BRUSH.with(Cell::get);
                    if hbr != 0 {
                        let colors = current_pane_theme_colors();
                        unsafe {
                            SetBkColor(hdc, colors.window_bg);
                            SetTextColor(hdc, colors.active_fg);
                        }
                        return Some(hbr as LRESULT);
                    }
                }
            }
            None
        }
        WM_CTLCOLORDLG | WM_CTLCOLORBTN => {
            let hbr = DIALOG_BG_BRUSH.with(Cell::get);
            let hdc = wparam as HDC;
            if hbr != 0 && hdc != 0 {
                let colors = current_pane_theme_colors();
                unsafe {
                    SetBkColor(hdc, colors.window_bg);
                    SetTextColor(hdc, colors.active_fg);
                }
                return Some(hbr as LRESULT);
            }
            None
        }
        WM_CTLCOLOREDIT => {
            let hbr = DIALOG_EDIT_BRUSH.with(Cell::get);
            let hdc = wparam as HDC;
            if hbr != 0 && hdc != 0 {
                let colors = current_pane_theme_colors();
                unsafe {
                    SetBkColor(hdc, colors.active_bg);
                    SetTextColor(hdc, colors.active_fg);
                }
                return Some(hbr as LRESULT);
            }
            None
        }
        WM_CLOSE => {
            close_dialog(hwnd);
            Some(0)
        }
        _ => None,
    }
}

pub(super) fn guard_wnd_proc<F>(
    hwnd: HWND,
    msg: UINT,
    wparam: WPARAM,
    lparam: LPARAM,
    f: F,
) -> LRESULT
where
    F: FnOnce() -> LRESULT,
{
    match catch_unwind(AssertUnwindSafe(f)) {
        Ok(res) => res,
        Err(_) => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

#[cfg(test)]
mod tests {
    use super::super::ffi::{RECT, WS_MAXIMIZEBOX, WS_OVERLAPPEDWINDOW, WS_THICKFRAME};
    use super::{calc_window_size, clamp_dialog_pos_to_work_area, scale_for_dpi};

    #[test]
    fn test_clamp_dialog_pos_to_work_area() {
        let work = RECT {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1040,
        };
        assert_eq!(
            clamp_dialog_pos_to_work_area(-50, -20, 400, 200, work),
            (0, 0)
        );
        assert_eq!(
            clamp_dialog_pos_to_work_area(1700, 950, 400, 200, work),
            (1520, 840)
        );
        assert_eq!(
            clamp_dialog_pos_to_work_area(500, 300, 400, 200, work),
            (500, 300)
        );
    }

    #[test]
    fn test_scale_for_dpi() {
        assert_eq!(scale_for_dpi(100, 96), 100);
        assert_eq!(scale_for_dpi(100, 144), 150);
        assert_eq!(scale_for_dpi(100, 192), 200);
        assert_eq!(scale_for_dpi(90, 144), 135);
    }

    #[test]
    fn test_calc_window_size_scales_with_dpi() {
        let style = WS_OVERLAPPEDWINDOW & !(WS_THICKFRAME | WS_MAXIMIZEBOX);
        let (w96, h96) = calc_window_size(420, 128, style, 96);
        let (w144, h144) =
            calc_window_size(scale_for_dpi(420, 144), scale_for_dpi(128, 144), style, 144);
        assert!(w96 >= 420);
        assert!(h96 > 128);
        assert!(w144 > w96);
        assert!(h144 > h96);
    }

    #[test]
    fn test_dialog_def_id_stack_nested_restore_and_active_override() {
        use super::{
            IDCANCEL, IDOK, current_dialog_active_def_id, current_dialog_base_def_id,
            push_dialog_def_id, set_current_dialog_active_def_id,
        };
        assert_eq!(current_dialog_base_def_id(), IDOK);
        {
            let _g1 = push_dialog_def_id(IDCANCEL);
            assert_eq!(current_dialog_base_def_id(), IDCANCEL);
            assert_eq!(current_dialog_active_def_id(), IDCANCEL);
            {
                let _g2 = push_dialog_def_id(1003);
                assert_eq!(current_dialog_base_def_id(), 1003);
                assert_eq!(current_dialog_active_def_id(), 1003);
                // DM_SETDEFID 相当で active_id のみ変化しても base_id は維持される
                set_current_dialog_active_def_id(IDCANCEL);
                assert_eq!(current_dialog_active_def_id(), IDCANCEL);
                assert_eq!(current_dialog_base_def_id(), 1003);
            }
            // ネスト閉鎖後は外側の既定 ID へ復元される
            assert_eq!(current_dialog_base_def_id(), IDCANCEL);
            assert_eq!(current_dialog_active_def_id(), IDCANCEL);
        }
        assert_eq!(current_dialog_base_def_id(), IDOK);
    }
}
