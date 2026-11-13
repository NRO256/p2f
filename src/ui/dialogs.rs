use std::cell::RefCell;
use std::ptr::null_mut;

use super::controls::create_default_font;
use super::ffi::*;
use super::helpers::{from_wide_ptr, to_pcwstr};

thread_local! {
    static DIALOG_RESULT: RefCell<Option<String>> = const { RefCell::new(None) };
    static DIALOG_EDIT_HWND: RefCell<HWND> = const { RefCell::new(0) };
}

#[link(name = "user32")]
unsafe extern "system" {
    fn EnableWindow(hWnd: HWND, bEnable: BOOL) -> BOOL;
}

pub fn prompt_input(
    hwnd_parent: HWND,
    title: &str,
    label: &str,
    default_text: &str,
    select_name_only: bool,
) -> Option<String> {
    DIALOG_RESULT.with(|r| *r.borrow_mut() = None);
    DIALOG_EDIT_HWND.with(|e| *e.borrow_mut() = 0);

    let hinst = unsafe { GetModuleHandleW(null_mut()) };
    let class_name = to_pcwstr("P2F_PromptDialogClass");

    let wnd_class = WNDCLASSEXW {
        cbSize: std::mem::size_of::<WNDCLASSEXW>() as UINT,
        style: 0,
        lpfnWndProc: Some(prompt_wnd_proc),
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
    unsafe {
        RegisterClassExW(&raw const wnd_class);
    }

    let title_w = to_pcwstr(title);
    let dlg_w = 420;
    let dlg_h = 160;

    // 親ウィンドウ中央に配置（スクリーン座標）
    let prev_focus = unsafe { GetFocus() };
    let mut parent_rect = RECT::default();
    let has_parent_rect = unsafe { GetWindowRect(hwnd_parent, &mut parent_rect) != 0 };
    let (px, py) = if has_parent_rect {
        let pw = parent_rect.right - parent_rect.left;
        let ph = parent_rect.bottom - parent_rect.top;
        (parent_rect.left + (pw - dlg_w) / 2, parent_rect.top + (ph - dlg_h) / 2)
    } else {
        (CW_USEDEFAULT, CW_USEDEFAULT)
    };

    let hwnd_dlg = unsafe {
        CreateWindowExW(
            0,
            class_name.as_ptr(),
            title_w.as_ptr(),
            WS_OVERLAPPEDWINDOW & !(0x0004_0000 | 0x0001_0000), // WS_THICKFRAME と WS_MAXIMIZEBOX を除外（固定サイズ）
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

    // コントロール作成
    let hfont = create_default_font(hwnd_dlg);
    let label_w = to_pcwstr(label);
    let static_class = to_pcwstr("Static");
    let edit_class = to_pcwstr("Edit");
    let button_class = to_pcwstr("Button");

    let h_label = unsafe {
        CreateWindowExW(
            0,
            static_class.as_ptr(),
            label_w.as_ptr(),
            WS_CHILD | WS_VISIBLE,
            20,
            15,
            360,
            20,
            hwnd_dlg,
            0,
            hinst,
            null_mut(),
        )
    };

    let def_text_w = to_pcwstr(default_text);
    let h_edit = unsafe {
        CreateWindowExW(
            0,
            edit_class.as_ptr(),
            def_text_w.as_ptr(),
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | WS_BORDER | ES_AUTOHSCROLL,
            20,
            40,
            360,
            26,
            hwnd_dlg,
            101,
            hinst,
            null_mut(),
        )
    };
    DIALOG_EDIT_HWND.with(|e| *e.borrow_mut() = h_edit);

    let ok_text_w = to_pcwstr("OK");
    let cancel_text_w = to_pcwstr("キャンセル");

    let h_ok = unsafe {
        CreateWindowExW(
            0,
            button_class.as_ptr(),
            ok_text_w.as_ptr(),
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | 0x0001, // BS_DEFPUSHBUTTON
            180,
            80,
            90,
            28,
            hwnd_dlg,
            1, // IDOK
            hinst,
            null_mut(),
        )
    };

    let h_cancel = unsafe {
        CreateWindowExW(
            0,
            button_class.as_ptr(),
            cancel_text_w.as_ptr(),
            WS_CHILD | WS_VISIBLE | WS_TABSTOP,
            290,
            80,
            90,
            28,
            hwnd_dlg,
            2, // IDCANCEL
            hinst,
            null_mut(),
        )
    };

    for &ctl in &[h_label, h_edit, h_ok, h_cancel] {
        if ctl != 0 {
            unsafe {
                SendMessageW(ctl, WM_SETFONT, hfont as WPARAM, 1);
            }
        }
    }

    // 選択範囲の設定（EM_SETSEL は UTF-16 コード単位の文字数を要求）
    if select_name_only && !default_text.is_empty() {
        let name_utf16_len = if let Some(dot_idx) = default_text.rfind('.')
            && dot_idx > 0
        {
            default_text[..dot_idx].encode_utf16().count()
        } else {
            default_text.encode_utf16().count()
        };
        // EM_SETSEL: wParam = start, lParam = end
        unsafe {
            SendMessageW(h_edit, 0x00B1, 0, name_utf16_len as LPARAM);
        }
    } else {
        unsafe {
            SendMessageW(h_edit, 0x00B1, 0, -1);
        }
    }

    // モーダル化
    unsafe {
        EnableWindow(hwnd_parent, 0);
        ShowWindow(hwnd_dlg, SW_SHOW);
        UpdateWindow(hwnd_dlg);
        SetFocus(h_edit);
    }

    // ダイアログ専用メッセージループ
    let mut msg = MSG {
        hwnd: 0,
        message: 0,
        wParam: 0,
        lParam: 0,
        time: 0,
        pt: POINT::default(),
    };

    while unsafe { GetMessageW(&mut msg, 0, 0, 0) } > 0 {
        if msg.message == WM_KEYDOWN {
            if msg.wParam == VK_RETURN {
                confirm_dialog(h_edit, hwnd_dlg);
                break;
            } else if msg.wParam == VK_ESCAPE {
                unsafe {
                    DestroyWindow(hwnd_dlg);
                }
                break;
            }
        }

        unsafe {
            TranslateMessage(&raw const msg);
            DispatchMessageW(&raw const msg);
        }

        // ダイアログが破棄されたらループ終了
        if !is_window_valid(hwnd_dlg) {
            break;
        }
    }

    unsafe {
        if hfont != 0 {
            DeleteObject(hfont);
        }
        EnableWindow(hwnd_parent, 1);
        if prev_focus != 0 && is_window_valid(prev_focus) {
            SetFocus(prev_focus);
        } else {
            SetFocus(hwnd_parent);
        }
    }

    DIALOG_RESULT.with(|r| r.borrow_mut().take())
}

fn confirm_dialog(h_edit: HWND, hwnd_dlg: HWND) {
    let len = unsafe { GetWindowTextLengthW(h_edit) };
    if len > 0 {
        let mut buf: Vec<u16> = vec![0; (len + 1) as usize];
        unsafe {
            GetWindowTextW(h_edit, buf.as_mut_ptr(), len + 1);
        }
        let text = unsafe { from_wide_ptr(buf.as_ptr()) };
        let trimmed = text.trim();
        if !trimmed.is_empty() {
            DIALOG_RESULT.with(|r| *r.borrow_mut() = Some(trimmed.to_string()));
        }
    }
    unsafe {
        DestroyWindow(hwnd_dlg);
    }
}

fn is_window_valid(hwnd: HWND) -> bool {
    #[link(name = "user32")]
    unsafe extern "system" {
        fn IsWindow(hWnd: HWND) -> BOOL;
    }
    unsafe { IsWindow(hwnd) != 0 }
}

unsafe extern "system" fn prompt_wnd_proc(
    hwnd: HWND,
    msg: UINT,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_COMMAND => {
            let id = wparam & 0xFFFF;
            if id == 1 {
                // IDOK
                let h_edit = DIALOG_EDIT_HWND.with(|e| *e.borrow());
                confirm_dialog(h_edit, hwnd);
                0
            } else if id == 2 {
                // IDCANCEL
                unsafe {
                    DestroyWindow(hwnd);
                }
                0
            } else {
                unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
            }
        }
        WM_CLOSE => {
            unsafe {
                DestroyWindow(hwnd);
            }
            0
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}
