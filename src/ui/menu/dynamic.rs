use std::path::Path;
use std::ptr::null_mut;

use super::super::ffi::*;
use super::super::helpers::to_pcwstr;
use super::super::state::with_state;
use super::defs::{
    IDM_BOOKMARK_ADD, IDM_BOOKMARK_DEL_BASE, IDM_BOOKMARK_JUMP_BASE, IDM_BOOKMARK_REMOVE_CURRENT,
    append_flagged_items, drive_letter_to_cmd_id, menu_flag,
};

fn escape_menu_ampersands(text: &str) -> String {
    if text.contains('&') {
        text.replace('&', "&&")
    } else {
        text.to_string()
    }
}

fn current_drive_letter(path: &Path) -> Option<char> {
    let s = path.to_string_lossy();
    let mut chars = s.chars();
    let first = chars.next()?;
    let second = chars.next()?;
    if first.is_ascii_alphabetic() && second == ':' {
        Some(first.to_ascii_uppercase())
    } else {
        None
    }
}

fn clear_popup_menu(h_popup: HMENU) {
    unsafe {
        while GetMenuItemCount(h_popup) > 0 {
            if DeleteMenu(h_popup, 0, MF_BYPOSITION) == 0 {
                break;
            }
        }
    }
}

pub(super) fn rebuild_drive_menu(h_popup: HMENU) {
    clear_popup_menu(h_popup);

    let current_letter =
        with_state(|state| current_drive_letter(&state.active_pane().current_path)).flatten();

    let drives = crate::fs::list_drives();
    if drives.is_empty() {
        let empty_w = to_pcwstr("利用可能なドライブがありません");
        unsafe {
            AppendMenuW(h_popup, MF_STRING | MF_GRAYED, 0, empty_w.as_ptr());
        }
        return;
    }

    for drive in drives {
        let Some(cmd_id) = drive_letter_to_cmd_id(drive.letter) else {
            continue;
        };
        let size_suffix = match (drive.free_bytes, drive.total_bytes) {
            (Some(free), Some(total)) => format!(
                " - 空き {} / {}",
                crate::fs::format_size(free),
                crate::fs::format_size(total)
            ),
            _ => String::new(),
        };
        let label = if drive.label.is_empty() {
            format!("&{}: ({}){size_suffix}", drive.letter, drive.kind_label)
        } else {
            let safe_label = escape_menu_ampersands(&drive.label);
            format!(
                "&{}: {} ({}){size_suffix}",
                drive.letter, safe_label, drive.kind_label
            )
        };
        let flags = if current_letter == Some(drive.letter) {
            MF_STRING | MF_CHECKED
        } else {
            MF_STRING
        };
        let label_w = to_pcwstr(&label);
        unsafe {
            AppendMenuW(h_popup, flags, cmd_id, label_w.as_ptr());
        }
    }
}

pub(super) fn rebuild_bookmark_menu(h_popup: HMENU) {
    clear_popup_menu(h_popup);

    let info = with_state(|state| {
        (
            state.bookmarks.clone(),
            state.active_pane().current_path.clone(),
        )
    });
    let Some((bookmarks, current_path)) = info else {
        return;
    };

    let is_registered = bookmarks
        .iter()
        .any(|b| crate::fs::paths_equal_ignore_case(&b.path, &current_path));
    let remove_flag = menu_flag(is_registered);

    append_flagged_items(
        h_popup,
        &[
            (
                IDM_BOOKMARK_ADD,
                "現在のフォルダを追加(&A)\tCtrl+D",
                MF_STRING,
            ),
            (
                IDM_BOOKMARK_REMOVE_CURRENT,
                "現在のフォルダを削除(&R)",
                remove_flag,
            ),
            (0, "", MF_SEPARATOR),
        ],
    );

    if bookmarks.is_empty() {
        let empty_w = to_pcwstr("(ブックマークはありません)");
        unsafe {
            AppendMenuW(h_popup, MF_STRING | MF_GRAYED, 0, empty_w.as_ptr());
        }
        return;
    }

    for (idx, bm) in bookmarks
        .iter()
        .take(crate::config::MAX_BOOKMARKS)
        .enumerate()
    {
        let safe_name = escape_menu_ampersands(&bm.name);
        let safe_path = escape_menu_ampersands(&bm.path.to_string_lossy());
        let label = if idx < 9 {
            format!(
                "&{}: {} ({})\tCtrl+{}",
                idx + 1,
                safe_name,
                safe_path,
                idx + 1
            )
        } else {
            format!("{}. {} ({})", idx + 1, safe_name, safe_path)
        };
        let label_w = to_pcwstr(&label);
        unsafe {
            AppendMenuW(
                h_popup,
                MF_STRING,
                IDM_BOOKMARK_JUMP_BASE + idx,
                label_w.as_ptr(),
            );
        }
    }

    unsafe {
        AppendMenuW(h_popup, MF_SEPARATOR, 0, null_mut());
        let h_del_menu = CreatePopupMenu();
        if h_del_menu != 0 {
            for (idx, bm) in bookmarks
                .iter()
                .take(crate::config::MAX_BOOKMARKS)
                .enumerate()
            {
                let safe_name = escape_menu_ampersands(&bm.name);
                let safe_path = escape_menu_ampersands(&bm.path.to_string_lossy());
                let label = format!("{safe_name} ({safe_path})");
                let label_w = to_pcwstr(&label);
                AppendMenuW(
                    h_del_menu,
                    MF_STRING,
                    IDM_BOOKMARK_DEL_BASE + idx,
                    label_w.as_ptr(),
                );
            }
            let del_title = to_pcwstr("個別削除(&D)");
            AppendMenuW(h_popup, MF_POPUP, h_del_menu as usize, del_title.as_ptr());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::escape_menu_ampersands;

    #[test]
    fn test_escape_menu_ampersands() {
        assert_eq!(escape_menu_ampersands("Normal"), "Normal");
        assert_eq!(escape_menu_ampersands("R&D"), "R&&D");
        assert_eq!(escape_menu_ampersands(r"C:\A&B\C&D"), r"C:\A&&B\C&&D");
        assert_eq!(escape_menu_ampersands("&&"), "&&&&");
    }
}
