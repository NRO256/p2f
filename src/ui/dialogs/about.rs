use super::super::controls::apply_font_to_controls;
use super::super::ffi::*;
use super::{
    DialogChildSpec, attach_dialog_edit_subclass, close_dialog, create_dialog_child,
    create_modal_dialog_window, guard_wnd_proc, handle_common_dialog_msg, push_dialog_def_id,
    run_modal_message_loop,
};

const IDC_ABOUT_INFO: usize = 200;

fn build_about_info_text() -> String {
    let version = env!("CARGO_PKG_VERSION");
    let authors = env!("CARGO_PKG_AUTHORS");
    format!(
        "ソフトウェア名: P2F (2-Pane Filer)\r\n\
         作成者: {authors}\r\n\
         バージョン: v{version}\r\n\
         ライセンス: MIT License"
    )
}

pub(crate) fn show_about_dialog(hwnd_parent: HWND) {
    let _def_id_guard = push_dialog_def_id(IDOK);

    let Some((hwnd_dlg, hinst, hfont, dpi, prev_focus)) = create_modal_dialog_window(
        hwnd_parent,
        "P2F_AboutDialogClass",
        about_wnd_proc,
        "バージョン情報",
        400,
        188,
    ) else {
        return;
    };

    let info_text = build_about_info_text();

    let h_label = create_dialog_child(
        hwnd_dlg,
        hinst,
        dpi,
        &DialogChildSpec {
            class_name: "Static",
            text: "バージョン情報:",
            style: WS_CHILD | WS_VISIBLE | SS_NOPREFIX,
            x: 16,
            y: 14,
            w: 368,
            h: 22,
            id: 0,
        },
    );
    let h_info = create_dialog_child(
        hwnd_dlg,
        hinst,
        dpi,
        &DialogChildSpec {
            class_name: "Edit",
            text: &info_text,
            style: WS_CHILD | WS_VISIBLE | WS_TABSTOP | ES_MULTILINE | ES_READONLY | ES_AUTOHSCROLL,
            x: 16,
            y: 40,
            w: 368,
            h: 92,
            id: IDC_ABOUT_INFO,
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
            x: 294,
            y: 144,
            w: 90,
            h: 30,
            id: IDOK,
        },
    );

    apply_font_to_controls(&[h_label, h_info, h_ok], hfont);
    if h_info != 0 {
        attach_dialog_edit_subclass(hwnd_dlg, h_info, true);
        unsafe {
            SendMessageW(h_info, EM_SETSEL, 0, 0);
        }
    }

    run_modal_message_loop(hwnd_dlg, hwnd_parent, hfont, h_info, prev_focus);
}

unsafe extern "system" fn about_wnd_proc(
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
                if id == IDOK || id == IDCANCEL {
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

#[cfg(test)]
mod tests {
    use super::build_about_info_text;

    #[test]
    fn test_about_info_text() {
        let info = build_about_info_text();
        assert!(info.contains("ソフトウェア名: P2F (2-Pane Filer)"));
        assert!(info.contains("作成者: NRO / Antigravity"));
        assert!(info.contains(&format!("バージョン: v{}", env!("CARGO_PKG_VERSION"))));
        assert!(info.contains("ライセンス: MIT License"));
        assert!(!info.contains("ツインペイン・ファイルマネージャー"));
        assert!(!info.contains("http"));
        assert!(!info.contains("<a href"));
    }
}
