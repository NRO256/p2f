use std::cell::Cell;
use std::path::{Path, PathBuf};

use super::ffi::*;
use super::helpers::{encode_utf16_into, set_window_text};
use crate::fs::{self, FileEntry, SortKey};

thread_local! {
    static LISTVIEW_REPOPULATING_DEPTH: Cell<usize> = const { Cell::new(0) };
}

struct RepopulatingGuard;

impl RepopulatingGuard {
    fn enter() -> Self {
        LISTVIEW_REPOPULATING_DEPTH.with(|d| d.set(d.get() + 1));
        Self
    }
}

impl Drop for RepopulatingGuard {
    fn drop(&mut self) {
        LISTVIEW_REPOPULATING_DEPTH.with(|d| d.set(d.get().saturating_sub(1)));
    }
}

pub(crate) fn is_listview_repopulating() -> bool {
    LISTVIEW_REPOPULATING_DEPTH.with(Cell::get) > 0
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum PaneSide {
    #[default]
    Left,
    Right,
}

impl PaneSide {
    pub(crate) fn name_ja(self) -> &'static str {
        match self {
            PaneSide::Left => "左ペイン",
            PaneSide::Right => "右ペイン",
        }
    }

    pub(crate) fn opposite(self) -> Self {
        match self {
            PaneSide::Left => PaneSide::Right,
            PaneSide::Right => PaneSide::Left,
        }
    }
}

const MAX_NAV_HISTORY: usize = 50;

fn push_history_capped(stack: &mut Vec<PathBuf>, path: PathBuf) {
    if stack
        .last()
        .is_some_and(|prev| fs::paths_equal_ignore_case(prev, &path))
    {
        return;
    }
    if stack.len() >= MAX_NAV_HISTORY {
        stack.remove(0);
    }
    stack.push(path);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct ActionableSelectionInfo {
    pub count: usize,
    pub is_single_file: bool,
    pub is_single_archive: bool,
    pub has_any_file: bool,
}

pub(crate) struct Pane {
    pub current_path: PathBuf,
    pub all_entries: Vec<FileEntry>,
    pub entries: Vec<FileEntry>,
    pub filter_query: Option<String>,
    pub show_hidden: bool,
    pub sort_key: SortKey,
    pub sort_asc: bool,
    pub cursor_idx: usize,
    pub hwnd_edit: HWND,
    pub hwnd_list: HWND,
    pub last_entered_dir_name: Option<String>,
    pub history_back: Vec<PathBuf>,
    pub history_forward: Vec<PathBuf>,
    pub cached_disk_space: Option<(u64, u64)>,
}

impl Pane {
    pub(crate) fn new(initial_path: PathBuf) -> Self {
        Self {
            current_path: initial_path,
            all_entries: Vec::new(),
            entries: Vec::new(),
            filter_query: None,
            show_hidden: true,
            sort_key: SortKey::Name,
            sort_asc: true,
            cursor_idx: 0,
            hwnd_edit: 0,
            hwnd_list: 0,
            last_entered_dir_name: None,
            history_back: Vec::new(),
            history_forward: Vec::new(),
            cached_disk_space: None,
        }
    }

    pub(crate) fn load_directory(&mut self, path: &Path) -> Result<(), String> {
        let entries = fs::list_directory(path)?;
        let disk_space = if fs::is_virtual_network_path(path) {
            None
        } else {
            fs::query_disk_space(path)
        };
        self.apply_loaded_directory(path, entries, disk_space, true);
        Ok(())
    }

    pub(crate) fn apply_loaded_directory(
        &mut self,
        path: &Path,
        entries: Vec<FileEntry>,
        disk_space: Option<(u64, u64)>,
        record_history: bool,
    ) {
        if !fs::paths_equal_ignore_case(&self.current_path, path) {
            if record_history {
                push_history_capped(&mut self.history_back, self.current_path.clone());
                self.history_forward.clear();
            }
            self.filter_query = None;
        }
        self.current_path = path.to_path_buf();
        self.all_entries = entries;
        self.cached_disk_space = disk_space;

        // アドレスバーのテキストを更新
        set_window_text(self.hwnd_edit, &self.current_path.to_string_lossy());

        // フィルタを適用してListView項目を更新
        self.rebuild_visible_entries();
    }

    pub(crate) fn can_go_back(&self) -> bool {
        !self.history_back.is_empty()
    }

    pub(crate) fn can_go_forward(&self) -> bool {
        !self.history_forward.is_empty()
    }

    pub(crate) fn peek_back_target(&self) -> Option<PathBuf> {
        self.history_back.last().cloned()
    }

    pub(crate) fn peek_forward_target(&self) -> Option<PathBuf> {
        self.history_forward.last().cloned()
    }

    pub(crate) fn discard_back_target(&mut self, target: &Path) -> bool {
        if self
            .history_back
            .last()
            .is_some_and(|p| fs::paths_equal_ignore_case(p, target))
        {
            self.history_back.pop();
            return true;
        }
        false
    }

    pub(crate) fn discard_forward_target(&mut self, target: &Path) -> bool {
        if self
            .history_forward
            .last()
            .is_some_and(|p| fs::paths_equal_ignore_case(p, target))
        {
            self.history_forward.pop();
            return true;
        }
        false
    }

    pub(crate) fn commit_go_back(
        &mut self,
        target: &Path,
        entries: Vec<FileEntry>,
        disk_space: Option<(u64, u64)>,
    ) {
        let Some(popped) = self.history_back.pop() else {
            return;
        };
        let current = self.current_path.clone();
        let dest = if fs::paths_equal_ignore_case(&popped, target) {
            popped
        } else {
            target.to_path_buf()
        };
        self.apply_loaded_directory(&dest, entries, disk_space, false);
        push_history_capped(&mut self.history_forward, current);
        self.set_focus();
    }

    pub(crate) fn commit_go_forward(
        &mut self,
        target: &Path,
        entries: Vec<FileEntry>,
        disk_space: Option<(u64, u64)>,
    ) {
        let Some(popped) = self.history_forward.pop() else {
            return;
        };
        let current = self.current_path.clone();
        let dest = if fs::paths_equal_ignore_case(&popped, target) {
            popped
        } else {
            target.to_path_buf()
        };
        self.apply_loaded_directory(&dest, entries, disk_space, false);
        push_history_capped(&mut self.history_back, current);
        self.set_focus();
    }

    pub(crate) fn is_filtered(&self) -> bool {
        self.filter_query.is_some()
    }

    pub(crate) fn archive_location(&self) -> Option<fs::ArchiveLocation> {
        fs::parse_archive_location(&self.current_path)
    }

    pub(crate) fn is_in_archive(&self) -> bool {
        self.archive_location().is_some()
    }

    pub(crate) fn is_virtual_network(&self) -> bool {
        fs::is_virtual_network_path(&self.current_path)
    }

    pub(crate) fn total_actionable_count(&self) -> usize {
        self.all_entries
            .iter()
            .filter(|e| e.name != ".." && (self.show_hidden || !e.is_hidden))
            .count()
    }

    pub(crate) fn visible_actionable_count(&self) -> usize {
        self.entries.iter().filter(|e| e.name != "..").count()
    }

    pub(crate) fn apply_filter(&mut self, query: Option<String>) {
        self.filter_query = query.and_then(|q| {
            let t = q.trim().to_string();
            if t.is_empty() { None } else { Some(t) }
        });
        self.rebuild_visible_entries();
    }

    pub(crate) fn clear_filter(&mut self) -> bool {
        if self.filter_query.take().is_some() {
            self.rebuild_visible_entries();
            true
        } else {
            false
        }
    }

    pub(crate) fn rebuild_visible_entries(&mut self) {
        self.entries = fs::build_visible_entries(
            &self.all_entries,
            self.show_hidden,
            self.filter_query.as_deref(),
            self.sort_key,
            self.sort_asc,
        );
        self.populate_listview();
    }

    pub(crate) fn refresh(&mut self) -> Result<(), String> {
        let path = self.current_path.clone();
        self.load_directory(&path)
    }

    pub(crate) fn populate_listview(&mut self) {
        if self.hwnd_list == 0 {
            return;
        }
        let _repopulating_guard = RepopulatingGuard::enter();

        // 直前に親フォルダへ戻った場合、そのフォルダ名にカーソルを合わせる（大小文字非区別）
        let target_idx = self
            .last_entered_dir_name
            .take()
            .and_then(|target_name| {
                self.entries
                    .iter()
                    .position(|e| fs::components_equal_ignore_case(&e.name, &target_name))
            })
            .unwrap_or(0);

        unsafe {
            // ちらつき防止のため再描画を一時停止
            SendMessageW(self.hwnd_list, WM_SETREDRAW, 0, 0);
            SendMessageW(self.hwnd_list, LVM_DELETEALLITEMS, 0, 0);
            SendMessageW(self.hwnd_list, LVM_SETITEMCOUNT, self.entries.len(), 0);

            let mut buf: Vec<u16> = Vec::with_capacity(128);
            let mut size_buf = String::with_capacity(24);

            for (idx, entry) in self.entries.iter().enumerate() {
                let name_ptr = encode_utf16_into(&entry.name, &mut buf);
                let lv_item = LVITEMW {
                    mask: LVIF_TEXT,
                    iItem: idx as i32,
                    iSubItem: 0,
                    pszText: name_ptr,
                    ..Default::default()
                };

                SendMessageW(
                    self.hwnd_list,
                    LVM_INSERTITEMW,
                    0,
                    &raw const lv_item as LPARAM,
                );

                // サブアイテム1: サイズ（既存のStringバッファを再利用）
                let (size_str, attr_text): (&str, &str) = if entry.attr_str == "<PC>" {
                    ("<PC>", "")
                } else if entry.attr_str == "<共有>" {
                    ("<共有>", if entry.is_hidden { "H" } else { "" })
                } else if entry.is_dir {
                    let attr = if entry.name == ".." {
                        ""
                    } else {
                        entry.attr_str.as_str()
                    };
                    ("<DIR>", attr)
                } else {
                    fs::format_size_into(entry.size, &mut size_buf);
                    (&size_buf, entry.attr_str.as_str())
                };

                let sub_texts = [size_str, entry.modified_str.as_str(), attr_text];
                for (sub_offset, text) in sub_texts.iter().enumerate() {
                    let sub_ptr = encode_utf16_into(text, &mut buf);
                    let lv_sub = LVITEMW {
                        mask: LVIF_TEXT,
                        iItem: idx as i32,
                        iSubItem: (sub_offset + 1) as i32,
                        pszText: sub_ptr,
                        ..Default::default()
                    };
                    SendMessageW(self.hwnd_list, LVM_SETITEMW, 0, &raw const lv_sub as LPARAM);
                }
            }

            // 再描画再開
            SendMessageW(self.hwnd_list, WM_SETREDRAW, 1, 0);
            InvalidateRect(self.hwnd_list, std::ptr::null(), 1);
            UpdateWindow(self.hwnd_list);

            // 描画再開後に項目が存在すれば選択・フォーカス状態を設定
            if !self.entries.is_empty() {
                let clamped = if target_idx < self.entries.len() {
                    target_idx
                } else {
                    0
                };
                self.cursor_idx = clamped;
                self.select_item(clamped);
            } else {
                self.cursor_idx = 0;
            }
        }
    }

    pub(crate) fn select_item(&self, idx: usize) {
        if self.hwnd_list == 0 || idx >= self.entries.len() {
            return;
        }
        unsafe {
            let item_state = LVITEMW {
                state: LVIS_SELECTED | LVIS_FOCUSED,
                stateMask: LVIS_SELECTED | LVIS_FOCUSED,
                ..Default::default()
            };
            SendMessageW(
                self.hwnd_list,
                LVM_SETITEMSTATE,
                idx,
                &raw const item_state as LPARAM,
            );
            SendMessageW(self.hwnd_list, LVM_ENSUREVISIBLE, idx, 0);
        }
    }

    fn next_listview_item(&self, start: isize, flags: i32) -> Option<usize> {
        let idx = unsafe {
            SendMessageW(
                self.hwnd_list,
                LVM_GETNEXTITEM,
                start as usize,
                flags as LPARAM,
            )
        };
        if idx >= 0 && (idx as usize) < self.entries.len() {
            Some(idx as usize)
        } else {
            None
        }
    }

    pub(crate) fn selected_count(&self) -> usize {
        if self.hwnd_list == 0 || self.entries.is_empty() {
            return 0;
        }
        unsafe { SendMessageW(self.hwnd_list, LVM_GETSELECTEDCOUNT, 0, 0).max(0) as usize }
    }

    pub(crate) fn first_selected_entry(&self) -> Option<&FileEntry> {
        if self.hwnd_list == 0 || self.entries.is_empty() {
            return None;
        }
        self.next_listview_item(-1, LVNI_SELECTED)
            .map(|idx| &self.entries[idx])
    }

    pub(crate) fn get_selected_entry(&self) -> Option<&FileEntry> {
        if self.hwnd_list == 0 || self.entries.is_empty() {
            return None;
        }

        self.next_listview_item(-1, LVNI_FOCUSED)
            .or_else(|| self.next_listview_item(-1, LVNI_SELECTED))
            .map(|idx| &self.entries[idx])
            .or_else(|| self.entries.get(self.cursor_idx))
    }

    fn visit_actionable_selected<'a>(&'a self, mut f: impl FnMut(&'a FileEntry)) {
        if self.hwnd_list == 0 || self.entries.is_empty() {
            return;
        }
        let mut idx: isize = -1;
        while let Some(uidx) = self.next_listview_item(idx, LVNI_SELECTED) {
            let entry = &self.entries[uidx];
            if entry.name != ".." {
                f(entry);
            }
            idx = uidx as isize;
        }
    }

    pub(crate) fn get_actionable_selected_entries(&self) -> Vec<&FileEntry> {
        let mut result = Vec::new();
        self.visit_actionable_selected(|entry| result.push(entry));
        result
    }

    /// ".." を除いた選択状態の概要を 1 回の走査・ヒープ確保なしで返す。
    pub(crate) fn actionable_selection_info(&self) -> ActionableSelectionInfo {
        let mut count = 0usize;
        let mut first_is_file = false;
        let mut first_is_archive = false;
        let mut has_any_file = false;
        self.visit_actionable_selected(|entry| {
            if !entry.is_dir {
                has_any_file = true;
            }
            if count == 0 {
                first_is_file = !entry.is_dir;
                first_is_archive = !entry.is_dir && fs::is_extractable_archive_name(&entry.name);
            }
            count += 1;
        });
        ActionableSelectionInfo {
            count,
            is_single_file: count == 1 && first_is_file,
            is_single_archive: count == 1 && first_is_archive,
            has_any_file,
        }
    }

    pub(crate) fn selected_summary(&self) -> (usize, usize, u64) {
        let mut files = 0usize;
        let mut dirs = 0usize;
        let mut bytes = 0u64;
        self.visit_actionable_selected(|entry| {
            if entry.is_dir {
                dirs += 1;
            } else {
                files += 1;
                bytes = bytes.saturating_add(entry.size);
            }
        });
        (files, dirs, bytes)
    }

    pub(crate) fn select_all(&self) {
        if self.hwnd_list == 0 || self.entries.is_empty() {
            return;
        }
        unsafe {
            let sel_state = LVITEMW {
                state: LVIS_SELECTED,
                stateMask: LVIS_SELECTED,
                ..Default::default()
            };
            SendMessageW(
                self.hwnd_list,
                LVM_SETITEMSTATE,
                (-1isize) as usize,
                &raw const sel_state as LPARAM,
            );
            // 親フォルダ移動項目("..")は全選択の対象外とする
            if let Some(first) = self.entries.first()
                && first.name == ".."
            {
                let unsel_state = LVITEMW {
                    state: 0,
                    stateMask: LVIS_SELECTED,
                    ..Default::default()
                };
                SendMessageW(
                    self.hwnd_list,
                    LVM_SETITEMSTATE,
                    0,
                    &raw const unsel_state as LPARAM,
                );
            }
        }
    }

    pub(crate) fn toggle_select_and_advance(&mut self) {
        if self.hwnd_list == 0 || self.entries.is_empty() {
            return;
        }
        let cur_idx = self
            .next_listview_item(-1, LVNI_FOCUSED)
            .unwrap_or_else(|| self.cursor_idx.min(self.entries.len() - 1));

        if self.entries[cur_idx].name != ".." {
            unsafe {
                let state_bits = SendMessageW(
                    self.hwnd_list,
                    LVM_GETITEMSTATE,
                    cur_idx,
                    LVIS_SELECTED as LPARAM,
                ) as UINT;
                let new_sel = if (state_bits & LVIS_SELECTED) != 0 {
                    0
                } else {
                    LVIS_SELECTED
                };
                let item_state = LVITEMW {
                    state: new_sel,
                    stateMask: LVIS_SELECTED,
                    ..Default::default()
                };
                SendMessageW(
                    self.hwnd_list,
                    LVM_SETITEMSTATE,
                    cur_idx,
                    &raw const item_state as LPARAM,
                );
            }
        }

        let next_idx = (cur_idx + 1).min(self.entries.len() - 1);
        if next_idx != cur_idx {
            unsafe {
                let unfocus = LVITEMW {
                    state: 0,
                    stateMask: LVIS_FOCUSED,
                    ..Default::default()
                };
                SendMessageW(
                    self.hwnd_list,
                    LVM_SETITEMSTATE,
                    cur_idx,
                    &raw const unfocus as LPARAM,
                );
                let focus_next = LVITEMW {
                    state: LVIS_FOCUSED,
                    stateMask: LVIS_FOCUSED,
                    ..Default::default()
                };
                SendMessageW(
                    self.hwnd_list,
                    LVM_SETITEMSTATE,
                    next_idx,
                    &raw const focus_next as LPARAM,
                );
                SendMessageW(self.hwnd_list, LVM_ENSUREVISIBLE, next_idx, 0);
            }
            self.cursor_idx = next_idx;
        }
    }

    pub(crate) fn sync_sort_header(&self) {
        if self.hwnd_list == 0 {
            return;
        }
        let hwnd_header = unsafe { SendMessageW(self.hwnd_list, LVM_GETHEADER, 0, 0) as HWND };
        if hwnd_header == 0 {
            return;
        }
        let sort_col: Option<usize> = match self.sort_key {
            SortKey::Name => Some(0),
            SortKey::Size => Some(1),
            SortKey::Modified => Some(2),
            SortKey::Extension => None,
        };
        let sort_flag = if self.sort_asc {
            HDF_SORTUP
        } else {
            HDF_SORTDOWN
        };
        for col in 0..4usize {
            let mut item = HDITEMW {
                mask: HDI_FORMAT,
                ..Default::default()
            };
            unsafe {
                if SendMessageW(hwnd_header, HDM_GETITEMW, col, &raw mut item as LPARAM) != 0 {
                    item.fmt &= !(HDF_SORTUP | HDF_SORTDOWN);
                    if sort_col == Some(col) {
                        item.fmt |= sort_flag;
                    }
                    SendMessageW(hwnd_header, HDM_SETITEMW, col, &raw const item as LPARAM);
                }
            }
        }
    }

    pub(crate) fn set_focus(&self) {
        if self.hwnd_list != 0 {
            unsafe {
                SetFocus(self.hwnd_list);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{MAX_NAV_HISTORY, push_history_capped};
    use std::path::PathBuf;

    #[test]
    fn test_push_history_capped_dedup_and_limit() {
        let mut stack = Vec::new();
        push_history_capped(&mut stack, PathBuf::from("C:\\Work"));
        push_history_capped(&mut stack, PathBuf::from("c:\\work"));
        assert_eq!(stack.len(), 1);

        for i in 0..(MAX_NAV_HISTORY + 10) {
            push_history_capped(&mut stack, PathBuf::from(format!("C:\\Dir{i}")));
        }
        assert_eq!(stack.len(), MAX_NAV_HISTORY);
        assert_eq!(
            stack.last(),
            Some(&PathBuf::from(format!("C:\\Dir{}", MAX_NAV_HISTORY + 9)))
        );
    }

    #[test]
    fn test_visible_actionable_count_excludes_parent_entry() {
        use super::Pane;
        use crate::fs::FileEntry;

        let mut pane = Pane::new(PathBuf::from("C:\\Work"));
        pane.all_entries = vec![
            FileEntry::new_parent_dir(PathBuf::from("C:\\")),
            FileEntry {
                name: "alpha.txt".to_string(),
                path: PathBuf::from("C:\\Work\\alpha.txt"),
                ..Default::default()
            },
            FileEntry {
                name: "beta.txt".to_string(),
                path: PathBuf::from("C:\\Work\\beta.txt"),
                ..Default::default()
            },
        ];
        pane.rebuild_visible_entries();
        assert_eq!(pane.entries.len(), 3);
        assert_eq!(pane.total_actionable_count(), 2);
        assert_eq!(pane.visible_actionable_count(), 2);

        pane.apply_filter(Some("alpha".to_string()));
        assert_eq!(pane.visible_actionable_count(), 1);
    }

    #[test]
    fn test_discard_invalid_history_targets() {
        use super::Pane;
        use std::path::Path;

        let mut pane = Pane::new(PathBuf::from(r"C:\Current"));
        pane.history_back = vec![PathBuf::from(r"C:\Valid"), PathBuf::from(r"C:\Deleted")];
        pane.history_forward = vec![
            PathBuf::from(r"C:\NextValid"),
            PathBuf::from(r"C:\MissingFwd"),
        ];

        // 一致しないパスは除去しない
        assert!(!pane.discard_back_target(Path::new(r"C:\Other")));
        assert_eq!(pane.history_back.len(), 2);

        // 大文字小文字を無視して末尾の無効パスを除去し、次の有効パスへ進める
        assert!(pane.discard_back_target(Path::new(r"c:\deleted")));
        assert_eq!(pane.peek_back_target(), Some(PathBuf::from(r"C:\Valid")));

        assert!(pane.discard_forward_target(Path::new(r"C:\MISSINGFWD")));
        assert_eq!(
            pane.peek_forward_target(),
            Some(PathBuf::from(r"C:\NextValid"))
        );
    }
}
