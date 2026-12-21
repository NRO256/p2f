mod about;
mod filter;
mod hash;
mod input;
mod overwrite;
mod progress;
mod wait;

use std::cell::RefCell;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::ptr::null_mut;

use super::controls::create_default_font;
use super::ffi::*;
use super::helpers::{get_window_dpi, to_pcwstr};

pub(crate) use about::show_about_dialog;
pub(crate) use filter::prompt_filter_keyword;
pub(crate) use hash::{HashDisplayEntry, show_hash_dialog};
pub(crate) use input::prompt_input;
pub(crate) use progress::{ProgressReporter, run_with_progress_dialog};
pub(crate) use wait::run_cancellable_wait_dialog;

thread_local! {
    static DIALOG_DEF_ID: RefCell<usize> = const { RefCell::new(IDOK) };
}

pub(super) fn set_dialog_def_id(id: usize) {
    DIALOG_DEF_ID.with(|d| *d.borrow_mut() = id);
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
    unsafe {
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
    }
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

    let wnd_class = WNDCLASSEXW {
        lpfnWndProc: Some(wnd_proc),
        hInstance: hinst,
        hCursor: unsafe { LoadCursorW(0, IDC_ARROW as *const u16) },
        hbrBackground: (COLOR_BTNFACE + 1) as HBRUSH,
        lpszClassName: class_name.as_ptr(),
        ..Default::default()
    };
    unsafe {
        RegisterClassExW(&raw const wnd_class);
    }

    let dpi = get_window_dpi(hwnd_parent);
    let style = WS_OVERLAPPEDWINDOW & !(WS_THICKFRAME | WS_MAXIMIZEBOX);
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

pub(super) fn run_modal_message_loop(
    hwnd_dlg: HWND,
    hwnd_parent: HWND,
    hfont: HFONT,
    initial_focus: HWND,
    prev_focus: HWND,
) {
    unsafe {
        SetWindowLongPtrW(hwnd_dlg, GWLP_USERDATA, 0);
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

        if unsafe { IsDialogMessageW(hwnd_dlg, &raw const msg) } != 0 {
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

pub(super) fn handle_common_dialog_msg(hwnd: HWND, msg: UINT, wparam: WPARAM) -> Option<LRESULT> {
    match msg {
        DM_GETDEFID => {
            let def_id = DIALOG_DEF_ID.with(|d| *d.borrow());
            Some((((DC_HASDEFID << 16) | (def_id & 0xFFFF)) as isize) as LRESULT)
        }
        DM_SETDEFID => {
            DIALOG_DEF_ID.with(|d| *d.borrow_mut() = wparam & 0xFFFF);
            Some(1)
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
}
