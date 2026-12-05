use super::super::controls::apply_font_to_controls;
use super::super::ffi::*;
use super::super::helpers::{show_error_dialog, to_pcwstr};
use super::{
    DialogChildSpec, close_dialog, create_dialog_child, create_modal_dialog_window, guard_wnd_proc,
    handle_common_dialog_msg, run_modal_message_loop, set_dialog_def_id,
};

const IDC_ABOUT_INFO: usize = 200;
const IDC_ABOUT_LINK: usize = 201;
pub(crate) const ABOUT_DOWNLOAD_URL: &str = "https://github.com/NRO256/p2f/releases";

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

fn build_about_link_markup() -> String {
    format!("ダウンロード先: <a href=\"{ABOUT_DOWNLOAD_URL}\">{ABOUT_DOWNLOAD_URL}</a>")
}

fn open_download_url(hwnd: HWND) {
    let op_w = to_pcwstr("open");
    let url_w = to_pcwstr(ABOUT_DOWNLOAD_URL);
    let ret = unsafe {
        ShellExecuteW(
            hwnd,
            op_w.as_ptr(),
            url_w.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            SW_SHOWNORMAL,
        )
    };
    if ret <= 32 {
        show_error_dialog(
            "ダウンロード先を開けませんでした",
            &format!("ブラウザで URL を開けませんでした (コード: {ret})。\n{ABOUT_DOWNLOAD_URL}"),
        );
    }
}

pub(crate) fn show_about_dialog(hwnd_parent: HWND) {
    set_dialog_def_id(IDOK);

    let Some((hwnd_dlg, hinst, hfont, dpi, prev_focus)) = create_modal_dialog_window(
        hwnd_parent,
        "P2F_AboutDialogClass",
        about_wnd_proc,
        "バージョン情報",
        440,
        196,
    ) else {
        return;
    };

    let info_text = build_about_info_text();
    let link_markup = build_about_link_markup();

    let h_info = create_dialog_child(
        hwnd_dlg,
        hinst,
        dpi,
        &DialogChildSpec {
            class_name: "Edit",
            text: &info_text,
            style: WS_CHILD | WS_VISIBLE | WS_TABSTOP | ES_MULTILINE | ES_READONLY | ES_AUTOHSCROLL,
            x: 16,
            y: 14,
            w: 408,
            h: 96,
            id: IDC_ABOUT_INFO,
        },
    );
    let h_link = create_dialog_child(
        hwnd_dlg,
        hinst,
        dpi,
        &DialogChildSpec {
            class_name: "SysLink",
            text: &link_markup,
            style: WS_CHILD | WS_VISIBLE | WS_TABSTOP,
            x: 16,
            y: 118,
            w: 408,
            h: 24,
            id: IDC_ABOUT_LINK,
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
            x: 334,
            y: 152,
            w: 90,
            h: 30,
            id: IDOK,
        },
    );

    apply_font_to_controls(&[h_info, h_link, h_ok], hfont);
    if h_info != 0 {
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
        if let Some(res) = handle_common_dialog_msg(hwnd, msg, wparam) {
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
            WM_NOTIFY => {
                if lparam != 0 {
                    let nmhdr = unsafe { &*(lparam as *const NMHDR) };
                    if nmhdr.idFrom == IDC_ABOUT_LINK
                        && (nmhdr.code == NM_CLICK || nmhdr.code == NM_RETURN)
                    {
                        open_download_url(hwnd);
                        return 0;
                    }
                }
                unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
            }
            _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
        }
    })
}

#[cfg(test)]
mod tests {
    use super::{ABOUT_DOWNLOAD_URL, build_about_info_text, build_about_link_markup};

    #[test]
    fn test_about_info_text_and_link_markup() {
        let info = build_about_info_text();
        assert!(info.contains("ソフトウェア名: P2F (2-Pane Filer)"));
        assert!(info.contains("作成者: NRO / Antigravity"));
        assert!(info.contains(&format!("バージョン: v{}", env!("CARGO_PKG_VERSION"))));
        assert!(info.contains("ライセンス: MIT License"));
        assert!(!info.contains("ツインペイン・ファイルマネージャー"));

        let link = build_about_link_markup();
        assert!(link.contains(&format!(
            "<a href=\"{ABOUT_DOWNLOAD_URL}\">{ABOUT_DOWNLOAD_URL}</a>"
        )));
    }
}
