use std::cell::RefCell;
use std::path::Path;

use crate::fs::{ConflictAction, format_file_brief};

use super::super::controls::apply_font_to_controls;
use super::super::ffi::*;
use super::{
    DialogChildSpec, close_dialog, create_dialog_child, create_modal_dialog_window, guard_wnd_proc,
    handle_common_dialog_msg, push_dialog_def_id, run_modal_message_loop,
};

const ID_OVERWRITE: usize = 1001;
const ID_OVERWRITE_ALL: usize = 1002;
const ID_SKIP: usize = 1003;

thread_local! {
    static OVERWRITE_RESULT: RefCell<ConflictAction> = const { RefCell::new(ConflictAction::Cancel) };
}

pub(super) fn prompt_overwrite_confirm(
    hwnd_parent: HWND,
    src: &Path,
    dst: &Path,
    is_move: bool,
) -> ConflictAction {
    OVERWRITE_RESULT.with(|r| *r.borrow_mut() = ConflictAction::Cancel);
    let _def_id_guard = push_dialog_def_id(ID_SKIP);

    let Some((hwnd_dlg, hinst, hfont, dpi, prev_focus)) = create_modal_dialog_window(
        hwnd_parent,
        "P2F_OverwriteDialogClass",
        overwrite_wnd_proc,
        "ファイルの上書き確認",
        480,
        214,
    ) else {
        return ConflictAction::Cancel;
    };

    let op_label = if is_move { "移動" } else { "コピー" };
    let file_name = dst
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let src_info = format_file_brief(src);
    let dst_info = format_file_brief(dst);
    let msg = format!(
        "{op_label}先に同名のファイルが既に存在します。\n\n\
        ファイル名: {file_name}\n\
        {op_label}元: {src_info}\n\
        {op_label}先: {dst_info}\n\n\
        上書きしますか？"
    );

    let h_label = create_dialog_child(
        hwnd_dlg,
        hinst,
        dpi,
        &DialogChildSpec {
            class_name: "Static",
            text: &msg,
            style: WS_CHILD | WS_VISIBLE | SS_NOPREFIX,
            x: 16,
            y: 14,
            w: 448,
            h: 144,
            id: 0,
        },
    );
    let h_overwrite = create_dialog_child(
        hwnd_dlg,
        hinst,
        dpi,
        &DialogChildSpec {
            class_name: "Button",
            text: "上書き(&O)",
            style: WS_CHILD | WS_VISIBLE | WS_TABSTOP,
            x: 16,
            y: 170,
            w: 102,
            h: 30,
            id: ID_OVERWRITE,
        },
    );
    let h_overwrite_all = create_dialog_child(
        hwnd_dlg,
        hinst,
        dpi,
        &DialogChildSpec {
            class_name: "Button",
            text: "すべて上書き(&A)",
            style: WS_CHILD | WS_VISIBLE | WS_TABSTOP,
            x: 126,
            y: 170,
            w: 122,
            h: 30,
            id: ID_OVERWRITE_ALL,
        },
    );
    let h_skip = create_dialog_child(
        hwnd_dlg,
        hinst,
        dpi,
        &DialogChildSpec {
            class_name: "Button",
            text: "スキップ(&S)",
            style: WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_DEFPUSHBUTTON,
            x: 256,
            y: 170,
            w: 104,
            h: 30,
            id: ID_SKIP,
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
            x: 368,
            y: 170,
            w: 96,
            h: 30,
            id: IDCANCEL,
        },
    );

    apply_font_to_controls(
        &[h_label, h_overwrite, h_overwrite_all, h_skip, h_cancel],
        hfont,
    );

    run_modal_message_loop(hwnd_dlg, hwnd_parent, hfont, h_skip, prev_focus);
    OVERWRITE_RESULT.with(|r| *r.borrow())
}

unsafe extern "system" fn overwrite_wnd_proc(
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
                let action = match id {
                    ID_OVERWRITE => Some(ConflictAction::Overwrite),
                    ID_OVERWRITE_ALL => Some(ConflictAction::OverwriteAll),
                    ID_SKIP => Some(ConflictAction::Skip),
                    IDCANCEL => Some(ConflictAction::Cancel),
                    _ => None,
                };
                if let Some(act) = action {
                    OVERWRITE_RESULT.with(|r| *r.borrow_mut() = act);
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
