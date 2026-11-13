use std::path::{Path, PathBuf};

use crate::fs::{self, FileEntry};
use super::ffi::*;
use super::helpers::{encode_utf16_into, show_error_dialog, to_pcwstr};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PaneSide {
    Left,
    Right,
}

impl PaneSide {
    pub fn name_ja(&self) -> &'static str {
        match self {
            PaneSide::Left => "左ペイン",
            PaneSide::Right => "右ペイン",
        }
    }
}

pub struct Pane {
    #[allow(dead_code)]
    pub side: PaneSide,
    pub current_path: PathBuf,
    pub entries: Vec<FileEntry>,
    pub cursor_idx: usize,
    pub hwnd_edit: HWND,
    pub hwnd_list: HWND,
    pub last_entered_dir_name: Option<String>,
}

impl Pane {
    pub fn new(side: PaneSide, initial_path: PathBuf) -> Self {
        Self {
            side,
            current_path: initial_path,
            entries: Vec::new(),
            cursor_idx: 0,
            hwnd_edit: 0,
            hwnd_list: 0,
            last_entered_dir_name: None,
        }
    }

    pub fn load_directory(&mut self, path: &Path) -> Result<(), String> {
        let entries = fs::list_directory(path)?;
        self.current_path = path.to_path_buf();
        self.entries = entries;

        // アドレスバーのテキストを更新
        let path_str = self.current_path.to_string_lossy().to_string();
        let path_w = to_pcwstr(&path_str);
        if self.hwnd_edit != 0 {
            unsafe {
                SendMessageW(self.hwnd_edit, WM_SETTEXT, 0, path_w.as_ptr() as LPARAM);
            }
        }

        // ListView項目を更新
        self.populate_listview();

        Ok(())
    }

    pub fn refresh(&mut self) -> Result<(), String> {
        let path = self.current_path.clone();
        self.load_directory(&path)
    }

    pub fn go_parent(&mut self) {
        let current = self.current_path.clone();
        if let Some(parent) = current.parent() {
            self.last_entered_dir_name = current
                .file_name()
                .map(|n| n.to_string_lossy().to_string());
            let p = parent.to_path_buf();
            if let Err(e) = self.load_directory(&p) {
                show_error_dialog("フォルダ移動エラー", &e);
            } else {
                self.set_focus();
            }
        }
    }

    pub fn populate_listview(&mut self) {
        if self.hwnd_list == 0 {
            return;
        }

        unsafe {
            // ちらつき防止のため再描画を一時停止
            SendMessageW(self.hwnd_list, WM_SETREDRAW, 0, 0);
            SendMessageW(self.hwnd_list, LVM_DELETEALLITEMS, 0, 0);

            let mut target_idx = 0;

            // 直前に親フォルダへ戻った場合、そのフォルダ名にカーソルを合わせる
            if let Some(ref target_name) = self.last_entered_dir_name {
                for (idx, entry) in self.entries.iter().enumerate() {
                    if &entry.name == target_name {
                        target_idx = idx;
                        break;
                    }
                }
            }
            self.last_entered_dir_name = None;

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

                // サブアイテム1: サイズ
                size_buf.clear();
                let size_str: &str = if entry.is_dir {
                    if entry.name == ".." { "" } else { "<DIR>" }
                } else {
                    size_buf = fs::format_size(entry.size);
                    &size_buf
                };

                let sub_texts = [size_str, entry.modified_str.as_str(), entry.attr_str.as_str()];
                for (sub_offset, text) in sub_texts.iter().enumerate() {
                    let sub_ptr = encode_utf16_into(text, &mut buf);
                    let lv_sub = LVITEMW {
                        mask: LVIF_TEXT,
                        iItem: idx as i32,
                        iSubItem: (sub_offset + 1) as i32,
                        pszText: sub_ptr,
                        ..Default::default()
                    };
                    SendMessageW(
                        self.hwnd_list,
                        LVM_SETITEMW,
                        0,
                        &raw const lv_sub as LPARAM,
                    );
                }
            }

            // 再描画再開
            SendMessageW(self.hwnd_list, WM_SETREDRAW, 1, 0);
            InvalidateRect(self.hwnd_list, std::ptr::null(), 1);
            UpdateWindow(self.hwnd_list);

            // 描画再開後に項目が存在すれば選択・フォーカス状態を設定
            if !self.entries.is_empty() {
                if target_idx >= self.entries.len() {
                    target_idx = 0;
                }
                self.cursor_idx = target_idx;
                self.select_item(target_idx);
            }
        }
    }

    pub fn select_item(&self, idx: usize) {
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

    pub fn get_selected_entry(&self) -> Option<&FileEntry> {
        let count = unsafe { SendMessageW(self.hwnd_list, LVM_GETITEMCOUNT, 0, 0) } as usize;
        if count == 0 {
            return None;
        }

        let sel_idx = unsafe {
            let focused = SendMessageW(
                self.hwnd_list,
                LVM_GETNEXTITEM,
                (-1isize) as usize,
                LVNI_FOCUSED as LPARAM,
            );
            if focused >= 0 {
                focused
            } else {
                SendMessageW(
                    self.hwnd_list,
                    LVM_GETNEXTITEM,
                    (-1isize) as usize,
                    LVNI_SELECTED as LPARAM,
                )
            }
        };
        if sel_idx >= 0 && (sel_idx as usize) < self.entries.len() {
            Some(&self.entries[sel_idx as usize])
        } else if self.cursor_idx < self.entries.len() {
            Some(&self.entries[self.cursor_idx])
        } else {
            None
        }
    }

    pub fn get_selected_entries(&self) -> Vec<&FileEntry> {
        let mut result = Vec::new();
        if self.hwnd_list == 0 || self.entries.is_empty() {
            return result;
        }
        let mut idx: isize = -1;
        loop {
            idx = unsafe {
                SendMessageW(
                    self.hwnd_list,
                    LVM_GETNEXTITEM,
                    idx as usize,
                    LVNI_SELECTED as LPARAM,
                )
            };
            if idx < 0 {
                break;
            }
            let uidx = idx as usize;
            if uidx < self.entries.len() {
                result.push(&self.entries[uidx]);
            }
        }
        result
    }

    pub fn get_actionable_selected_entries(&self) -> Vec<&FileEntry> {
        self.get_selected_entries()
            .into_iter()
            .filter(|e| e.name != "..")
            .collect()
    }

    pub fn select_all(&self) {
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

    pub fn set_focus(&self) {
        if self.hwnd_list != 0 {
            unsafe {
                SetFocus(self.hwnd_list);
            }
        }
    }
}
