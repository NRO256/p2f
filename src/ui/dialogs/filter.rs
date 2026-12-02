use std::cell::RefCell;

use super::super::controls::apply_font_to_controls;
use super::super::ffi::*;
use super::super::helpers::{get_window_text, set_window_text};
use super::{
    DialogChildSpec, close_dialog, create_dialog_child, create_modal_dialog_window, guard_wnd_proc,
    handle_common_dialog_msg, run_modal_message_loop, set_dialog_def_id,
};

const ID_CLEAR_FILTER: usize = 1004;
const IDC_FILTER_EDIT: usize = 102;

struct FilterDialogState {
    hwnd_label: HWND,
    hwnd_edit: HWND,
    total_count: usize,
    on_change: Box<dyn FnMut(&str) -> usize>,
}

thread_local! {
    static FILTER_RESULT: RefCell<Option<String>> = const { RefCell::new(None) };
    static FILTER_STATE: RefCell<Option<FilterDialogState>> = const { RefCell::new(None) };
}

fn format_filter_label(matched: usize, total: usize) -> String {
    format!("絞り込みキーワード(&F)（一致: {matched} / {total} 件、空で解除）:")
}

pub(crate) fn prompt_filter_keyword(
    hwnd_parent: HWND,
    initial_query: Option<&str>,
    initial_matched: usize,
    total_count: usize,
    on_change: Box<dyn FnMut(&str) -> usize>,
) -> Option<String> {
    FILTER_RESULT.with(|r| *r.borrow_mut() = None);
    FILTER_STATE.with(|s| *s.borrow_mut() = None);
    set_dialog_def_id(IDOK);

    let (hwnd_dlg, hinst, hfont, dpi, prev_focus) = create_modal_dialog_window(
        hwnd_parent,
        "P2F_FilterDialogClass",
        filter_wnd_proc,
        "フォルダ内検索・絞り込み",
        440,
        132,
    )?;

    let initial_text = initial_query.unwrap_or("");
    let label_text = format_filter_label(initial_matched, total_count);

    let h_label = create_dialog_child(
        hwnd_dlg,
        hinst,
        dpi,
        &DialogChildSpec {
            class_name: "Static",
            text: &label_text,
            style: WS_CHILD | WS_VISIBLE,
            x: 16,
            y: 14,
            w: 408,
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
            text: initial_text,
            style: WS_CHILD | WS_VISIBLE | WS_TABSTOP | WS_BORDER | ES_AUTOHSCROLL,
            x: 16,
            y: 42,
            w: 408,
            h: 28,
            id: IDC_FILTER_EDIT,
        },
    );

    let h_ok = create_dialog_child(
        hwnd_dlg,
        hinst,
        dpi,
        &DialogChildSpec {
            class_name: "Button",
            text: "OK",
            style: WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_DEFPUSHBUTTON,
            x: 134,
            y: 86,
            w: 90,
            h: 30,
            id: IDOK,
        },
    );
    let h_clear = create_dialog_child(
        hwnd_dlg,
        hinst,
        dpi,
        &DialogChildSpec {
            class_name: "Button",
            text: "解除(&R)",
            style: WS_CHILD | WS_VISIBLE | WS_TABSTOP,
            x: 234,
            y: 86,
            w: 90,
            h: 30,
            id: ID_CLEAR_FILTER,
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
            x: 334,
            y: 86,
            w: 90,
            h: 30,
            id: IDCANCEL,
        },
    );

    apply_font_to_controls(&[h_label, h_edit, h_ok, h_clear, h_cancel], hfont);

    unsafe {
        SendMessageW(h_edit, EM_SETSEL, 0, -1);
    }

    FILTER_STATE.with(|s| {
        *s.borrow_mut() = Some(FilterDialogState {
            hwnd_label: h_label,
            hwnd_edit: h_edit,
            total_count,
            on_change,
        });
    });

    run_modal_message_loop(hwnd_dlg, hwnd_parent, hfont, h_edit, prev_focus);
    FILTER_STATE.with(|s| *s.borrow_mut() = None);
    FILTER_RESULT.with(|r| r.borrow_mut().take())
}

unsafe extern "system" fn filter_wnd_proc(
    hwnd: HWND,
    msg: UINT,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    guard_wnd_proc(hwnd, msg, wparam, lparam, || {
        if let Some(res) = handle_common_dialog_msg(hwnd, msg, wparam) {
            return res;
        }

        match msg {
            WM_COMMAND => {
                let id = wparam & 0xFFFF;
                let code = (wparam >> 16) & 0xFFFF;
                if id == IDC_FILTER_EDIT && code == EN_CHANGE {
                    if let Some(mut state) = FILTER_STATE.with(|s| s.borrow_mut().take()) {
                        let query = get_window_text(state.hwnd_edit);
                        let matched = (state.on_change)(&query);
                        let label = format_filter_label(matched, state.total_count);
                        set_window_text(state.hwnd_label, &label);
                        FILTER_STATE.with(|s| *s.borrow_mut() = Some(state));
                    }
                    return 0;
                }
                if id == IDOK {
                    let query = FILTER_STATE
                        .with(|s| {
                            s.borrow()
                                .as_ref()
                                .map(|st| get_window_text(st.hwnd_edit).trim().to_string())
                        })
                        .unwrap_or_default();
                    FILTER_RESULT.with(|r| *r.borrow_mut() = Some(query));
                    close_dialog(hwnd);
                    0
                } else if id == ID_CLEAR_FILTER {
                    FILTER_RESULT.with(|r| *r.borrow_mut() = Some(String::new()));
                    close_dialog(hwnd);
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
