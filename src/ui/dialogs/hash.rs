use std::cell::{Cell, RefCell};

use crate::fs::{
    FileHashes, HashVerificationResult, format_size, verify_multi_file_hashes,
    verify_single_file_hash,
};

use super::super::a11y::notify_screen_reader;
use super::super::controls::apply_font_to_controls;
use super::super::ffi::*;
use super::super::helpers::{
    copy_text_to_clipboard, get_window_text, play_completion_sound, set_window_text,
    show_error_dialog,
};
use super::{
    DialogChildSpec, close_dialog, create_dialog_child, create_modal_dialog_window, guard_wnd_proc,
    handle_common_dialog_msg, run_modal_message_loop, set_dialog_def_id,
};

const IDC_HASH_RESULT: usize = 301;
const IDC_HASH_VERIFY_EDIT: usize = 302;
const IDC_HASH_VERIFY_STATUS: usize = 303;
const IDC_HASH_FEEDBACK: usize = 304;
const IDC_HASH_COPY_SHA256: usize = 305;
const IDC_HASH_COPY_ALL: usize = 306;

const EDIT_MAX_TEXT_LIMIT: WPARAM = 0x7FFF_FFFE;

pub(crate) struct HashDisplayEntry {
    pub name: String,
    pub display_path: String,
    pub hashes: FileHashes,
}

struct HashDialogState {
    hwnd_verify_edit: HWND,
    hwnd_verify_status: HWND,
    hwnd_feedback: HWND,
    entries: Vec<(String, FileHashes)>,
    report_text: String,
    sha256_copy_text: String,
    last_verification: HashVerificationResult,
}

thread_local! {
    static HASH_DLG_STATE: RefCell<Option<HashDialogState>> = const { RefCell::new(None) };
    static HASH_DLG_HWND: Cell<HWND> = const { Cell::new(0) };
    static HASH_RESULT_OLD_PROC: Cell<isize> = const { Cell::new(0) };
    static HASH_VERIFY_OLD_PROC: Cell<isize> = const { Cell::new(0) };
    static HASH_VERIFY_STATUS_OLD_PROC: Cell<isize> = const { Cell::new(0) };
}

fn format_hash_report(entries: &[HashDisplayEntry], skipped_dirs: usize) -> String {
    let mut out = String::with_capacity(entries.len() * 380);
    if entries.len() == 1 {
        let e = &entries[0];
        let size_str = format_size(e.hashes.bytes);
        out.push_str(&format!(
            "ファイル名: {}\r\n\
             パス: {}\r\n\
             サイズ: {size_str} ({} バイト)\r\n\
             \r\n\
             SHA-256: {}\r\n\
             SHA-512: {}\r\n\
             SHA-1:   {}\r\n\
             MD5:     {}",
            e.name,
            e.display_path,
            e.hashes.bytes,
            e.hashes.sha256,
            e.hashes.sha512,
            e.hashes.sha1,
            e.hashes.md5
        ));
    } else {
        out.push_str(&format!("対象ファイル数: {} 件\r\n", entries.len()));
        for (idx, e) in entries.iter().enumerate() {
            if idx > 0 {
                out.push_str("\r\n");
            }
            let size_str = format_size(e.hashes.bytes);
            out.push_str(&format!(
                "\r\n[{}] {} ({size_str} / {} バイト)\r\n\
                 パス: {}\r\n\
                 SHA-256: {}\r\n\
                 SHA-512: {}\r\n\
                 SHA-1:   {}\r\n\
                 MD5:     {}",
                idx + 1,
                e.name,
                e.hashes.bytes,
                e.display_path,
                e.hashes.sha256,
                e.hashes.sha512,
                e.hashes.sha1,
                e.hashes.md5
            ));
        }
    }

    if skipped_dirs > 0 {
        out.push_str(&format!(
            "\r\n\r\n※ 選択に含まれていた {skipped_dirs} 件のフォルダは計算対象外です。"
        ));
    }
    out
}

fn format_sha256_copy_text(entries: &[HashDisplayEntry]) -> String {
    if entries.len() == 1 {
        return entries[0].hashes.sha256.clone();
    }
    let mut out = String::with_capacity(entries.len() * 96);
    for (idx, e) in entries.iter().enumerate() {
        if idx > 0 {
            out.push_str("\r\n");
        }
        out.push_str(&e.hashes.sha256);
        out.push_str("  ");
        out.push_str(&e.name);
    }
    out
}

fn format_verification_status(result: &HashVerificationResult) -> String {
    match result {
        HashVerificationResult::Empty => {
            "未入力（期待するハッシュ値を貼り付けて照合できます）".to_string()
        }
        HashVerificationResult::Matched {
            algorithm,
            target_name: None,
        } => {
            format!(
                "[一致] {} が一致しました（改ざんは検出されませんでした）",
                algorithm.display_name()
            )
        }
        HashVerificationResult::Matched {
            algorithm,
            target_name: Some(name),
        } => {
            format!(
                "[一致] 「{name}」の {} が一致しました（改ざんは検出されませんでした）",
                algorithm.display_name()
            )
        }
        HashVerificationResult::Mismatch {
            invalid_format: false,
        } => "[不一致] ハッシュ値が一致しません（改ざんまたは別ファイルの可能性があります）"
            .to_string(),
        HashVerificationResult::Mismatch {
            invalid_format: true,
        } => "[形式不一致] 有効なハッシュ値（MD5 / SHA-1 / SHA-256 / SHA-512）ではありません"
            .to_string(),
    }
}

fn verify_entries(entries: &[(String, FileHashes)], expected_raw: &str) -> HashVerificationResult {
    if entries.len() == 1 {
        verify_single_file_hash(&entries[0].1, expected_raw)
    } else {
        verify_multi_file_hashes(entries, expected_raw)
    }
}

fn handle_readonly_multiline_edit_msg(
    hwnd: HWND,
    msg: UINT,
    wparam: WPARAM,
    lparam: LPARAM,
    old: isize,
) -> LRESULT {
    if msg == WM_KEYDOWN && wparam == VK_TAB {
        let hwnd_dlg = HASH_DLG_HWND.with(Cell::get);
        if hwnd_dlg != 0 {
            let shift = unsafe { GetKeyState(VK_SHIFT) < 0 };
            let next = unsafe { GetNextDlgTabItem(hwnd_dlg, hwnd, i32::from(shift)) };
            if next != 0 {
                unsafe {
                    SetFocus(next);
                }
                return 0;
            }
        }
    } else if msg == WM_KEYDOWN && wparam == VK_A && unsafe { GetKeyState(VK_CONTROL) < 0 } {
        unsafe {
            SendMessageW(hwnd, EM_SETSEL, 0, -1);
        }
        return 0;
    } else if msg == WM_CHAR && (wparam == 0x09 || wparam == 0x01) {
        return 0;
    }
    if old != 0 {
        unsafe { CallWindowProcW(old, hwnd, msg, wparam, lparam) }
    } else {
        unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
    }
}

unsafe extern "system" fn hash_result_edit_proc(
    hwnd: HWND,
    msg: UINT,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    guard_wnd_proc(hwnd, msg, wparam, lparam, || {
        let old = HASH_RESULT_OLD_PROC.with(Cell::get);
        handle_readonly_multiline_edit_msg(hwnd, msg, wparam, lparam, old)
    })
}

unsafe extern "system" fn hash_verify_status_edit_proc(
    hwnd: HWND,
    msg: UINT,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    guard_wnd_proc(hwnd, msg, wparam, lparam, || {
        let old = HASH_VERIFY_STATUS_OLD_PROC.with(Cell::get);
        handle_readonly_multiline_edit_msg(hwnd, msg, wparam, lparam, old)
    })
}

unsafe extern "system" fn hash_verify_edit_proc(
    hwnd: HWND,
    msg: UINT,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    guard_wnd_proc(hwnd, msg, wparam, lparam, || {
        if msg == WM_KEYDOWN && wparam == VK_A && unsafe { GetKeyState(VK_CONTROL) < 0 } {
            unsafe {
                SendMessageW(hwnd, EM_SETSEL, 0, -1);
            }
            return 0;
        } else if msg == WM_CHAR && wparam == 0x01 {
            return 0;
        }
        let old = HASH_VERIFY_OLD_PROC.with(Cell::get);
        if old != 0 {
            unsafe { CallWindowProcW(old, hwnd, msg, wparam, lparam) }
        } else {
            unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
        }
    })
}

pub(crate) fn show_hash_dialog(
    hwnd_parent: HWND,
    entries: &[HashDisplayEntry],
    skipped_dirs: usize,
) {
    if entries.is_empty() {
        return;
    }

    set_dialog_def_id(IDOK);
    HASH_DLG_STATE.with(|s| *s.borrow_mut() = None);

    let title = if entries.len() == 1 {
        format!("ハッシュ値の表示・改ざん検証 - {}", entries[0].name)
    } else {
        format!("ハッシュ値の表示・改ざん検証（{} 件）", entries.len())
    };

    let Some((hwnd_dlg, hinst, hfont, dpi, prev_focus)) = create_modal_dialog_window(
        hwnd_parent,
        "P2F_HashDialogClass",
        hash_wnd_proc,
        &title,
        620,
        470,
    ) else {
        return;
    };

    let report_text = format_hash_report(entries, skipped_dirs);
    let sha256_copy_text = format_sha256_copy_text(entries);
    let initial_verify_text = format_verification_status(&HashVerificationResult::Empty);
    let sha256_btn_label = if entries.len() == 1 {
        "SHA-256をコピー(&S)"
    } else {
        "SHA256一覧をコピー(&S)"
    };

    let h_result_label = create_dialog_child(
        hwnd_dlg,
        hinst,
        dpi,
        &DialogChildSpec {
            class_name: "Static",
            text: "計算結果(&R):",
            style: WS_CHILD | WS_VISIBLE,
            x: 16,
            y: 14,
            w: 588,
            h: 22,
            id: 0,
        },
    );
    let h_result = create_dialog_child(
        hwnd_dlg,
        hinst,
        dpi,
        &DialogChildSpec {
            class_name: "Edit",
            text: "",
            style: WS_CHILD
                | WS_VISIBLE
                | WS_TABSTOP
                | WS_BORDER
                | WS_VSCROLL
                | ES_MULTILINE
                | ES_READONLY
                | ES_AUTOVSCROLL
                | ES_AUTOHSCROLL,
            x: 16,
            y: 38,
            w: 588,
            h: 206,
            id: IDC_HASH_RESULT,
        },
    );
    let h_verify_label = create_dialog_child(
        hwnd_dlg,
        hinst,
        dpi,
        &DialogChildSpec {
            class_name: "Static",
            text: "改ざん検証 - 期待するハッシュ値(&V):",
            style: WS_CHILD | WS_VISIBLE,
            x: 16,
            y: 256,
            w: 588,
            h: 22,
            id: 0,
        },
    );
    let h_verify_edit = create_dialog_child(
        hwnd_dlg,
        hinst,
        dpi,
        &DialogChildSpec {
            class_name: "Edit",
            text: "",
            style: WS_CHILD | WS_VISIBLE | WS_TABSTOP | WS_BORDER | ES_AUTOHSCROLL,
            x: 16,
            y: 280,
            w: 588,
            h: 28,
            id: IDC_HASH_VERIFY_EDIT,
        },
    );
    let h_verify_status_label = create_dialog_child(
        hwnd_dlg,
        hinst,
        dpi,
        &DialogChildSpec {
            class_name: "Static",
            text: "検証結果(&T):",
            style: WS_CHILD | WS_VISIBLE,
            x: 16,
            y: 318,
            w: 588,
            h: 22,
            id: 0,
        },
    );
    let h_verify_status = create_dialog_child(
        hwnd_dlg,
        hinst,
        dpi,
        &DialogChildSpec {
            class_name: "Edit",
            text: &initial_verify_text,
            style: WS_CHILD
                | WS_VISIBLE
                | WS_TABSTOP
                | WS_BORDER
                | ES_MULTILINE
                | ES_READONLY
                | ES_AUTOVSCROLL,
            x: 16,
            y: 342,
            w: 588,
            h: 48,
            id: IDC_HASH_VERIFY_STATUS,
        },
    );
    let h_feedback = create_dialog_child(
        hwnd_dlg,
        hinst,
        dpi,
        &DialogChildSpec {
            class_name: "Static",
            text: "",
            style: WS_CHILD | WS_VISIBLE | SS_NOPREFIX,
            x: 16,
            y: 396,
            w: 588,
            h: 22,
            id: IDC_HASH_FEEDBACK,
        },
    );
    let h_copy_sha256 = create_dialog_child(
        hwnd_dlg,
        hinst,
        dpi,
        &DialogChildSpec {
            class_name: "Button",
            text: sha256_btn_label,
            style: WS_CHILD | WS_VISIBLE | WS_TABSTOP,
            x: 16,
            y: 426,
            w: 186,
            h: 30,
            id: IDC_HASH_COPY_SHA256,
        },
    );
    let h_copy_all = create_dialog_child(
        hwnd_dlg,
        hinst,
        dpi,
        &DialogChildSpec {
            class_name: "Button",
            text: "すべてコピー(&C)",
            style: WS_CHILD | WS_VISIBLE | WS_TABSTOP,
            x: 212,
            y: 426,
            w: 146,
            h: 30,
            id: IDC_HASH_COPY_ALL,
        },
    );
    let h_close = create_dialog_child(
        hwnd_dlg,
        hinst,
        dpi,
        &DialogChildSpec {
            class_name: "Button",
            text: "閉じる",
            style: WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_DEFPUSHBUTTON,
            x: 504,
            y: 426,
            w: 100,
            h: 30,
            id: IDOK,
        },
    );

    apply_font_to_controls(
        &[
            h_result_label,
            h_result,
            h_verify_label,
            h_verify_edit,
            h_verify_status_label,
            h_verify_status,
            h_feedback,
            h_copy_sha256,
            h_copy_all,
            h_close,
        ],
        hfont,
    );

    HASH_DLG_HWND.with(|d| d.set(hwnd_dlg));
    HASH_RESULT_OLD_PROC.with(|p| p.set(0));
    HASH_VERIFY_OLD_PROC.with(|p| p.set(0));
    HASH_VERIFY_STATUS_OLD_PROC.with(|p| p.set(0));

    if h_result != 0 {
        unsafe {
            // 30,000文字の既定上限による切り捨てを防ぐため、上限拡張後に本文を設定する
            SendMessageW(h_result, EM_SETLIMITTEXT, EDIT_MAX_TEXT_LIMIT, 0);
        }
        set_window_text(h_result, &report_text);
        unsafe {
            let old = SetWindowLongPtrW(
                h_result,
                GWLP_WNDPROC,
                hash_result_edit_proc as *const () as isize,
            );
            HASH_RESULT_OLD_PROC.with(|p| p.set(old));
            SendMessageW(h_result, EM_SETSEL, 0, 0);
        }
    }
    if h_verify_edit != 0 {
        unsafe {
            SendMessageW(h_verify_edit, EM_SETLIMITTEXT, EDIT_MAX_TEXT_LIMIT, 0);
            let old = SetWindowLongPtrW(
                h_verify_edit,
                GWLP_WNDPROC,
                hash_verify_edit_proc as *const () as isize,
            );
            HASH_VERIFY_OLD_PROC.with(|p| p.set(old));
        }
    }
    if h_verify_status != 0 {
        unsafe {
            let old = SetWindowLongPtrW(
                h_verify_status,
                GWLP_WNDPROC,
                hash_verify_status_edit_proc as *const () as isize,
            );
            HASH_VERIFY_STATUS_OLD_PROC.with(|p| p.set(old));
            SendMessageW(h_verify_status, EM_SETSEL, 0, 0);
        }
    }

    let state_entries: Vec<(String, FileHashes)> = entries
        .iter()
        .map(|e| (e.name.clone(), e.hashes.clone()))
        .collect();
    HASH_DLG_STATE.with(|s| {
        *s.borrow_mut() = Some(HashDialogState {
            hwnd_verify_edit: h_verify_edit,
            hwnd_verify_status: h_verify_status,
            hwnd_feedback: h_feedback,
            entries: state_entries,
            report_text,
            sha256_copy_text,
            last_verification: HashVerificationResult::Empty,
        });
    });

    run_modal_message_loop(hwnd_dlg, hwnd_parent, hfont, h_result, prev_focus);

    HASH_DLG_STATE.with(|s| *s.borrow_mut() = None);
    HASH_DLG_HWND.with(|d| d.set(0));
    HASH_RESULT_OLD_PROC.with(|p| p.set(0));
    HASH_VERIFY_OLD_PROC.with(|p| p.set(0));
    HASH_VERIFY_STATUS_OLD_PROC.with(|p| p.set(0));
}

fn handle_verify_change(hwnd_dlg: HWND) {
    let notify_msg = HASH_DLG_STATE.with(|s| {
        let Ok(mut guard) = s.try_borrow_mut() else {
            return None;
        };
        let state = guard.as_mut()?;
        let expected = get_window_text(state.hwnd_verify_edit);
        let result = verify_entries(&state.entries, &expected);
        let status_text = format_verification_status(&result);
        set_window_text(state.hwnd_verify_status, &status_text);

        let should_notify = result != state.last_verification
            && matches!(
                result,
                HashVerificationResult::Matched { .. }
                    | HashVerificationResult::Mismatch {
                        invalid_format: false
                    }
            );
        state.last_verification = result;
        if should_notify {
            Some(format!("検証結果: {status_text}"))
        } else {
            None
        }
    });

    if let Some(msg) = notify_msg {
        notify_screen_reader(hwnd_dlg, &msg);
    }
}

fn handle_copy_action(hwnd_dlg: HWND, copy_all: bool) {
    let payload = HASH_DLG_STATE.with(|s| {
        s.try_borrow().ok().and_then(|g| {
            g.as_ref().map(|st| {
                let text = if copy_all {
                    st.report_text.clone()
                } else {
                    st.sha256_copy_text.clone()
                };
                let label = if copy_all {
                    "ハッシュ値の一覧をクリップボードへコピーしました。"
                } else if st.entries.len() == 1 {
                    "SHA-256 ハッシュ値をクリップボードへコピーしました。"
                } else {
                    "SHA-256 一覧をクリップボードへコピーしました。"
                };
                (st.hwnd_feedback, text, label)
            })
        })
    });

    let Some((hwnd_feedback, text, label)) = payload else {
        return;
    };

    match copy_text_to_clipboard(hwnd_dlg, &text) {
        Ok(()) => {
            set_window_text(hwnd_feedback, label);
            notify_screen_reader(hwnd_dlg, label);
            play_completion_sound();
        }
        Err(e) => {
            show_error_dialog("コピーエラー", &e);
        }
    }
}

unsafe extern "system" fn hash_wnd_proc(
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
                if id == IDC_HASH_VERIFY_EDIT && code == EN_CHANGE {
                    handle_verify_change(hwnd);
                    return 0;
                }
                match id {
                    IDC_HASH_COPY_SHA256 => {
                        handle_copy_action(hwnd, false);
                        0
                    }
                    IDC_HASH_COPY_ALL => {
                        handle_copy_action(hwnd, true);
                        0
                    }
                    IDOK | IDCANCEL => {
                        close_dialog(hwnd);
                        0
                    }
                    _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
                }
            }
            _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fs::{HashAlgorithm, compute_bytes_hashes};

    #[test]
    fn test_format_hash_report_and_copy_text() {
        let abc = compute_bytes_hashes(b"abc").unwrap();
        let empty = compute_bytes_hashes(b"").unwrap();

        let single = vec![HashDisplayEntry {
            name: "abc.txt".to_string(),
            display_path: r"C:\Work\abc.txt".to_string(),
            hashes: abc.clone(),
        }];
        let report_single = format_hash_report(&single, 0);
        assert!(report_single.contains("ファイル名: abc.txt"));
        assert!(report_single.contains(&format!("SHA-256: {}", abc.sha256)));
        assert!(report_single.contains(&format!("SHA-512: {}", abc.sha512)));
        assert!(report_single.contains(&format!("SHA-1:   {}", abc.sha1)));
        assert!(report_single.contains(&format!("MD5:     {}", abc.md5)));
        assert!(!report_single.contains("計算対象外"));
        assert_eq!(format_sha256_copy_text(&single), abc.sha256);

        let multi = vec![
            HashDisplayEntry {
                name: "abc.txt".to_string(),
                display_path: r"C:\Work\abc.txt".to_string(),
                hashes: abc.clone(),
            },
            HashDisplayEntry {
                name: "empty.txt".to_string(),
                display_path: r"C:\Work\empty.txt".to_string(),
                hashes: empty.clone(),
            },
        ];
        let report_multi = format_hash_report(&multi, 2);
        assert!(report_multi.contains("対象ファイル数: 2 件"));
        assert!(report_multi.contains("[1] abc.txt"));
        assert!(report_multi.contains("[2] empty.txt"));
        assert!(report_multi.contains("2 件のフォルダは計算対象外"));
        assert_eq!(
            format_sha256_copy_text(&multi),
            format!("{}  abc.txt\r\n{}  empty.txt", abc.sha256, empty.sha256)
        );
    }

    #[test]
    fn test_format_verification_status_messages() {
        assert!(format_verification_status(&HashVerificationResult::Empty).contains("未入力"));
        assert!(
            format_verification_status(&HashVerificationResult::Matched {
                algorithm: HashAlgorithm::Sha256,
                target_name: None,
            })
            .contains("[一致] SHA-256")
        );
        assert!(
            format_verification_status(&HashVerificationResult::Matched {
                algorithm: HashAlgorithm::Sha512,
                target_name: Some("a.bin".to_string()),
            })
            .contains("「a.bin」の SHA-512")
        );
        assert!(
            format_verification_status(&HashVerificationResult::Mismatch {
                invalid_format: false,
            })
            .contains("[不一致]")
        );
        assert!(
            format_verification_status(&HashVerificationResult::Mismatch {
                invalid_format: true,
            })
            .contains("[形式不一致]")
        );
    }

    #[test]
    fn test_large_multi_file_report_exceeds_default_edit_limit() {
        let abc = compute_bytes_hashes(b"abc").unwrap();
        let entries: Vec<HashDisplayEntry> = (0..100)
            .map(|i| HashDisplayEntry {
                name: format!("file_{i:03}.bin"),
                display_path: format!(r"C:\Work\Batch\file_{i:03}.bin"),
                hashes: abc.clone(),
            })
            .collect();
        let report = format_hash_report(&entries, 0);
        assert!(report.len() > 30_000);
        assert!(report.contains("[1] file_000.bin"));
        assert!(report.contains("[100] file_099.bin"));

        let sha_list = format_sha256_copy_text(&entries);
        assert_eq!(sha_list.lines().count(), 100);
    }
}
