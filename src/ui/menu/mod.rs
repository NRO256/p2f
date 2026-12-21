mod context;
mod defs;
mod dispatch;
mod dynamic;
mod state;

pub(crate) use context::show_context_menu;
pub(crate) use defs::create_main_menu_bar;
pub(crate) use dispatch::handle_menu_command;
pub(crate) use state::update_menu_states;

#[cfg(test)]
mod tests {
    use super::defs::*;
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

    #[test]
    fn test_context_menu_accelerators_unique() {
        for group in super::context::all_context_menu_label_groups() {
            let mut seen = HashSet::new();
            for label in group {
                if let Some(acc) = extract_accelerator(label) {
                    assert!(
                        seen.insert(acc),
                        "Duplicate context menu accelerator '{acc}' in label '{label}'"
                    );
                }
            }
        }
    }
}
