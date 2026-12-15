use std::ptr::null_mut;

use super::super::ffi::*;
use super::super::helpers::has_clipboard_files;
use super::super::pane::PaneSide;
use super::super::state::with_state;
use super::defs::*;
use super::dispatch::handle_menu_command;

pub(crate) fn show_context_menu(hwnd_main: HWND, side: PaneSide, x: i32, y: i32) {
    let Some((
        actionable_count,
        is_single_file,
        is_single_archive,
        in_archive,
        in_virtual_net,
        opp_virtual_net,
        is_parent_dotdot,
        has_clipboard,
    )) = with_state(|state| {
        let pane = state.pane(side);
        let (actionable_count, is_single_file, is_single_archive) =
            pane.actionable_selection_info();
        let in_archive = pane.is_in_archive();
        let in_virtual_net = pane.is_virtual_network();
        let opp_virtual_net = state.pane(side.opposite()).is_virtual_network();
        let is_parent_dotdot = actionable_count == 0
            && pane
                .get_selected_entry()
                .is_some_and(|entry| entry.name == "..");
        let has_clipboard = !state.clipboard_paths.is_empty() || has_clipboard_files();
        (
            actionable_count,
            is_single_file,
            is_single_archive,
            in_archive,
            in_virtual_net,
            opp_virtual_net,
            is_parent_dotdot,
            has_clipboard,
        )
    })
    else {
        return;
    };

    unsafe {
        let h_popup = CreatePopupMenu();
        if h_popup == 0 {
            return;
        }

        if in_virtual_net {
            if actionable_count > 0 || is_parent_dotdot {
                append_flagged_items(
                    h_popup,
                    &[
                        (IDM_FILE_OPEN, "開く(&O)", MF_STRING),
                        (0, "", MF_SEPARATOR),
                    ],
                );
            }
            append_flagged_items(
                h_popup,
                &[
                    (IDM_EDIT_COPY_PATH, "フルパスをコピー(&L)", MF_STRING),
                    (IDM_VIEW_REFRESH, "最新の情報に更新(&R)", MF_STRING),
                ],
            );
        } else if actionable_count > 0 {
            let paste_flag = menu_flag(has_clipboard);
            let single_flag = menu_flag(actionable_count == 1);
            let admin_flag = menu_flag(is_single_file && !in_archive);
            let prop_flag = menu_flag(actionable_count == 1 && !in_archive);
            let compress_flag = menu_flag(!in_archive);
            let extract_flag = menu_flag(is_single_archive && !in_archive);
            let opp_transfer_flag = menu_flag(!opp_virtual_net);
            append_flagged_items(
                h_popup,
                &[
                    (IDM_FILE_OPEN, "開く / 実行(&O)", MF_STRING),
                    (IDM_FILE_RUN_ADMIN, "管理者として実行(&A)", admin_flag),
                    (0, "", MF_SEPARATOR),
                    (IDM_EDIT_COPY, "コピー(&C)", MF_STRING),
                    (IDM_EDIT_CUT, "切り取り(&X)", MF_STRING),
                    (IDM_EDIT_PASTE, "貼り付け(&P)", paste_flag),
                    (IDM_EDIT_COPY_PATH, "フルパスをコピー(&L)", MF_STRING),
                    (0, "", MF_SEPARATOR),
                    (
                        IDM_FILE_COPY_OPPOSITE,
                        "反対ペインへコピー(&K)",
                        opp_transfer_flag,
                    ),
                    (
                        IDM_FILE_MOVE_OPPOSITE,
                        "反対ペインへ移動(&M)",
                        opp_transfer_flag,
                    ),
                    (0, "", MF_SEPARATOR),
                    (
                        IDM_TOOL_ZIP_COMPRESS,
                        "書庫に圧縮 (ZIP/7z)(&E)...",
                        compress_flag,
                    ),
                    (IDM_TOOL_ZIP_EXTRACT, "書庫を展開(&U)...", extract_flag),
                    (0, "", MF_SEPARATOR),
                    (IDM_FILE_RENAME, "名前の変更(&N)", single_flag),
                    (IDM_FILE_DELETE_TRASH, "ごみ箱へ移動(&D)", MF_STRING),
                    (IDM_FILE_DELETE_PERM, "完全に削除(&Z)", MF_STRING),
                    (0, "", MF_SEPARATOR),
                    (IDM_FILE_SELECTION_INFO, "詳細・合計サイズ(&I)", MF_STRING),
                    (IDM_FILE_PROPERTIES, "プロパティ(&R)", prop_flag),
                ],
            );
        } else {
            let paste_flag = menu_flag(has_clipboard);
            if is_parent_dotdot {
                append_flagged_items(
                    h_popup,
                    &[
                        (IDM_FILE_OPEN, "開く(&O)", MF_STRING),
                        (0, "", MF_SEPARATOR),
                    ],
                );
            }
            append_flagged_items(
                h_popup,
                &[
                    (IDM_EDIT_PASTE, "貼り付け(&P)", paste_flag),
                    (0, "", MF_SEPARATOR),
                    (IDM_FILE_NEW_FOLDER, "新規フォルダ(&N)", MF_STRING),
                    (IDM_FILE_NEW_FILE, "新規ファイル(&T)", MF_STRING),
                    (0, "", MF_SEPARATOR),
                    (
                        IDM_TOOL_POWERSHELL,
                        "ここで PowerShell を開く(&S)",
                        MF_STRING,
                    ),
                    (IDM_VIEW_REFRESH, "最新の情報に更新(&R)", MF_STRING),
                ],
            );
        }

        let cmd = TrackPopupMenu(
            h_popup,
            TPM_LEFTALIGN | TPM_RIGHTBUTTON | TPM_RETURNCMD,
            x,
            y,
            0,
            hwnd_main,
            null_mut(),
        );
        DestroyMenu(h_popup);

        if cmd > 0 {
            handle_menu_command(hwnd_main, cmd as usize);
        }
    }
}
