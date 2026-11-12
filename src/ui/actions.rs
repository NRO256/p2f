use std::path::PathBuf;

use crate::fs;
use super::dialogs::prompt_input;
use super::helpers::*;
use super::state::{with_state, with_state_mut};

pub fn action_rename() {
    let mut selected_info: Option<(isize, PathBuf, String, bool)> = None;

    with_state(|state| {
        let active = state.active_pane();
        if let Some(entry) = active.get_selected_entry() {
            if entry.name != ".." {
                selected_info = Some((
                    state.hwnd_main,
                    entry.path.clone(),
                    entry.name.clone(),
                    entry.is_dir,
                ));
            }
        }
    });

    let (hwnd_main, old_path, old_name, is_dir) = match selected_info {
        Some(info) => info,
        None => return,
    };

    let title = if is_dir {
        "フォルダ名の変更"
    } else {
        "ファイル名の変更"
    };

    if let Some(new_name) = prompt_input(
        hwnd_main,
        title,
        "新しい名前を入力してください(&N):",
        &old_name,
        !is_dir, // ファイルの場合は拡張子を除いた部分を初期選択
    ) {
        if new_name == old_name {
            return;
        }

        match fs::rename_entry(&old_path, &new_name) {
            Ok(_new_path) => {
                refresh_both_if_same(Some(&new_name));
                beep();
            }
            Err(e) => {
                show_error_dialog("名前の変更に失敗しました", &e);
            }
        }
    }
}

pub fn action_new_folder() {
    let hwnd_main = with_state(|state| state.hwnd_main).unwrap_or(0);
    if let Some(name) = prompt_input(
        hwnd_main,
        "新しいフォルダの作成",
        "フォルダ名を入力してください(&N):",
        "新しいフォルダー",
        false,
    ) {
        let mut cur_dir = PathBuf::new();
        with_state(|state| {
            cur_dir = state.active_pane().current_path.clone();
        });

        match fs::create_folder(&cur_dir, &name) {
            Ok(_) => {
                refresh_both_if_same(Some(&name));
                beep();
            }
            Err(e) => {
                show_error_dialog("フォルダの作成に失敗しました", &e);
            }
        }
    }
}

pub fn action_new_file() {
    let hwnd_main = with_state(|state| state.hwnd_main).unwrap_or(0);
    if let Some(name) = prompt_input(
        hwnd_main,
        "新しいファイルの作成",
        "ファイル名を入力してください(&N):",
        "新規テキスト ドキュメント.txt",
        true,
    ) {
        let mut cur_dir = PathBuf::new();
        with_state(|state| {
            cur_dir = state.active_pane().current_path.clone();
        });

        match fs::create_empty_file(&cur_dir, &name) {
            Ok(_) => {
                refresh_both_if_same(Some(&name));
                beep();
            }
            Err(e) => {
                show_error_dialog("ファイルの作成に失敗しました", &e);
            }
        }
    }
}

pub fn action_delete(permanently: bool) {
    let mut selected_info: Option<(PathBuf, String, bool)> = None;

    with_state(|state| {
        let active = state.active_pane();
        if let Some(entry) = active.get_selected_entry() {
            if entry.name != ".." {
                selected_info = Some((entry.path.clone(), entry.name.clone(), entry.is_dir));
            }
        }
    });

    let (path, name, is_dir) = match selected_info {
        Some(info) => info,
        None => return,
    };

    let item_type = if is_dir { "フォルダ" } else { "ファイル" };
    let confirm_msg = if permanently {
        format!("{item_type}「{name}」を完全に削除しますか？\nこの操作は元に戻せません。")
    } else {
        format!("{item_type}「{name}」をごみ箱へ移動しますか？")
    };

    let title = if permanently {
        "完全削除の確認"
    } else {
        "ごみ箱へ移動の確認"
    };

    if !ask_yes_no_dialog(title, &confirm_msg) {
        return;
    }

    let result = if permanently {
        fs::delete_permanently(&path)
    } else {
        fs::delete_to_recycle_bin(&path)
    };

    match result {
        Ok(_) => {
            refresh_both_if_same(None);
            beep();
        }
        Err(e) => {
            show_error_dialog("削除に失敗しました", &e);
        }
    }
}

pub fn action_copy_to_opposite() {
    let mut op_info: Option<(PathBuf, PathBuf, String)> = None;

    with_state(|state| {
        let src_entry = state.active_pane().get_selected_entry();
        if let Some(entry) = src_entry {
            if entry.name != ".." {
                let dst_dir = state.opposite_pane().current_path.clone();
                op_info = Some((entry.path.clone(), dst_dir, entry.name.clone()));
            }
        }
    });

    let (src_path, dst_dir, name) = match op_info {
        Some(info) => info,
        None => return,
    };

    // 同一フォルダ自己コピーガード
    if let Some(src_parent) = src_path.parent() {
        if src_parent == dst_dir {
            show_error_dialog("コピー不可", "同一フォルダへのコピーはできません。");
            return;
        }
    }

    match fs::copy_entry(&src_path, &dst_dir) {
        Ok(_) => {
            // 反対ペインをリフレッシュし、コピーされたファイルを選択
            with_state_mut(|state| {
                state.opposite_pane_mut().last_entered_dir_name = Some(name);
                let _ = state.opposite_pane_mut().refresh();
                state.update_title_and_status();
            });
            beep();
        }
        Err(e) => {
            show_error_dialog("コピー失敗", &e);
        }
    }
}

pub fn action_move_to_opposite() {
    let mut op_info: Option<(PathBuf, PathBuf, String)> = None;

    with_state(|state| {
        let src_entry = state.active_pane().get_selected_entry();
        if let Some(entry) = src_entry {
            if entry.name != ".." {
                let dst_dir = state.opposite_pane().current_path.clone();
                op_info = Some((entry.path.clone(), dst_dir, entry.name.clone()));
            }
        }
    });

    let (src_path, dst_dir, name) = match op_info {
        Some(info) => info,
        None => return,
    };

    // 同一フォルダ自己移動ガード
    if let Some(src_parent) = src_path.parent() {
        if src_parent == dst_dir {
            show_error_dialog("移動不可", "同一フォルダへの移動はできません。");
            return;
        }
    }

    match fs::move_entry(&src_path, &dst_dir) {
        Ok(_) => {
            // 両方のペインをリフレッシュ
            with_state_mut(|state| {
                let _ = state.active_pane_mut().refresh();
                state.opposite_pane_mut().last_entered_dir_name = Some(name);
                let _ = state.opposite_pane_mut().refresh();
                state.update_title_and_status();
            });
            beep();
        }
        Err(e) => {
            show_error_dialog("移動失敗", &e);
        }
    }
}

pub fn action_copy_selection() {
    with_state_mut(|state| {
        if let Some(entry) = state.active_pane().get_selected_entry() {
            if entry.name != ".." {
                state.clipboard_paths = vec![entry.path.clone()];
                state.is_cut_operation = false;
                beep();
            }
        }
    });
}

pub fn action_cut_selection() {
    with_state_mut(|state| {
        if let Some(entry) = state.active_pane().get_selected_entry() {
            if entry.name != ".." {
                state.clipboard_paths = vec![entry.path.clone()];
                state.is_cut_operation = true;
                beep();
            }
        }
    });
}

pub fn action_paste() {
    let mut paste_info: Option<(Vec<PathBuf>, PathBuf, bool)> = None;

    with_state(|state| {
        if !state.clipboard_paths.is_empty() {
            paste_info = Some((
                state.clipboard_paths.clone(),
                state.active_pane().current_path.clone(),
                state.is_cut_operation,
            ));
        }
    });

    let (sources, dst_dir, is_cut) = match paste_info {
        Some(info) => info,
        None => return,
    };

    let mut last_name: Option<String> = None;
    let mut any_error = None;

    for src in sources {
        let file_name = match src.file_name() {
            Some(n) => n.to_string_lossy().to_string(),
            None => continue,
        };

        let res = if is_cut {
            fs::move_entry(&src, &dst_dir)
        } else {
            fs::copy_entry(&src, &dst_dir)
        };

        match res {
            Ok(_) => {
                last_name = Some(file_name);
            }
            Err(e) => {
                any_error = Some(e);
                break;
            }
        }
    }

    if let Some(err) = any_error {
        show_error_dialog("貼り付けエラー", &err);
    } else {
        beep();
    }

    // 切り取りの場合はクリップボードをクリア
    if is_cut {
        with_state_mut(|state| {
            state.clipboard_paths.clear();
            state.is_cut_operation = false;
        });
    }

    refresh_both_if_same(last_name.as_deref());
}

fn refresh_both_if_same(target_select_name: Option<&str>) {
    with_state_mut(|state| {
        if let Some(target) = target_select_name {
            state.active_pane_mut().last_entered_dir_name = Some(target.to_string());
        }
        let _ = state.active_pane_mut().refresh();

        // 左右が同一フォルダを開いていれば反対ペインも連動リフレッシュ
        if state.left_pane.current_path == state.right_pane.current_path {
            let _ = state.opposite_pane_mut().refresh();
        }

        state.update_title_and_status();
    });
}
