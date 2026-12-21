use std::ptr::null_mut;

use super::super::ffi::*;
use super::super::helpers::to_pcwstr;

pub(super) const IDM_FILE_OPEN: usize = 2001;
pub(super) const IDM_FILE_NEW_FOLDER: usize = 2002;
pub(super) const IDM_FILE_NEW_FILE: usize = 2003;
pub(super) const IDM_FILE_RENAME: usize = 2004;
pub(super) const IDM_FILE_DELETE_TRASH: usize = 2005;
pub(super) const IDM_FILE_DELETE_PERM: usize = 2006;
pub(super) const IDM_FILE_COPY_OPPOSITE: usize = 2007;
pub(super) const IDM_FILE_MOVE_OPPOSITE: usize = 2008;
pub(super) const IDM_FILE_PROPERTIES: usize = 2009;
pub(super) const IDM_FILE_EXIT: usize = 2010;
pub(super) const IDM_FILE_RUN_ADMIN: usize = 2011;
pub(super) const IDM_FILE_SELECTION_INFO: usize = 2012;

pub(super) const IDM_EDIT_COPY: usize = 2101;
pub(super) const IDM_EDIT_CUT: usize = 2102;
pub(super) const IDM_EDIT_PASTE: usize = 2103;
pub(super) const IDM_EDIT_SELECT_ALL: usize = 2104;
pub(super) const IDM_EDIT_COPY_PATH: usize = 2105;

pub(super) const IDM_VIEW_PARENT: usize = 2201;
pub(super) const IDM_VIEW_REFRESH: usize = 2202;
pub(super) const IDM_VIEW_ADDRESS: usize = 2203;
pub(super) const IDM_VIEW_LEFT_PANE: usize = 2204;
pub(super) const IDM_VIEW_RIGHT_PANE: usize = 2205;
pub(super) const IDM_VIEW_TOGGLE_PANE: usize = 2206;
pub(super) const IDM_VIEW_DESKTOP: usize = 2207;
pub(super) const IDM_VIEW_USER_PROFILE: usize = 2208;
pub(super) const IDM_VIEW_FILTER: usize = 2209;
pub(super) const IDM_VIEW_CLEAR_FILTER: usize = 2210;
pub(super) const IDM_VIEW_SYNC_OPPOSITE: usize = 2211;
pub(super) const IDM_VIEW_SWAP_PANES: usize = 2212;
pub(super) const IDM_VIEW_SORT_NAME: usize = 2213;
pub(super) const IDM_VIEW_SORT_SIZE: usize = 2214;
pub(super) const IDM_VIEW_SORT_MODIFIED: usize = 2215;
pub(super) const IDM_VIEW_SORT_EXT: usize = 2216;
pub(super) const IDM_VIEW_SORT_ASC: usize = 2217;
pub(super) const IDM_VIEW_SORT_DESC: usize = 2218;
pub(super) const IDM_VIEW_SHOW_HIDDEN: usize = 2219;
pub(super) const IDM_VIEW_BACK: usize = 2220;
pub(super) const IDM_VIEW_FORWARD: usize = 2221;
pub(super) const IDM_VIEW_NETWORK: usize = 2222;
pub(super) const IDM_VIEW_SHOW_HASH: usize = 2223;

pub(super) const IDM_HELP_SHORTCUTS: usize = 2301;
pub(super) const IDM_HELP_ABOUT: usize = 2302;
pub(super) const IDM_HELP_PORTAL: usize = 2303;
pub(super) const IDM_HELP_RELEASES: usize = 2304;

pub(super) const IDM_DRIVE_BASE: usize = 2400;
pub(super) const IDM_DRIVE_MAX: usize = IDM_DRIVE_BASE + 25;

pub(super) const IDM_BOOKMARK_ADD: usize = 2601;
pub(super) const IDM_BOOKMARK_REMOVE_CURRENT: usize = 2602;
pub(super) const IDM_BOOKMARK_JUMP_BASE: usize = 2700;
pub(super) const IDM_BOOKMARK_JUMP_MAX: usize = IDM_BOOKMARK_JUMP_BASE + 29;
pub(super) const IDM_BOOKMARK_DEL_BASE: usize = 2800;
pub(super) const IDM_BOOKMARK_DEL_MAX: usize = IDM_BOOKMARK_DEL_BASE + 29;

pub(super) const IDM_TOOL_POWERSHELL: usize = 2901;
pub(super) const IDM_TOOL_CMD: usize = 2902;
pub(super) const IDM_TOOL_ZIP_COMPRESS: usize = 2903;
pub(super) const IDM_TOOL_ZIP_EXTRACT: usize = 2904;
pub(super) const IDM_TOOL_CONFIRM_TRANSFER: usize = 2905;
pub(super) const IDM_TOOL_COMPLETION_SOUND: usize = 2906;

pub(super) const IDM_POWER_SLEEP: usize = 2501;
pub(super) const IDM_POWER_HIBERNATE: usize = 2502;
pub(super) const IDM_POWER_LOCK: usize = 2503;
pub(super) const IDM_POWER_SIGNOUT: usize = 2504;
pub(super) const IDM_POWER_RESTART: usize = 2505;
pub(super) const IDM_POWER_SHUTDOWN: usize = 2506;

pub(super) fn drive_letter_to_cmd_id(letter: char) -> Option<usize> {
    let upper = letter.to_ascii_uppercase();
    if upper.is_ascii_uppercase() {
        Some(IDM_DRIVE_BASE + (upper as u8 - b'A') as usize)
    } else {
        None
    }
}

pub(super) fn cmd_id_to_drive_letter(cmd_id: usize) -> Option<char> {
    if (IDM_DRIVE_BASE..=IDM_DRIVE_MAX).contains(&cmd_id) {
        Some((b'A' + (cmd_id - IDM_DRIVE_BASE) as u8) as char)
    } else {
        None
    }
}

pub(super) struct MenuItemDef {
    pub(super) id: usize,
    pub(super) label: &'static str,
}

pub(super) const FILE_MENU_ITEMS: &[MenuItemDef] = &[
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

pub(super) const EDIT_MENU_ITEMS: &[MenuItemDef] = &[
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

pub(super) const VIEW_MENU_ITEMS: &[MenuItemDef] = &[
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
    MenuItemDef {
        id: IDM_VIEW_NETWORK,
        label: "ネットワーク(&K)",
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
    MenuItemDef { id: 0, label: "" },
    MenuItemDef {
        id: IDM_VIEW_SHOW_HASH,
        label: "ハッシュ値を表示 (SHA-256等)(&C)...\tCtrl+Shift+H",
    },
];

pub(super) const SORT_MENU_ITEMS: &[MenuItemDef] = &[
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

pub(super) const HELP_MENU_ITEMS: &[MenuItemDef] = &[
    MenuItemDef {
        id: IDM_HELP_SHORTCUTS,
        label: "キーボードショートカット一覧(&K)",
    },
    MenuItemDef { id: 0, label: "" },
    MenuItemDef {
        id: IDM_HELP_PORTAL,
        label: "公開ポータルサイトを開く (GitHub Pages)(&P)",
    },
    MenuItemDef {
        id: IDM_HELP_RELEASES,
        label: "ダウンロード・リリースページを開く (GitHub)(&R)",
    },
    MenuItemDef { id: 0, label: "" },
    MenuItemDef {
        id: IDM_HELP_ABOUT,
        label: "バージョン情報(&A)",
    },
];

pub(super) const TOOL_MENU_ITEMS: &[MenuItemDef] = &[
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
    MenuItemDef {
        id: IDM_TOOL_COMPLETION_SOUND,
        label: "操作完了時に控えめな効果音を鳴らす(&S)",
    },
];

pub(super) const POWER_MENU_ITEMS: &[MenuItemDef] = &[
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

pub(super) fn append_flagged_items(h_popup: HMENU, items: &[(usize, &str, UINT)]) {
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

pub(super) fn menu_flag(enabled: bool) -> UINT {
    if enabled {
        MF_STRING
    } else {
        MF_STRING | MF_GRAYED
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
