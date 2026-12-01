use std::ptr::null_mut;

use super::actions;
use super::ffi::*;
use super::helpers::{has_clipboard_files, to_pcwstr};
use super::pane::PaneSide;
use super::state::{with_state, with_state_mut};
use super::wndproc::handle_item_activated;
use crate::fs::SortKey;

pub(crate) const IDM_FILE_OPEN: usize = 2001;
pub(crate) const IDM_FILE_NEW_FOLDER: usize = 2002;
pub(crate) const IDM_FILE_NEW_FILE: usize = 2003;
pub(crate) const IDM_FILE_RENAME: usize = 2004;
pub(crate) const IDM_FILE_DELETE_TRASH: usize = 2005;
pub(crate) const IDM_FILE_DELETE_PERM: usize = 2006;
pub(crate) const IDM_FILE_COPY_OPPOSITE: usize = 2007;
pub(crate) const IDM_FILE_MOVE_OPPOSITE: usize = 2008;
pub(crate) const IDM_FILE_PROPERTIES: usize = 2009;
pub(crate) const IDM_FILE_EXIT: usize = 2010;
pub(crate) const IDM_FILE_RUN_ADMIN: usize = 2011;
pub(crate) const IDM_FILE_SELECTION_INFO: usize = 2012;

pub(crate) const IDM_EDIT_COPY: usize = 2101;
pub(crate) const IDM_EDIT_CUT: usize = 2102;
pub(crate) const IDM_EDIT_PASTE: usize = 2103;
pub(crate) const IDM_EDIT_SELECT_ALL: usize = 2104;
pub(crate) const IDM_EDIT_COPY_PATH: usize = 2105;

pub(crate) const IDM_VIEW_PARENT: usize = 2201;
pub(crate) const IDM_VIEW_REFRESH: usize = 2202;
pub(crate) const IDM_VIEW_ADDRESS: usize = 2203;
pub(crate) const IDM_VIEW_LEFT_PANE: usize = 2204;
pub(crate) const IDM_VIEW_RIGHT_PANE: usize = 2205;
pub(crate) const IDM_VIEW_TOGGLE_PANE: usize = 2206;
pub(crate) const IDM_VIEW_DESKTOP: usize = 2207;
pub(crate) const IDM_VIEW_USER_PROFILE: usize = 2208;
pub(crate) const IDM_VIEW_FILTER: usize = 2209;
pub(crate) const IDM_VIEW_CLEAR_FILTER: usize = 2210;
pub(crate) const IDM_VIEW_SYNC_OPPOSITE: usize = 2211;
pub(crate) const IDM_VIEW_SWAP_PANES: usize = 2212;
pub(crate) const IDM_VIEW_SORT_NAME: usize = 2213;
pub(crate) const IDM_VIEW_SORT_SIZE: usize = 2214;
pub(crate) const IDM_VIEW_SORT_MODIFIED: usize = 2215;
pub(crate) const IDM_VIEW_SORT_EXT: usize = 2216;
pub(crate) const IDM_VIEW_SORT_ASC: usize = 2217;
pub(crate) const IDM_VIEW_SORT_DESC: usize = 2218;
pub(crate) const IDM_VIEW_SHOW_HIDDEN: usize = 2219;
pub(crate) const IDM_VIEW_BACK: usize = 2220;
pub(crate) const IDM_VIEW_FORWARD: usize = 2221;

pub(crate) const IDM_HELP_SHORTCUTS: usize = 2301;
pub(crate) const IDM_HELP_ABOUT: usize = 2302;

pub(crate) const IDM_DRIVE_BASE: usize = 2400;
pub(crate) const IDM_DRIVE_MAX: usize = IDM_DRIVE_BASE + 25;

pub(crate) const IDM_BOOKMARK_ADD: usize = 2601;
pub(crate) const IDM_BOOKMARK_REMOVE_CURRENT: usize = 2602;
pub(crate) const IDM_BOOKMARK_JUMP_BASE: usize = 2700;
pub(crate) const IDM_BOOKMARK_JUMP_MAX: usize = IDM_BOOKMARK_JUMP_BASE + 29;
pub(crate) const IDM_BOOKMARK_DEL_BASE: usize = 2800;
pub(crate) const IDM_BOOKMARK_DEL_MAX: usize = IDM_BOOKMARK_DEL_BASE + 29;

pub(crate) const IDM_TOOL_POWERSHELL: usize = 2901;
pub(crate) const IDM_TOOL_CMD: usize = 2902;
pub(crate) const IDM_TOOL_ZIP_COMPRESS: usize = 2903;
pub(crate) const IDM_TOOL_ZIP_EXTRACT: usize = 2904;
pub(crate) const IDM_TOOL_CONFIRM_TRANSFER: usize = 2905;

pub(crate) const IDM_POWER_SLEEP: usize = 2501;
pub(crate) const IDM_POWER_HIBERNATE: usize = 2502;
pub(crate) const IDM_POWER_LOCK: usize = 2503;
pub(crate) const IDM_POWER_SIGNOUT: usize = 2504;
pub(crate) const IDM_POWER_RESTART: usize = 2505;
pub(crate) const IDM_POWER_SHUTDOWN: usize = 2506;

pub(crate) fn drive_letter_to_cmd_id(letter: char) -> Option<usize> {
    let upper = letter.to_ascii_uppercase();
    if upper.is_ascii_uppercase() {
        Some(IDM_DRIVE_BASE + (upper as u8 - b'A') as usize)
    } else {
        None
    }
}

pub(crate) fn cmd_id_to_drive_letter(cmd_id: usize) -> Option<char> {
    if (IDM_DRIVE_BASE..=IDM_DRIVE_MAX).contains(&cmd_id) {
        Some((b'A' + (cmd_id - IDM_DRIVE_BASE) as u8) as char)
    } else {
        None
    }
}

struct MenuItemDef {
    id: usize,
    label: &'static str,
}

const FILE_MENU_ITEMS: &[MenuItemDef] = &[
    MenuItemDef {
        id: IDM_FILE_OPEN,
        label: "開く / 実行(&O)\tEnter",
    },
    MenuItemDef {
        id: IDM_FILE_RUN_ADMIN,
        label: "管理者として実行(&A)",
    },
    MenuItemDef {
        id: IDM_FILE_NEW_FOLDER,
        label: "新規フォルダ(&N)\tF7",
    },
    MenuItemDef {
        id: IDM_FILE_NEW_FILE,
        label: "新規ファイル(&T)\tShift+F7",
    },
    MenuItemDef { id: 0, label: "" },
    MenuItemDef {
        id: IDM_FILE_RENAME,
        label: "名前の変更(&M)\tF2",
    },
    MenuItemDef {
        id: IDM_FILE_DELETE_TRASH,
        label: "ごみ箱へ移動(&D)\tDel",
    },
    MenuItemDef {
        id: IDM_FILE_DELETE_PERM,
        label: "完全に削除(&X)\tShift+Del",
    },
    MenuItemDef { id: 0, label: "" },
    MenuItemDef {
        id: IDM_FILE_COPY_OPPOSITE,
        label: "反対ペインへコピー(&C)\tF5",
    },
    MenuItemDef {
        id: IDM_FILE_MOVE_OPPOSITE,
        label: "反対ペインへ移動(&V)\tF6",
    },
    MenuItemDef { id: 0, label: "" },
    MenuItemDef {
        id: IDM_FILE_SELECTION_INFO,
        label: "選択項目の詳細・合計サイズ(&I)\tCtrl+I",
    },
    MenuItemDef {
        id: IDM_FILE_PROPERTIES,
        label: "プロパティ(&R)",
    },
    MenuItemDef {
        id: IDM_FILE_EXIT,
        label: "終了(&Q)\tAlt+F4",
    },
];

const EDIT_MENU_ITEMS: &[MenuItemDef] = &[
    MenuItemDef {
        id: IDM_EDIT_COPY,
        label: "コピー(&C)\tCtrl+C",
    },
    MenuItemDef {
        id: IDM_EDIT_CUT,
        label: "切り取り(&X)\tCtrl+X",
    },
    MenuItemDef {
        id: IDM_EDIT_PASTE,
        label: "貼り付け(&P)\tCtrl+V",
    },
    MenuItemDef {
        id: IDM_EDIT_COPY_PATH,
        label: "フルパスをコピー(&L)\tCtrl+Shift+C",
    },
    MenuItemDef { id: 0, label: "" },
    MenuItemDef {
        id: IDM_EDIT_SELECT_ALL,
        label: "すべて選択(&A)\tCtrl+A",
    },
];

const VIEW_MENU_ITEMS: &[MenuItemDef] = &[
    MenuItemDef {
        id: IDM_VIEW_PARENT,
        label: "親フォルダへ(&U)\tAlt+↑ / BackSpace",
    },
    MenuItemDef {
        id: IDM_VIEW_BACK,
        label: "前のフォルダへ戻る(&B)\tAlt+←",
    },
    MenuItemDef {
        id: IDM_VIEW_FORWARD,
        label: "次のフォルダへ進む(&N)\tAlt+→",
    },
    MenuItemDef {
        id: IDM_VIEW_DESKTOP,
        label: "デスクトップ(&D)",
    },
    MenuItemDef {
        id: IDM_VIEW_USER_PROFILE,
        label: "ユーザーフォルダ(&P)",
    },
    MenuItemDef { id: 0, label: "" },
    MenuItemDef {
        id: IDM_VIEW_FILTER,
        label: "フォルダ内検索・絞り込み(&F)\tCtrl+F",
    },
    MenuItemDef {
        id: IDM_VIEW_CLEAR_FILTER,
        label: "絞り込みを解除(&E)\tEsc",
    },
    MenuItemDef {
        id: IDM_VIEW_REFRESH,
        label: "最新の情報に更新(&R)\tCtrl+R",
    },
    MenuItemDef {
        id: IDM_VIEW_ADDRESS,
        label: "アドレス欄へ移動(&A)\tCtrl+L",
    },
    MenuItemDef { id: 0, label: "" },
    MenuItemDef {
        id: IDM_VIEW_LEFT_PANE,
        label: "左ペインへ(&1)\tAlt+1",
    },
    MenuItemDef {
        id: IDM_VIEW_RIGHT_PANE,
        label: "右ペインへ(&2)\tAlt+2",
    },
    MenuItemDef {
        id: IDM_VIEW_TOGGLE_PANE,
        label: "ペイン切り替え(&W)\tTab",
    },
    MenuItemDef {
        id: IDM_VIEW_SYNC_OPPOSITE,
        label: "反対ペインを同じフォルダに同期(&S)\tCtrl+=",
    },
    MenuItemDef {
        id: IDM_VIEW_SWAP_PANES,
        label: "左右ペインのパスを入れ替え(&X)\tCtrl+U",
    },
    MenuItemDef { id: 0, label: "" },
    MenuItemDef {
        id: IDM_VIEW_SHOW_HIDDEN,
        label: "隠しファイルを表示(&H)\tCtrl+H",
    },
];

const SORT_MENU_ITEMS: &[MenuItemDef] = &[
    MenuItemDef {
        id: IDM_VIEW_SORT_NAME,
        label: "名前順(&N)",
    },
    MenuItemDef {
        id: IDM_VIEW_SORT_SIZE,
        label: "サイズ順(&S)",
    },
    MenuItemDef {
        id: IDM_VIEW_SORT_MODIFIED,
        label: "更新日時順(&M)",
    },
    MenuItemDef {
        id: IDM_VIEW_SORT_EXT,
        label: "拡張子順(&E)",
    },
    MenuItemDef { id: 0, label: "" },
    MenuItemDef {
        id: IDM_VIEW_SORT_ASC,
        label: "昇順(&A)",
    },
    MenuItemDef {
        id: IDM_VIEW_SORT_DESC,
        label: "降順(&D)",
    },
];

const HELP_MENU_ITEMS: &[MenuItemDef] = &[
    MenuItemDef {
        id: IDM_HELP_SHORTCUTS,
        label: "キーボードショートカット一覧(&K)",
    },
    MenuItemDef {
        id: IDM_HELP_ABOUT,
        label: "バージョン情報(&A)",
    },
];

const TOOL_MENU_ITEMS: &[MenuItemDef] = &[
    MenuItemDef {
        id: IDM_TOOL_POWERSHELL,
        label: "このフォルダで PowerShell を開く(&P)\tCtrl+T",
    },
    MenuItemDef {
        id: IDM_TOOL_CMD,
        label: "このフォルダでコマンドプロンプトを開く(&C)",
    },
    MenuItemDef { id: 0, label: "" },
    MenuItemDef {
        id: IDM_TOOL_ZIP_COMPRESS,
        label: "選択項目を書庫に圧縮 (ZIP/7z)(&Z)...",
    },
    MenuItemDef {
        id: IDM_TOOL_ZIP_EXTRACT,
        label: "書庫ファイルを展開(&U)...",
    },
    MenuItemDef { id: 0, label: "" },
    MenuItemDef {
        id: IDM_TOOL_CONFIRM_TRANSFER,
        label: "反対ペインへのコピー・移動前に確認(&F)",
    },
];

const POWER_MENU_ITEMS: &[MenuItemDef] = &[
    MenuItemDef {
        id: IDM_POWER_SLEEP,
        label: "スリープ(&S)",
    },
    MenuItemDef {
        id: IDM_POWER_HIBERNATE,
        label: "休止状態(&H)",
    },
    MenuItemDef { id: 0, label: "" },
    MenuItemDef {
        id: IDM_POWER_LOCK,
        label: "ロック(&L)",
    },
    MenuItemDef {
        id: IDM_POWER_SIGNOUT,
        label: "サインアウト(&O)",
    },
    MenuItemDef { id: 0, label: "" },
    MenuItemDef {
        id: IDM_POWER_RESTART,
        label: "再起動(&R)",
    },
    MenuItemDef {
        id: IDM_POWER_SHUTDOWN,
        label: "シャットダウン(&U)",
    },
];

fn append_menu_items(hmenu: HMENU, items: &[MenuItemDef]) {
    for item in items {
        if item.id == 0 {
            unsafe {
                AppendMenuW(hmenu, MF_SEPARATOR, 0, null_mut());
            }
        } else {
            let text = to_pcwstr(item.label);
            unsafe {
                AppendMenuW(hmenu, MF_STRING, item.id, text.as_ptr());
            }
        }
    }
}

fn append_popup_menu(h_menubar: HMENU, title: &str, items: &[MenuItemDef]) {
    unsafe {
        let h_popup = CreatePopupMenu();
        if h_popup != 0 {
            append_menu_items(h_popup, items);
            let title_w = to_pcwstr(title);
            AppendMenuW(h_menubar, MF_POPUP, h_popup as usize, title_w.as_ptr());
        }
    }
}

fn append_flagged_items(h_popup: HMENU, items: &[(usize, &str, UINT)]) {
    unsafe {
        for &(id, label, flag) in items {
            if id == 0 {
                AppendMenuW(h_popup, MF_SEPARATOR, 0, null_mut());
            } else {
                let w = to_pcwstr(label);
                AppendMenuW(h_popup, flag, id, w.as_ptr());
            }
        }
    }
}

pub(crate) fn create_main_menu_bar(hwnd: HWND) -> (HMENU, HMENU, HMENU) {
    unsafe {
        let h_menubar = CreateMenu();
        if h_menubar == 0 {
            return (0, 0, 0);
        }

        append_popup_menu(h_menubar, "ファイル(&F)", FILE_MENU_ITEMS);
        append_popup_menu(h_menubar, "編集(&E)", EDIT_MENU_ITEMS);

        let h_view_menu = CreatePopupMenu();
        if h_view_menu != 0 {
            append_menu_items(h_view_menu, VIEW_MENU_ITEMS);
            let h_sort_menu = CreatePopupMenu();
            if h_sort_menu != 0 {
                append_menu_items(h_sort_menu, SORT_MENU_ITEMS);
                let sort_title = to_pcwstr("並び替え(&O)");
                AppendMenuW(
                    h_view_menu,
                    MF_POPUP,
                    h_sort_menu as usize,
                    sort_title.as_ptr(),
                );
            }
            let view_title = to_pcwstr("表示・移動(&V)");
            AppendMenuW(
                h_menubar,
                MF_POPUP,
                h_view_menu as usize,
                view_title.as_ptr(),
            );
        }

        let h_drive_menu = CreatePopupMenu();
        if h_drive_menu != 0 {
            let title_w = to_pcwstr("ドライブ(&D)");
            AppendMenuW(h_menubar, MF_POPUP, h_drive_menu as usize, title_w.as_ptr());
        }

        let h_bookmark_menu = CreatePopupMenu();
        if h_bookmark_menu != 0 {
            let title_w = to_pcwstr("ブックマーク(&B)");
            AppendMenuW(
                h_menubar,
                MF_POPUP,
                h_bookmark_menu as usize,
                title_w.as_ptr(),
            );
        }

        for (title, items) in [
            ("ツール(&T)", TOOL_MENU_ITEMS),
            ("電源(&P)", POWER_MENU_ITEMS),
            ("ヘルプ(&H)", HELP_MENU_ITEMS),
        ] {
            append_popup_menu(h_menubar, title, items);
        }

        SetMenu(hwnd, h_menubar);
        (h_menubar, h_drive_menu, h_bookmark_menu)
    }
}

fn current_drive_letter(path: &std::path::Path) -> Option<char> {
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

fn menu_flag(enabled: bool) -> UINT {
    if enabled {
        MF_STRING
    } else {
        MF_STRING | MF_GRAYED
    }
}

fn rebuild_drive_menu(h_popup: HMENU) {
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
            format!(
                "&{}: {} ({}){size_suffix}",
                drive.letter, drive.label, drive.kind_label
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

fn rebuild_bookmark_menu(h_popup: HMENU) {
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
        let label = if idx < 9 {
            format!(
                "&{}: {} ({})\tCtrl+{}",
                idx + 1,
                bm.name,
                bm.path.to_string_lossy(),
                idx + 1
            )
        } else {
            format!("{}. {} ({})", idx + 1, bm.name, bm.path.to_string_lossy())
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
                let label = format!("{} ({})", bm.name, bm.path.to_string_lossy());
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

pub(crate) fn update_menu_states(h_popup: HMENU) {
    let special_menu = with_state(|state| {
        (
            state.h_drive_menu == h_popup,
            state.h_bookmark_menu == h_popup,
        )
    });
    if let Some((is_drive, is_bookmark)) = special_menu {
        if is_drive {
            rebuild_drive_menu(h_popup);
            return;
        }
        if is_bookmark {
            rebuild_bookmark_menu(h_popup);
            return;
        }
    }

    let summary = with_state(|state| {
        let active = state.active_pane();
        let has_selection = active.get_selected_entry().is_some();
        let (actionable_count, is_single_file, is_single_archive) =
            active.actionable_selection_info();
        let in_archive = active.is_in_archive();
        let has_any_selectable = active.entries.iter().any(|e| e.name != "..");
        let has_clipboard = !state.clipboard_paths.is_empty() || has_clipboard_files();
        let has_parent = active.current_path.parent().is_some();
        let can_go_back = active.can_go_back();
        let can_go_forward = active.can_go_forward();
        let is_filtered = active.is_filtered();
        (
            has_selection,
            actionable_count,
            is_single_file,
            is_single_archive,
            in_archive,
            has_any_selectable,
            has_clipboard,
            has_parent,
            can_go_back,
            can_go_forward,
            is_filtered,
            state.show_hidden,
            active.sort_key,
            active.sort_asc,
            state.confirm_transfer,
        )
    });

    let Some((
        has_selection,
        actionable_count,
        is_single_file,
        is_single_archive,
        in_archive,
        has_any_selectable,
        has_clipboard,
        has_parent,
        can_go_back,
        can_go_forward,
        is_filtered,
        show_hidden,
        sort_key,
        sort_asc,
        confirm_transfer,
    )) = summary
    else {
        return;
    };

    let has_actionable = actionable_count > 0;
    let is_single_actionable = actionable_count == 1;

    let set_enabled = |id: usize, enabled: bool| {
        let flag = if enabled { MF_ENABLED } else { MF_GRAYED };
        unsafe {
            EnableMenuItem(h_popup, id as UINT, MF_BYCOMMAND | flag);
        }
    };
    let set_checked = |id: usize, checked: bool| {
        let flag = if checked { MF_CHECKED } else { MF_UNCHECKED };
        unsafe {
            CheckMenuItem(h_popup, id as UINT, MF_BYCOMMAND | flag);
        }
    };

    set_enabled(IDM_FILE_OPEN, has_selection);
    set_enabled(IDM_FILE_RUN_ADMIN, is_single_file && !in_archive);
    set_enabled(IDM_FILE_RENAME, is_single_actionable);
    set_enabled(IDM_FILE_DELETE_TRASH, has_actionable);
    set_enabled(IDM_FILE_DELETE_PERM, has_actionable);
    set_enabled(IDM_FILE_COPY_OPPOSITE, has_actionable);
    set_enabled(IDM_FILE_MOVE_OPPOSITE, has_actionable);
    set_enabled(IDM_FILE_SELECTION_INFO, has_actionable);
    set_enabled(IDM_FILE_PROPERTIES, is_single_actionable && !in_archive);

    set_enabled(IDM_EDIT_COPY, has_actionable);
    set_enabled(IDM_EDIT_CUT, has_actionable);
    set_enabled(IDM_EDIT_PASTE, has_clipboard);
    set_enabled(IDM_EDIT_COPY_PATH, true);
    set_enabled(IDM_EDIT_SELECT_ALL, has_any_selectable);

    set_enabled(IDM_VIEW_PARENT, has_parent);
    set_enabled(IDM_VIEW_BACK, can_go_back);
    set_enabled(IDM_VIEW_FORWARD, can_go_forward);
    set_enabled(IDM_VIEW_CLEAR_FILTER, is_filtered);

    set_enabled(IDM_TOOL_ZIP_COMPRESS, has_actionable && !in_archive);
    set_enabled(IDM_TOOL_ZIP_EXTRACT, is_single_archive && !in_archive);

    set_checked(IDM_VIEW_SHOW_HIDDEN, show_hidden);
    set_checked(IDM_VIEW_SORT_NAME, sort_key == SortKey::Name);
    set_checked(IDM_VIEW_SORT_SIZE, sort_key == SortKey::Size);
    set_checked(IDM_VIEW_SORT_MODIFIED, sort_key == SortKey::Modified);
    set_checked(IDM_VIEW_SORT_EXT, sort_key == SortKey::Extension);
    set_checked(IDM_VIEW_SORT_ASC, sort_asc);
    set_checked(IDM_VIEW_SORT_DESC, !sort_asc);
    set_checked(IDM_TOOL_CONFIRM_TRANSFER, confirm_transfer);
}

pub(crate) fn show_context_menu(hwnd_main: HWND, side: PaneSide, x: i32, y: i32) {
    let Some((
        actionable_count,
        is_single_file,
        is_single_archive,
        in_archive,
        is_parent_dotdot,
        has_clipboard,
    )) = with_state(|state| {
        let pane = state.pane(side);
        let (actionable_count, is_single_file, is_single_archive) =
            pane.actionable_selection_info();
        let in_archive = pane.is_in_archive();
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

        let paste_flag = menu_flag(has_clipboard);

        if actionable_count > 0 {
            let single_flag = menu_flag(actionable_count == 1);
            let admin_flag = menu_flag(is_single_file && !in_archive);
            let prop_flag = menu_flag(actionable_count == 1 && !in_archive);
            let compress_flag = menu_flag(!in_archive);
            let extract_flag = menu_flag(is_single_archive && !in_archive);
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
                    (IDM_FILE_COPY_OPPOSITE, "反対ペインへコピー(&K)", MF_STRING),
                    (IDM_FILE_MOVE_OPPOSITE, "反対ペインへ移動(&M)", MF_STRING),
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

pub(crate) fn handle_menu_command(hwnd_main: HWND, cmd_id: usize) {
    match cmd_id {
        IDM_FILE_OPEN => {
            let active_side = with_state(|state| state.active_side).unwrap_or(PaneSide::Left);
            handle_item_activated(active_side);
        }
        IDM_FILE_RUN_ADMIN => actions::action_run_as_admin(),
        IDM_FILE_NEW_FOLDER => actions::action_new_folder(),
        IDM_FILE_NEW_FILE => actions::action_new_file(),
        IDM_FILE_RENAME => actions::action_rename(),
        IDM_FILE_DELETE_TRASH => actions::action_delete(false),
        IDM_FILE_DELETE_PERM => actions::action_delete(true),
        IDM_FILE_COPY_OPPOSITE => actions::action_transfer_to_opposite(false),
        IDM_FILE_MOVE_OPPOSITE => actions::action_transfer_to_opposite(true),
        IDM_FILE_SELECTION_INFO => actions::action_show_selection_info(),
        IDM_FILE_PROPERTIES => actions::action_properties(),
        IDM_FILE_EXIT => unsafe {
            DestroyWindow(hwnd_main);
        },
        IDM_EDIT_COPY => actions::action_clipboard_copy(false),
        IDM_EDIT_CUT => actions::action_clipboard_copy(true),
        IDM_EDIT_PASTE => actions::action_paste(),
        IDM_EDIT_COPY_PATH => actions::action_copy_full_paths(),
        IDM_EDIT_SELECT_ALL => actions::action_select_all(),
        IDM_VIEW_PARENT => actions::action_go_parent(),
        IDM_VIEW_BACK => actions::action_go_back(),
        IDM_VIEW_FORWARD => actions::action_go_forward(),
        IDM_VIEW_DESKTOP => actions::action_go_desktop(),
        IDM_VIEW_USER_PROFILE => actions::action_go_user_profile(),
        IDM_VIEW_FILTER => actions::action_filter_folder(),
        IDM_VIEW_CLEAR_FILTER => {
            let _ = actions::action_clear_filter_if_active();
        }
        IDM_VIEW_REFRESH => actions::action_refresh(),
        IDM_VIEW_ADDRESS => actions::action_focus_address(),
        IDM_VIEW_SYNC_OPPOSITE => actions::action_sync_opposite_pane(),
        IDM_VIEW_SWAP_PANES => actions::action_swap_panes(),
        IDM_VIEW_SORT_NAME => actions::action_set_sort(SortKey::Name),
        IDM_VIEW_SORT_SIZE => actions::action_set_sort(SortKey::Size),
        IDM_VIEW_SORT_MODIFIED => actions::action_set_sort(SortKey::Modified),
        IDM_VIEW_SORT_EXT => actions::action_set_sort(SortKey::Extension),
        IDM_VIEW_SORT_ASC => actions::action_set_sort_asc(true),
        IDM_VIEW_SORT_DESC => actions::action_set_sort_asc(false),
        IDM_VIEW_SHOW_HIDDEN => actions::action_toggle_show_hidden(),
        IDM_VIEW_LEFT_PANE => {
            with_state_mut(|state| {
                state.switch_to_side(PaneSide::Left);
            });
        }
        IDM_VIEW_RIGHT_PANE => {
            with_state_mut(|state| {
                state.switch_to_side(PaneSide::Right);
            });
        }
        IDM_VIEW_TOGGLE_PANE => {
            with_state_mut(|state| {
                state.toggle_active_pane();
            });
        }
        IDM_HELP_SHORTCUTS => actions::action_show_shortcuts(),
        IDM_HELP_ABOUT => actions::action_show_about(),
        IDM_TOOL_POWERSHELL => actions::action_open_powershell(),
        IDM_TOOL_CMD => actions::action_open_cmd(),
        IDM_TOOL_ZIP_COMPRESS => actions::action_zip_compress(),
        IDM_TOOL_ZIP_EXTRACT => actions::action_zip_extract(),
        IDM_TOOL_CONFIRM_TRANSFER => actions::action_toggle_confirm_transfer(),
        IDM_POWER_SLEEP => actions::action_power_suspend(false),
        IDM_POWER_HIBERNATE => actions::action_power_suspend(true),
        IDM_POWER_LOCK => actions::action_power_lock(),
        IDM_POWER_SIGNOUT => actions::action_power_sign_out(),
        IDM_POWER_RESTART => actions::action_power_restart(),
        IDM_POWER_SHUTDOWN => actions::action_power_shutdown(),
        id @ IDM_DRIVE_BASE..=IDM_DRIVE_MAX => {
            if let Some(letter) = cmd_id_to_drive_letter(id) {
                actions::action_switch_drive(letter);
            }
        }
        IDM_BOOKMARK_ADD => actions::action_add_bookmark(),
        IDM_BOOKMARK_REMOVE_CURRENT => actions::action_remove_current_bookmark(),
        id @ IDM_BOOKMARK_JUMP_BASE..=IDM_BOOKMARK_JUMP_MAX => {
            actions::action_jump_bookmark(id - IDM_BOOKMARK_JUMP_BASE);
        }
        id @ IDM_BOOKMARK_DEL_BASE..=IDM_BOOKMARK_DEL_MAX => {
            actions::action_delete_bookmark(id - IDM_BOOKMARK_DEL_BASE);
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    fn extract_accelerator(label: &str) -> Option<char> {
        let mut chars = label.chars().peekable();
        while let Some(c) = chars.next() {
            if c == '&'
                && let Some(&next) = chars.peek()
                && next != '&'
            {
                return Some(next.to_ascii_uppercase());
            }
        }
        None
    }

    #[test]
    fn test_menu_accelerators_unique_within_popups() {
        let top_labels = [
            "ファイル(&F)",
            "編集(&E)",
            "表示・移動(&V)",
            "ドライブ(&D)",
            "ブックマーク(&B)",
            "ツール(&T)",
            "電源(&P)",
            "ヘルプ(&H)",
        ];
        let mut top_seen = HashSet::new();
        for l in top_labels {
            if let Some(acc) = extract_accelerator(l) {
                assert!(
                    top_seen.insert(acc),
                    "Duplicate top menu accelerator: {acc}"
                );
            }
        }

        let groups: &[&[MenuItemDef]] = &[
            FILE_MENU_ITEMS,
            EDIT_MENU_ITEMS,
            VIEW_MENU_ITEMS,
            SORT_MENU_ITEMS,
            TOOL_MENU_ITEMS,
            POWER_MENU_ITEMS,
            HELP_MENU_ITEMS,
        ];
        for group in groups {
            let mut seen = HashSet::new();
            for item in *group {
                if item.id != 0
                    && let Some(acc) = extract_accelerator(item.label)
                {
                    assert!(
                        seen.insert(acc),
                        "Duplicate accelerator '{acc}' in label '{}'",
                        item.label
                    );
                }
            }
        }
    }

    #[test]
    fn test_drive_cmd_id_roundtrip() {
        for i in 0..26u8 {
            let letter = (b'A' + i) as char;
            let id = drive_letter_to_cmd_id(letter).expect("valid A-Z");
            assert_eq!(id, IDM_DRIVE_BASE + i as usize);
            assert_eq!(cmd_id_to_drive_letter(id), Some(letter));

            let lower = letter.to_ascii_lowercase();
            assert_eq!(drive_letter_to_cmd_id(lower), Some(id));
        }

        assert_eq!(drive_letter_to_cmd_id('1'), None);
        assert_eq!(cmd_id_to_drive_letter(IDM_DRIVE_BASE - 1), None);
        assert_eq!(cmd_id_to_drive_letter(IDM_DRIVE_MAX + 1), None);
    }
}
