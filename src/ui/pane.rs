use std::path::{Path, PathBuf};

use crate::fs::{self, FileEntry};
use super::ffi::*;
use super::helpers::to_pcwstr;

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

            for (idx, entry) in self.entries.iter().enumerate() {
                let name_w = to_pcwstr(&entry.name);
                let lv_item = LVITEMW {
                    mask: LVIF_TEXT,
                    iItem: idx as i32,
                    iSubItem: 0,
                    pszText: name_w.as_ptr() as *mut u16,
                    ..Default::default()
                };

                SendMessageW(
                    self.hwnd_list,
                    LVM_INSERTITEMW,
                    0,
                    &raw const lv_item as LPARAM,
                );

                // サブアイテム1: サイズ
                let size_str = if entry.is_dir {
                    if entry.name == ".." {
                        String::new()
                    } else {
                        "<DIR>".to_string()
                    }
                } else {
                    fs::format_size(entry.size)
                };
                let size_w = to_pcwstr(&size_str);
                let lv_sub1 = LVITEMW {
                    mask: LVIF_TEXT,
                    iItem: idx as i32,
                    iSubItem: 1,
                    pszText: size_w.as_ptr() as *mut u16,
                    ..Default::default()
                };
                SendMessageW(
                    self.hwnd_list,
                    LVM_SETITEMW,
                    0,
                    &raw const lv_sub1 as LPARAM,
                );

                // サブアイテム2: 更新日時
                let date_w = to_pcwstr(&entry.modified_str);
                let lv_sub2 = LVITEMW {
                    mask: LVIF_TEXT,
                    iItem: idx as i32,
                    iSubItem: 2,
                    pszText: date_w.as_ptr() as *mut u16,
                    ..Default::default()
                };
                SendMessageW(
                    self.hwnd_list,
                    LVM_SETITEMW,
                    0,
                    &raw const lv_sub2 as LPARAM,
                );

                // サブアイテム3: 属性
                let attr_w = to_pcwstr(&entry.attr_str);
                let lv_sub3 = LVITEMW {
                    mask: LVIF_TEXT,
                    iItem: idx as i32,
                    iSubItem: 3,
                    pszText: attr_w.as_ptr() as *mut u16,
                    ..Default::default()
                };
                SendMessageW(
                    self.hwnd_list,
                    LVM_SETITEMW,
                    0,
                    &raw const lv_sub3 as LPARAM,
                );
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

    pub fn set_focus(&self) {
        if self.hwnd_list != 0 {
            unsafe {
                SetFocus(self.hwnd_list);
            }
        }
    }
}
