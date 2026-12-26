use std::ptr::null_mut;

use super::super::ffi::*;
use super::super::helpers::has_clipboard_files;
use super::super::pane::{ActionableSelectionInfo, PaneSide};
use super::super::state::with_state;
use super::defs::*;
use super::dispatch::handle_menu_command;

struct ContextMenuSnapshot {
    selection: ActionableSelectionInfo,
    in_archive: bool,
    in_virtual_net: bool,
    in_readonly_preview: bool,
    opp_virtual_net: bool,
    opp_readonly_preview: bool,
    is_parent_dotdot: bool,
    has_clipboard: bool,
}

fn build_context_menu_items(snap: &ContextMenuSnapshot) -> Vec<(usize, &'static str, UINT)> {
    let mut items = Vec::with_capacity(24);
    let can_modify_here = !snap.in_readonly_preview;
    let opp_writable = !snap.opp_virtual_net && !snap.opp_readonly_preview;
    if snap.in_virtual_net {
        if snap.selection.count > 0 || snap.is_parent_dotdot {
            items.push((IDM_FILE_OPEN, "開く(&O)", MF_STRING));
            items.push((0, "", MF_SEPARATOR));
        }
        items.push((IDM_EDIT_COPY_PATH, "フルパスをコピー(&L)", MF_STRING));
        items.push((IDM_VIEW_REFRESH, "最新の情報に更新(&R)", MF_STRING));
    } else if snap.selection.count > 0 {
        let cut_flag = menu_flag(can_modify_here);
        let paste_flag = menu_flag(snap.has_clipboard && can_modify_here);
        let rename_flag = menu_flag(snap.selection.count == 1 && can_modify_here);
        let delete_trash_flag = menu_flag(can_modify_here && !snap.in_archive);
        let delete_perm_flag = menu_flag(can_modify_here);
        let admin_flag = menu_flag(snap.selection.is_single_file && !snap.in_archive);
        let prop_flag = menu_flag(snap.selection.count == 1 && !snap.in_archive);
        let compress_flag = menu_flag(!snap.in_archive && can_modify_here);
        let extract_flag = menu_flag(snap.selection.is_single_archive && !snap.in_archive);
        let opp_copy_flag = menu_flag(opp_writable);
        let opp_move_flag = menu_flag(opp_writable && can_modify_here);
        let hash_flag = menu_flag(snap.selection.has_any_file);
        items.extend_from_slice(&[
            (IDM_FILE_OPEN, "開く / 実行(&O)", MF_STRING),
            (IDM_FILE_RUN_ADMIN, "管理者として実行(&A)", admin_flag),
            (0, "", MF_SEPARATOR),
            (IDM_EDIT_COPY, "コピー(&C)", MF_STRING),
            (IDM_EDIT_CUT, "切り取り(&X)", cut_flag),
            (IDM_EDIT_PASTE, "貼り付け(&P)", paste_flag),
            (IDM_EDIT_COPY_PATH, "フルパスをコピー(&L)", MF_STRING),
            (0, "", MF_SEPARATOR),
            (
                IDM_FILE_COPY_OPPOSITE,
                "反対ペインへコピー(&K)",
                opp_copy_flag,
            ),
            (
                IDM_FILE_MOVE_OPPOSITE,
                "反対ペインへ移動(&M)",
                opp_move_flag,
            ),
            (0, "", MF_SEPARATOR),
            (
                IDM_TOOL_ZIP_COMPRESS,
                "書庫に圧縮 (ZIP/7z)(&E)...",
                compress_flag,
            ),
            (IDM_TOOL_ZIP_EXTRACT, "書庫を展開(&U)...", extract_flag),
            (0, "", MF_SEPARATOR),
            (IDM_FILE_RENAME, "名前の変更(&N)", rename_flag),
            (IDM_FILE_DELETE_TRASH, "ごみ箱へ移動(&D)", delete_trash_flag),
            (IDM_FILE_DELETE_PERM, "完全に削除(&Z)", delete_perm_flag),
            (0, "", MF_SEPARATOR),
            (IDM_FILE_SELECTION_INFO, "詳細・合計サイズ(&I)", MF_STRING),
            (IDM_VIEW_SHOW_HASH, "ハッシュ値を表示(&H)...", hash_flag),
            (IDM_FILE_PROPERTIES, "プロパティ(&R)", prop_flag),
        ]);
    } else {
        let paste_flag = menu_flag(snap.has_clipboard && can_modify_here);
        let create_flag = menu_flag(can_modify_here);
        if snap.is_parent_dotdot {
            items.push((IDM_FILE_OPEN, "開く(&O)", MF_STRING));
            items.push((0, "", MF_SEPARATOR));
        }
        items.extend_from_slice(&[
            (IDM_EDIT_PASTE, "貼り付け(&P)", paste_flag),
            (0, "", MF_SEPARATOR),
            (IDM_FILE_NEW_FOLDER, "新規フォルダ(&N)", create_flag),
            (IDM_FILE_NEW_FILE, "新規ファイル(&T)", create_flag),
            (0, "", MF_SEPARATOR),
            (
                IDM_TOOL_POWERSHELL,
                "ここで PowerShell を開く(&S)",
                MF_STRING,
            ),
            (IDM_VIEW_REFRESH, "最新の情報に更新(&R)", MF_STRING),
        ]);
    }
    items
}

pub(crate) fn show_context_menu(hwnd_main: HWND, side: PaneSide, x: i32, y: i32) {
    let Some(snap) = with_state(|state| {
        let pane = state.pane(side);
        let opp = state.pane(side.opposite());
        let selection = pane.actionable_selection_info();
        let is_parent_dotdot = selection.count == 0
            && pane
                .get_selected_entry()
                .is_some_and(|entry| entry.name == "..");
        ContextMenuSnapshot {
            selection,
            in_archive: pane.is_in_archive(),
            in_virtual_net: pane.is_virtual_network(),
            in_readonly_preview: crate::fs::is_under_archive_preview_root(&pane.current_path),
            opp_virtual_net: opp.is_virtual_network(),
            opp_readonly_preview: crate::fs::is_under_archive_preview_root(&opp.current_path),
            is_parent_dotdot,
            has_clipboard: has_clipboard_files(),
        }
    }) else {
        return;
    };

    let items = build_context_menu_items(&snap);

    unsafe {
        let h_popup = CreatePopupMenu();
        if h_popup == 0 {
            return;
        }

        append_flagged_items(h_popup, &items);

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

#[cfg(test)]
pub(super) fn all_context_menu_label_groups() -> Vec<Vec<&'static str>> {
    let cases = [
        ContextMenuSnapshot {
            selection: ActionableSelectionInfo {
                count: 1,
                is_single_file: true,
                is_single_archive: true,
                has_any_file: true,
            },
            in_archive: false,
            in_virtual_net: false,
            in_readonly_preview: false,
            opp_virtual_net: false,
            opp_readonly_preview: false,
            is_parent_dotdot: false,
            has_clipboard: true,
        },
        ContextMenuSnapshot {
            selection: ActionableSelectionInfo::default(),
            in_archive: false,
            in_virtual_net: false,
            in_readonly_preview: false,
            opp_virtual_net: false,
            opp_readonly_preview: false,
            is_parent_dotdot: true,
            has_clipboard: true,
        },
        ContextMenuSnapshot {
            selection: ActionableSelectionInfo {
                count: 1,
                ..ActionableSelectionInfo::default()
            },
            in_archive: false,
            in_virtual_net: true,
            in_readonly_preview: false,
            opp_virtual_net: false,
            opp_readonly_preview: false,
            is_parent_dotdot: false,
            has_clipboard: false,
        },
    ];
    cases
        .iter()
        .map(|snap| {
            build_context_menu_items(snap)
                .into_iter()
                .filter(|(id, _, _)| *id != 0)
                .map(|(_, label, _)| label)
                .collect()
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_context_menu_archive_and_readonly_preview_flags() {
        let mut snap = ContextMenuSnapshot {
            selection: ActionableSelectionInfo {
                count: 1,
                is_single_file: true,
                is_single_archive: false,
                has_any_file: true,
            },
            in_archive: true,
            in_virtual_net: false,
            in_readonly_preview: false,
            opp_virtual_net: false,
            opp_readonly_preview: false,
            is_parent_dotdot: false,
            has_clipboard: true,
        };
        let items = build_context_menu_items(&snap);
        let flag_of = |id: usize| {
            items
                .iter()
                .find(|(item_id, _, _)| *item_id == id)
                .map(|(_, _, f)| *f)
        };
        assert_eq!(flag_of(IDM_FILE_DELETE_TRASH), Some(MF_STRING | MF_GRAYED));
        assert_eq!(flag_of(IDM_FILE_DELETE_PERM), Some(MF_STRING));
        assert_eq!(flag_of(IDM_FILE_RENAME), Some(MF_STRING));

        snap.in_readonly_preview = true;
        let ro_items = build_context_menu_items(&snap);
        let ro_flag_of = |id: usize| {
            ro_items
                .iter()
                .find(|(item_id, _, _)| *item_id == id)
                .map(|(_, _, f)| *f)
        };
        assert_eq!(ro_flag_of(IDM_EDIT_COPY), Some(MF_STRING));
        assert_eq!(ro_flag_of(IDM_EDIT_CUT), Some(MF_STRING | MF_GRAYED));
        assert_eq!(ro_flag_of(IDM_EDIT_PASTE), Some(MF_STRING | MF_GRAYED));
        assert_eq!(ro_flag_of(IDM_FILE_RENAME), Some(MF_STRING | MF_GRAYED));
        assert_eq!(
            ro_flag_of(IDM_FILE_DELETE_PERM),
            Some(MF_STRING | MF_GRAYED)
        );
        assert_eq!(
            ro_flag_of(IDM_FILE_MOVE_OPPOSITE),
            Some(MF_STRING | MF_GRAYED)
        );
        assert_eq!(ro_flag_of(IDM_FILE_COPY_OPPOSITE), Some(MF_STRING));
    }
}
