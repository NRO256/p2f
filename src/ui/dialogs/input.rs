use std::cell::RefCell;

use super::super::controls::apply_font_to_controls;
use super::super::ffi::*;
use super::super::helpers::get_window_text;
use super::{
    DialogChildSpec, attach_dialog_edit_subclass, close_dialog, create_dialog_child,
    create_modal_dialog_window, guard_wnd_proc, handle_common_dialog_msg, push_dialog_def_id,
    run_modal_message_loop,
};

thread_local! {
    static DIALOG_RESULT: RefCell<Option<String>> = const { RefCell::new(None) };
    static DIALOG_EDIT_HWND: RefCell<HWND> = const { RefCell::new(0) };
}

pub(crate) fn prompt_input(
    hwnd_parent: HWND,
    title: &str,
    label: &str,
    default_text: &str,
    select_name_only: bool,
) -> Option<String> {
    DIALOG_RESULT.with(|r| *r.borrow_mut() = None);
    DIALOG_EDIT_HWND.with(|e| *e.borrow_mut() = 0);
    let _def_id_guard = push_dialog_def_id(IDOK);

    let (hwnd_dlg, hinst, hfont, dpi, prev_focus) = create_modal_dialog_window(
        hwnd_parent,
        "P2F_PromptDialogClass",
        prompt_wnd_proc,
        title,
        420,
        128,
    )?;

    let h_label = create_dialog_child(
        hwnd_dlg,
        hinst,
        dpi,
        &DialogChildSpec {
            class_name: "Static",
            text: label,
            style: WS_CHILD | WS_VISIBLE,
            x: 16,
            y: 14,
            w: 388,
            h: 22,
            id: 0,
        },
    );
    let h_edit = create_dialog_child(
        hwnd_dlg,
        hinst,
        dpi,
        &DialogChildSpec {
            class_name: "Edit",
            text: default_text,
            style: WS_CHILD | WS_VISIBLE | WS_TABSTOP | WS_BORDER | ES_AUTOHSCROLL,
            x: 16,
            y: 42,
            w: 388,
            h: 28,
            id: 101,
        },
    );
    DIALOG_EDIT_HWND.with(|e| *e.borrow_mut() = h_edit);

    let h_ok = create_dialog_child(
        hwnd_dlg,
        hinst,
        dpi,
        &DialogChildSpec {
            class_name: "Button",
            text: "OK",
            style: WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_DEFPUSHBUTTON,
            x: 214,
            y: 84,
            w: 90,
            h: 30,
            id: IDOK,
        },
    );
    let h_cancel = create_dialog_child(
        hwnd_dlg,
        hinst,
        dpi,
        &DialogChildSpec {
            class_name: "Button",
            text: "キャンセル",
            style: WS_CHILD | WS_VISIBLE | WS_TABSTOP,
            x: 314,
            y: 84,
            w: 90,
            h: 30,
            id: IDCANCEL,
        },
    );

    apply_font_to_controls(&[h_label, h_edit, h_ok, h_cancel], hfont);
    attach_dialog_edit_subclass(hwnd_dlg, h_edit, false);

    // 選択範囲の設定（EM_SETSEL は UTF-16 コード単位の文字数を要求）
    let sel_end: LPARAM = if select_name_only && !default_text.is_empty() {
        let stem = match default_text.rfind('.') {
            Some(dot_idx) if dot_idx > 0 => &default_text[..dot_idx],
            _ => default_text,
        };
        stem.encode_utf16().count() as LPARAM
    } else {
        -1
    };
    unsafe {
        SendMessageW(h_edit, EM_SETSEL, 0, sel_end);
    }

    run_modal_message_loop(hwnd_dlg, hwnd_parent, hfont, h_edit, prev_focus);
    DIALOG_RESULT.with(|r| r.borrow_mut().take())
}

fn confirm_dialog(h_edit: HWND, hwnd_dlg: HWND) {
    let text = get_window_text(h_edit);
    let trimmed = text.trim();
    if !trimmed.is_empty() {
        DIALOG_RESULT.with(|r| *r.borrow_mut() = Some(trimmed.to_string()));
    }
    close_dialog(hwnd_dlg);
}

unsafe extern "system" fn prompt_wnd_proc(
    hwnd: HWND,
    msg: UINT,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    guard_wnd_proc(hwnd, msg, wparam, lparam, || {
        if let Some(res) = handle_common_dialog_msg(hwnd, msg, wparam, lparam) {
            return res;
        }

        match msg {
            WM_COMMAND => {
                let id = wparam & 0xFFFF;
                if id == IDOK {
                    let h_edit = DIALOG_EDIT_HWND.with(|e| *e.borrow());
                    confirm_dialog(h_edit, hwnd);
                    0
                } else if id == IDCANCEL {
                    close_dialog(hwnd);
                    0
                } else {
                    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
                }
            }
            _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
        }
    })
}
