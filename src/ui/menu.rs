use std::ptr::null_mut;

use super::actions;
use super::ffi::*;
use super::helpers::to_pcwstr;
use super::pane::PaneSide;
use super::state::{with_state, with_state_mut};
use super::wndproc::handle_item_activated;

pub const IDM_FILE_OPEN: usize = 2001;
pub const IDM_FILE_NEW_FOLDER: usize = 2002;
pub const IDM_FILE_NEW_FILE: usize = 2003;
pub const IDM_FILE_RENAME: usize = 2004;
pub const IDM_FILE_DELETE_TRASH: usize = 2005;
pub const IDM_FILE_DELETE_PERM: usize = 2006;
pub const IDM_FILE_COPY_OPPOSITE: usize = 2007;
pub const IDM_FILE_MOVE_OPPOSITE: usize = 2008;
pub const IDM_FILE_PROPERTIES: usize = 2009;
pub const IDM_FILE_EXIT: usize = 2010;
pub const IDM_FILE_RUN_ADMIN: usize = 2011;

pub const IDM_EDIT_COPY: usize = 2101;
pub const IDM_EDIT_CUT: usize = 2102;
pub const IDM_EDIT_PASTE: usize = 2103;
pub const IDM_EDIT_SELECT_ALL: usize = 2104;

pub const IDM_VIEW_PARENT: usize = 2201;
pub const IDM_VIEW_REFRESH: usize = 2202;
pub const IDM_VIEW_ADDRESS: usize = 2203;
pub const IDM_VIEW_LEFT_PANE: usize = 2204;
pub const IDM_VIEW_RIGHT_PANE: usize = 2205;
pub const IDM_VIEW_TOGGLE_PANE: usize = 2206;
pub const IDM_VIEW_DESKTOP: usize = 2207;
pub const IDM_VIEW_USER_PROFILE: usize = 2208;

pub const IDM_HELP_SHORTCUTS: usize = 2301;
pub const IDM_HELP_ABOUT: usize = 2302;

pub const IDM_DRIVE_BASE: usize = 2400;
pub const IDM_DRIVE_MAX: usize = IDM_DRIVE_BASE + 25;

pub const IDM_POWER_SLEEP: usize = 2501;
pub const IDM_POWER_HIBERNATE: usize = 2502;
pub const IDM_POWER_LOCK: usize = 2503;
pub const IDM_POWER_SIGNOUT: usize = 2504;
pub const IDM_POWER_RESTART: usize = 2505;
pub const IDM_POWER_SHUTDOWN: usize = 2506;

pub fn drive_letter_to_cmd_id(letter: char) -> Option<usize> {
    let upper = letter.to_ascii_uppercase();
    if upper.is_ascii_uppercase() {
        Some(IDM_DRIVE_BASE + (upper as u8 - b'A') as usize)
    } else {
        None
    }
}

pub fn cmd_id_to_drive_letter(cmd_id: usize) -> Option<char> {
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
    MenuItemDef { id: IDM_FILE_OPEN, label: "開く / 実行(&O)\tEnter" },
    MenuItemDef { id: IDM_FILE_RUN_ADMIN, label: "管理者として実行(&A)" },
    MenuItemDef { id: IDM_FILE_NEW_FOLDER, label: "新規フォルダ(&N)\tF7" },
    MenuItemDef { id: IDM_FILE_NEW_FILE, label: "新規ファイル(&T)\tShift+F7" },
    MenuItemDef { id: 0, label: "" },
    MenuItemDef { id: IDM_FILE_RENAME, label: "名前の変更(&M)\tF2" },
    MenuItemDef { id: IDM_FILE_DELETE_TRASH, label: "ごみ箱へ移動(&D)\tDel" },
    MenuItemDef { id: IDM_FILE_DELETE_PERM, label: "完全に削除(&X)\tShift+Del" },
    MenuItemDef { id: 0, label: "" },
    MenuItemDef { id: IDM_FILE_COPY_OPPOSITE, label: "反対ペインへコピー(&C)\tF5" },
    MenuItemDef { id: IDM_FILE_MOVE_OPPOSITE, label: "反対ペインへ移動(&V)\tF6" },
    MenuItemDef { id: 0, label: "" },
    MenuItemDef { id: IDM_FILE_PROPERTIES, label: "プロパティ(&R)" },
    MenuItemDef { id: IDM_FILE_EXIT, label: "終了(&Q)\tAlt+F4" },
];

const EDIT_MENU_ITEMS: &[MenuItemDef] = &[
    MenuItemDef { id: IDM_EDIT_COPY, label: "コピー(&C)\tCtrl+C" },
    MenuItemDef { id: IDM_EDIT_CUT, label: "切り取り(&X)\tCtrl+X" },
    MenuItemDef { id: IDM_EDIT_PASTE, label: "貼り付け(&P)\tCtrl+V" },
    MenuItemDef { id: 0, label: "" },
    MenuItemDef { id: IDM_EDIT_SELECT_ALL, label: "すべて選択(&A)\tCtrl+A" },
];

const VIEW_MENU_ITEMS: &[MenuItemDef] = &[
    MenuItemDef { id: IDM_VIEW_PARENT, label: "親フォルダへ(&U)\tAlt+↑ / BackSpace" },
    MenuItemDef { id: IDM_VIEW_DESKTOP, label: "デスクトップ(&D)" },
    MenuItemDef { id: IDM_VIEW_USER_PROFILE, label: "ユーザーフォルダ(&P)" },
    MenuItemDef { id: 0, label: "" },
    MenuItemDef { id: IDM_VIEW_REFRESH, label: "最新の情報に更新(&R)\tCtrl+R" },
    MenuItemDef { id: IDM_VIEW_ADDRESS, label: "アドレス欄へ移動(&A)\tCtrl+L" },
    MenuItemDef { id: 0, label: "" },
    MenuItemDef { id: IDM_VIEW_LEFT_PANE, label: "左ペインへ(&1)\tAlt+1" },
    MenuItemDef { id: IDM_VIEW_RIGHT_PANE, label: "右ペインへ(&2)\tAlt+2" },
    MenuItemDef { id: IDM_VIEW_TOGGLE_PANE, label: "ペイン切り替え(&W)\tTab" },
];

const HELP_MENU_ITEMS: &[MenuItemDef] = &[
    MenuItemDef { id: IDM_HELP_SHORTCUTS, label: "キーボードショートカット一覧(&K)" },
    MenuItemDef { id: IDM_HELP_ABOUT, label: "バージョン情報(&A)" },
];

const POWER_MENU_ITEMS: &[MenuItemDef] = &[
    MenuItemDef { id: IDM_POWER_SLEEP, label: "スリープ(&S)" },
    MenuItemDef { id: IDM_POWER_HIBERNATE, label: "休止状態(&H)" },
    MenuItemDef { id: 0, label: "" },
    MenuItemDef { id: IDM_POWER_LOCK, label: "ロック(&L)" },
    MenuItemDef { id: IDM_POWER_SIGNOUT, label: "サインアウト(&O)" },
    MenuItemDef { id: 0, label: "" },
    MenuItemDef { id: IDM_POWER_RESTART, label: "再起動(&R)" },
    MenuItemDef { id: IDM_POWER_SHUTDOWN, label: "シャットダウン(&U)" },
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

pub fn create_main_menu_bar(hwnd: HWND) -> (HMENU, HMENU) {
    unsafe {
        let h_menubar = CreateMenu();
        if h_menubar == 0 {
            return (0, 0);
        }

        let popups_before: [(&str, &[MenuItemDef]); 3] = [
            ("ファイル(&F)", FILE_MENU_ITEMS),
            ("編集(&E)", EDIT_MENU_ITEMS),
            ("表示・移動(&V)", VIEW_MENU_ITEMS),
        ];

        for (title, items) in popups_before {
            let h_popup = CreatePopupMenu();
            if h_popup != 0 {
                append_menu_items(h_popup, items);
                let title_w = to_pcwstr(title);
                AppendMenuW(h_menubar, MF_POPUP, h_popup as usize, title_w.as_ptr());
            }
        }

        let h_drive_menu = CreatePopupMenu();
        if h_drive_menu != 0 {
            let title_w = to_pcwstr("ドライブ(&D)");
            AppendMenuW(h_menubar, MF_POPUP, h_drive_menu as usize, title_w.as_ptr());
        }

        let h_power = CreatePopupMenu();
        if h_power != 0 {
            append_menu_items(h_power, POWER_MENU_ITEMS);
            let title_w = to_pcwstr("電源(&P)");
            AppendMenuW(h_menubar, MF_POPUP, h_power as usize, title_w.as_ptr());
        }

        let h_help = CreatePopupMenu();
        if h_help != 0 {
            append_menu_items(h_help, HELP_MENU_ITEMS);
            let title_w = to_pcwstr("ヘルプ(&H)");
            AppendMenuW(h_menubar, MF_POPUP, h_help as usize, title_w.as_ptr());
        }

        SetMenu(hwnd, h_menubar);
        (h_menubar, h_drive_menu)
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

fn rebuild_drive_menu(h_popup: HMENU) {
    unsafe {
        while GetMenuItemCount(h_popup) > 0 {
            if DeleteMenu(h_popup, 0, MF_BYPOSITION) == 0 {
                break;
            }
        }
    }

    let current_letter = with_state(|state| {
        current_drive_letter(&state.active_pane().current_path)
    })
    .flatten();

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
        let label = if drive.label.is_empty() {
            format!("&{}: ({})", drive.letter, drive.kind_label)
        } else {
            format!("&{}: {} ({})", drive.letter, drive.label, drive.kind_label)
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

pub fn update_menu_states(h_popup: HMENU) {
    let is_drive_menu = with_state(|state| state.h_drive_menu == h_popup).unwrap_or(false);
    if is_drive_menu {
        rebuild_drive_menu(h_popup);
        return;
    }

    let mut has_selection = false;
    let mut actionable_count = 0usize;
    let mut is_single_file = false;
    let mut has_any_selectable = false;
    let mut has_clipboard = false;
    let mut has_parent = false;

    with_state(|state| {
        let active = state.active_pane();
        has_selection = active.get_selected_entry().is_some();
        let actionable = active.get_actionable_selected_entries();
        actionable_count = actionable.len();
        is_single_file = actionable_count == 1 && !actionable[0].is_dir;
        has_any_selectable = active.entries.iter().any(|e| e.name != "..");
        has_clipboard = !state.clipboard_paths.is_empty();
        has_parent = active.current_path.parent().is_some();
    });

    let has_actionable = actionable_count > 0;
    let is_single_actionable = actionable_count == 1;

    let set_enabled = |id: usize, enabled: bool| {
        let flag = if enabled { MF_ENABLED } else { MF_GRAYED };
        unsafe {
            EnableMenuItem(h_popup, id as UINT, MF_BYCOMMAND | flag);
        }
    };

    set_enabled(IDM_FILE_OPEN, has_selection);
    set_enabled(IDM_FILE_RUN_ADMIN, is_single_file);
    set_enabled(IDM_FILE_RENAME, is_single_actionable);
    set_enabled(IDM_FILE_DELETE_TRASH, has_actionable);
    set_enabled(IDM_FILE_DELETE_PERM, has_actionable);
    set_enabled(IDM_FILE_COPY_OPPOSITE, has_actionable);
    set_enabled(IDM_FILE_MOVE_OPPOSITE, has_actionable);
    set_enabled(IDM_FILE_PROPERTIES, is_single_actionable);

    set_enabled(IDM_EDIT_COPY, has_actionable);
    set_enabled(IDM_EDIT_CUT, has_actionable);
    set_enabled(IDM_EDIT_PASTE, has_clipboard);
    set_enabled(IDM_EDIT_SELECT_ALL, has_any_selectable);

    set_enabled(IDM_VIEW_PARENT, has_parent);
}

pub fn show_context_menu(hwnd_main: HWND, side: PaneSide, x: i32, y: i32) {
    let mut actionable_count = 0usize;
    let mut is_single_file = false;
    let mut is_parent_dotdot = false;
    let mut has_clipboard = false;

    with_state(|state| {
        let pane = match side {
            PaneSide::Left => &state.left_pane,
            PaneSide::Right => &state.right_pane,
        };
        let actionable = pane.get_actionable_selected_entries();
        actionable_count = actionable.len();
        is_single_file = actionable_count == 1 && !actionable[0].is_dir;
        if actionable_count == 0
            && let Some(entry) = pane.get_selected_entry()
            && entry.name == ".."
        {
            is_parent_dotdot = true;
        }
        has_clipboard = !state.clipboard_paths.is_empty();
    });

    unsafe {
        let h_popup = CreatePopupMenu();
        if h_popup == 0 {
            return;
        }

        let paste_flag = if has_clipboard {
            MF_STRING
        } else {
            MF_STRING | MF_GRAYED
        };

        if actionable_count > 0 {
            let single_flag = if actionable_count == 1 {
                MF_STRING
            } else {
                MF_STRING | MF_GRAYED
            };
            let admin_flag = if is_single_file {
                MF_STRING
            } else {
                MF_STRING | MF_GRAYED
            };
            let items: &[(usize, &str, UINT)] = &[
                (IDM_FILE_OPEN, "開く / 実行(&O)", MF_STRING),
                (IDM_FILE_RUN_ADMIN, "管理者として実行(&A)", admin_flag),
                (0, "", MF_SEPARATOR),
                (IDM_EDIT_COPY, "コピー(&C)", MF_STRING),
                (IDM_EDIT_CUT, "切り取り(&X)", MF_STRING),
                (IDM_EDIT_PASTE, "貼り付け(&P)", paste_flag),
                (0, "", MF_SEPARATOR),
                (IDM_FILE_COPY_OPPOSITE, "反対ペインへコピー(&K)", MF_STRING),
                (IDM_FILE_MOVE_OPPOSITE, "反対ペインへ移動(&M)", MF_STRING),
                (0, "", MF_SEPARATOR),
                (IDM_FILE_RENAME, "名前の変更(&N)", single_flag),
                (IDM_FILE_DELETE_TRASH, "ごみ箱へ移動(&D)", MF_STRING),
                (IDM_FILE_DELETE_PERM, "完全に削除(&Z)", MF_STRING),
                (0, "", MF_SEPARATOR),
                (IDM_FILE_PROPERTIES, "プロパティ(&R)", single_flag),
            ];
            for &(id, label, flag) in items {
                if id == 0 {
                    AppendMenuW(h_popup, MF_SEPARATOR, 0, null_mut());
                } else {
                    let w = to_pcwstr(label);
                    AppendMenuW(h_popup, flag, id, w.as_ptr());
                }
            }
        } else {
            if is_parent_dotdot {
                let w = to_pcwstr("開く(&O)");
                AppendMenuW(h_popup, MF_STRING, IDM_FILE_OPEN, w.as_ptr());
                AppendMenuW(h_popup, MF_SEPARATOR, 0, null_mut());
            }
            let paste_w = to_pcwstr("貼り付け(&P)");
            AppendMenuW(h_popup, paste_flag, IDM_EDIT_PASTE, paste_w.as_ptr());
            AppendMenuW(h_popup, MF_SEPARATOR, 0, null_mut());
            let new_dir_w = to_pcwstr("新規フォルダ(&N)");
            AppendMenuW(h_popup, MF_STRING, IDM_FILE_NEW_FOLDER, new_dir_w.as_ptr());
            let new_file_w = to_pcwstr("新規ファイル(&T)");
            AppendMenuW(h_popup, MF_STRING, IDM_FILE_NEW_FILE, new_file_w.as_ptr());
            AppendMenuW(h_popup, MF_SEPARATOR, 0, null_mut());
            let ref_w = to_pcwstr("最新の情報に更新(&R)");
            AppendMenuW(h_popup, MF_STRING, IDM_VIEW_REFRESH, ref_w.as_ptr());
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

pub fn handle_menu_command(hwnd_main: HWND, cmd_id: usize) {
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
        IDM_FILE_COPY_OPPOSITE => actions::action_copy_to_opposite(),
        IDM_FILE_MOVE_OPPOSITE => actions::action_move_to_opposite(),
        IDM_FILE_PROPERTIES => actions::action_properties(),
        IDM_FILE_EXIT => unsafe {
            DestroyWindow(hwnd_main);
        },
        IDM_EDIT_COPY => actions::action_copy_selection(),
        IDM_EDIT_CUT => actions::action_cut_selection(),
        IDM_EDIT_PASTE => actions::action_paste(),
        IDM_EDIT_SELECT_ALL => actions::action_select_all(),
        IDM_VIEW_PARENT => actions::action_go_parent(),
        IDM_VIEW_DESKTOP => actions::action_go_desktop(),
        IDM_VIEW_USER_PROFILE => actions::action_go_user_profile(),
        IDM_VIEW_REFRESH => actions::action_refresh(),
        IDM_VIEW_ADDRESS => actions::action_focus_address(),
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
        IDM_POWER_SLEEP => actions::action_power_sleep(),
        IDM_POWER_HIBERNATE => actions::action_power_hibernate(),
        IDM_POWER_LOCK => actions::action_power_lock(),
        IDM_POWER_SIGNOUT => actions::action_power_sign_out(),
        IDM_POWER_RESTART => actions::action_power_restart(),
        IDM_POWER_SHUTDOWN => actions::action_power_shutdown(),
        id @ IDM_DRIVE_BASE..=IDM_DRIVE_MAX => {
            if let Some(letter) = cmd_id_to_drive_letter(id) {
                actions::action_switch_drive(letter);
            }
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
            "電源(&P)",
            "ヘルプ(&H)",
        ];
        let mut top_seen = HashSet::new();
        for l in top_labels {
            if let Some(acc) = extract_accelerator(l) {
                assert!(top_seen.insert(acc), "Duplicate top menu accelerator: {acc}");
            }
        }

        let groups: &[&[MenuItemDef]] = &[
            FILE_MENU_ITEMS,
            EDIT_MENU_ITEMS,
            VIEW_MENU_ITEMS,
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
