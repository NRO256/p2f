use std::cell::RefCell;

use super::super::controls::apply_font_to_controls;
use super::super::ffi::*;
use super::super::helpers::{get_window_text, set_window_text};
use super::{
    DialogChildSpec, attach_dialog_edit_subclass, close_dialog, create_dialog_child,
    create_modal_dialog_window, guard_wnd_proc, handle_common_dialog_msg, push_dialog_def_id,
    run_modal_message_loop,
};

const ID_CLEAR_FILTER: usize = 1004;
const IDC_FILTER_EDIT: usize = 102;
const TIMER_FILTER_DEBOUNCE: usize = 2;
const FILTER_DEBOUNCE_MS: UINT = 120;

fn apply_filter_change_now(hwnd: HWND) {
    unsafe {
        KillTimer(hwnd, TIMER_FILTER_DEBOUNCE);
    }
    if let Some(mut state) = FILTER_STATE.with(|s| s.borrow_mut().take()) {
        let query = get_window_text(state.hwnd_edit);
        let matched = (state.on_change)(&query);
        let label = format_filter_label(matched, state.total_count);
        set_window_text(state.hwnd_label, &label);
        if state.last_matched != matched {
            state.last_matched = matched;
            let notice = if matched == 0 {
                "絞り込み結果: 一致する項目はありません".to_string()
            } else {
                format!("絞り込み結果: {} 件中 {matched} 件一致", state.total_count)
            };
            super::super::a11y::notify_screen_reader(hwnd, &notice);
        }
        FILTER_STATE.with(|s| *s.borrow_mut() = Some(state));
    }
}

struct FilterDialogState {
    hwnd_label: HWND,
    hwnd_edit: HWND,
    total_count: usize,
    last_matched: usize,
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
    let _def_id_guard = push_dialog_def_id(IDOK);

    let (hwnd_dlg, hinst, hfont, dpi, prev_focus) = create_modal_dialog_window(
        hwnd_parent,
        "P2F_FilterDialogClass",
        filter_wnd_proc,
        "フォルダ内検索・絞り込み",
        480,
        134,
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
            w: 448,
            h: 24,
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
            y: 44,
            w: 448,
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
            x: 174,
            y: 88,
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
            x: 274,
            y: 88,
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
            x: 374,
            y: 88,
            w: 90,
            h: 30,
            id: IDCANCEL,
        },
    );

    apply_font_to_controls(&[h_label, h_edit, h_ok, h_clear, h_cancel], hfont);
    attach_dialog_edit_subclass(hwnd_dlg, h_edit, false);

    unsafe {
        SendMessageW(h_edit, EM_SETSEL, 0, -1);
    }

    FILTER_STATE.with(|s| {
        *s.borrow_mut() = Some(FilterDialogState {
            hwnd_label: h_label,
            hwnd_edit: h_edit,
            total_count,
            last_matched: initial_matched,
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
        if let Some(res) = handle_common_dialog_msg(hwnd, msg, wparam, lparam) {
            return res;
        }

        match msg {
            WM_TIMER => {
                if wparam == TIMER_FILTER_DEBOUNCE {
                    apply_filter_change_now(hwnd);
                    return 0;
                }
                unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
            }
            WM_DESTROY => {
                unsafe {
                    KillTimer(hwnd, TIMER_FILTER_DEBOUNCE);
                }
                0
            }
            WM_COMMAND => {
                let id = wparam & 0xFFFF;
                let code = (wparam >> 16) & 0xFFFF;
                if id == IDC_FILTER_EDIT && code == EN_CHANGE {
                    unsafe {
                        SetTimer(
                            hwnd,
                            TIMER_FILTER_DEBOUNCE,
                            FILTER_DEBOUNCE_MS,
                            std::ptr::null_mut(),
                        );
                    }
                    return 0;
                }
                if id == IDOK {
                    unsafe {
                        KillTimer(hwnd, TIMER_FILTER_DEBOUNCE);
                    }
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
                    unsafe {
                        KillTimer(hwnd, TIMER_FILTER_DEBOUNCE);
                    }
                    FILTER_RESULT.with(|r| *r.borrow_mut() = Some(String::new()));
                    close_dialog(hwnd);
                    0
                } else if id == IDCANCEL {
                    unsafe {
                        KillTimer(hwnd, TIMER_FILTER_DEBOUNCE);
                    }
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
