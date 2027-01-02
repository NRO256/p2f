use std::path::{Path, PathBuf};

use super::super::actions;
use super::super::ffi::*;
use super::super::helpers::{
    ask_confirm_default_no_dialog, resolve_shortcut_target, show_error_dialog, to_pcwstr,
};
use super::super::pane::PaneSide;
use super::super::state::{with_state, with_state_mut};

fn should_auto_probe_shortcut_target(current_path: &Path, resolved: &Path) -> bool {
    if !crate::fs::is_network_path(resolved) {
        return true;
    }
    if !crate::fs::is_unc_share_path(current_path) {
        return false;
    }
    crate::fs::network_server_name(current_path)
        .zip(crate::fs::network_server_name(resolved))
        .is_some_and(|(cur_srv, dst_srv)| cur_srv.eq_ignore_ascii_case(&dst_srv))
}

pub(crate) fn safe_shell_execute_dir(path: &Path) -> Option<&Path> {
    if crate::fs::is_under_archive_preview_root(path) || crate::fs::is_network_path(path) {
        return None;
    }
    path.parent()
}

pub(crate) fn handle_item_activated(side: PaneSide) {
    enum ActivatedOutcome {
        None,
        GoParent,
        NavigateDir(PathBuf),
        OpenFile(PathBuf),
        ConfirmNetworkShortcut {
            hwnd_main: HWND,
            shortcut_path: PathBuf,
            resolved_target: PathBuf,
        },
        OpenArchiveFile(crate::fs::ArchiveLocation, String),
    }

    let outcome = with_state_mut(|state| {
        state.set_active_side_without_list_focus(side);
        state.status_notice = None;
        let hwnd_main = state.hwnd_main;

        let target_info = {
            let pane = state.active_pane();
            let in_archive = pane.archive_location();
            let current_path = pane.current_path.clone();
            pane.get_selected_entry().map(|e| {
                (
                    e.name.clone(),
                    e.path.clone(),
                    e.is_dir,
                    in_archive,
                    current_path,
                )
            })
        };

        let Some((entry_name, entry_path, is_dir, in_archive, current_path)) = target_info else {
            return ActivatedOutcome::None;
        };

        if is_dir && entry_name == ".." {
            return ActivatedOutcome::GoParent;
        }
        if let Some(loc) = in_archive {
            return if is_dir {
                ActivatedOutcome::NavigateDir(entry_path)
            } else {
                ActivatedOutcome::OpenArchiveFile(loc, entry_name)
            };
        }
        if is_dir || (crate::fs::is_archive_file_name(&entry_name) && entry_path.is_file()) {
            return ActivatedOutcome::NavigateDir(entry_path);
        }

        // フォルダや書庫へのショートカット（.lnk）はExplorerではなくP2F内で開く
        // ただし、ローカルまたは別ホストからネットワークパス（UNC）を指す .lnk は無確認自動 SMB 接続を防ぐため確認を挟む
        if let Some(resolved) = resolve_shortcut_target(&entry_path) {
            if !should_auto_probe_shortcut_target(&current_path, &resolved) {
                return ActivatedOutcome::ConfirmNetworkShortcut {
                    hwnd_main,
                    shortcut_path: entry_path,
                    resolved_target: resolved,
                };
            }
            if crate::fs::is_navigable_path(&resolved) {
                return ActivatedOutcome::NavigateDir(resolved);
            }
        }

        ActivatedOutcome::OpenFile(entry_path)
    })
    .unwrap_or(ActivatedOutcome::None);

    match outcome {
        ActivatedOutcome::None => {}
        ActivatedOutcome::GoParent => actions::action_go_parent(),
        ActivatedOutcome::NavigateDir(target_dir) => {
            let _ = actions::navigate_pane_to(side, &target_dir, "フォルダ移動エラー", None, true);
        }
        ActivatedOutcome::OpenFile(path) => open_file_with_default_app(&path),
        ActivatedOutcome::ConfirmNetworkShortcut {
            hwnd_main,
            shortcut_path,
            resolved_target,
        } => {
            let msg = format!(
                "ショートカットのリンク先がネットワークパスです。\n\nリンク先: {}\n\nこのネットワーク先へ接続して開きますか？",
                resolved_target.display()
            );
            if !ask_confirm_default_no_dialog(
                hwnd_main,
                "ネットワークショートカットの確認",
                &msg,
                true,
            ) {
                with_state_mut(|state| {
                    state.set_status_notice(
                        "ネットワークショートカットを開く操作をキャンセルしました",
                    );
                });
                return;
            }
            actions::open_approved_network_shortcut_target(
                hwnd_main,
                side,
                &shortcut_path,
                &resolved_target,
            );
        }
        ActivatedOutcome::OpenArchiveFile(loc, name) => {
            actions::action_open_archive_file(&loc, &name);
        }
    }
}

pub(super) fn handle_listview_keydown(side: PaneSide, vkey: usize) {
    if vkey == VK_BACK {
        // BackSpace: 親フォルダへ戻る
        with_state_mut(|state| {
            state.set_active_side_without_list_focus(side);
        });
        actions::action_go_parent();
    }
}

pub(crate) fn open_file_with_default_app(path: &Path) {
    let hwnd_main = with_state(|state| state.hwnd_main).unwrap_or(0);
    let file_w = to_pcwstr(&path.to_string_lossy());
    let dir_w = safe_shell_execute_dir(path).map(|p| to_pcwstr(&p.to_string_lossy()));
    let dir_ptr = dir_w.as_ref().map_or(std::ptr::null(), |v| v.as_ptr());

    let res = unsafe {
        ShellExecuteW(
            hwnd_main,
            std::ptr::null(),
            file_w.as_ptr(),
            std::ptr::null(),
            dir_ptr,
            SW_SHOWNORMAL,
        )
    };

    if res <= 32 {
        let detail = match res {
            2 => "指定されたファイルが見つかりません。",
            3 => "指定されたパスが見つかりません。",
            5 => "アクセスが拒否されました。",
            8 => "メモリが不足しています。",
            26 => "共有違反が発生しました。",
            27 | 31 => "このファイルの種類に関連付けられたアプリケーションがありません。",
            _ => "Windowsの既定の方法でファイルを開けませんでした。",
        };
        show_error_dialog(
            "ファイルの実行エラー",
            &format!("{detail}\n(コード: {res})"),
        );
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::{safe_shell_execute_dir, should_auto_probe_shortcut_target};
    use crate::fs::archive_preview_root;

    #[test]
    fn test_shortcut_network_auto_probe_and_safe_shell_dir() {
        // ローカル→ローカルは自動探索可
        assert!(should_auto_probe_shortcut_target(
            Path::new(r"C:\Users\demo\Downloads"),
            Path::new(r"C:\Work\Docs")
        ));
        // ローカル→UNC は無確認自動接続を禁止
        assert!(!should_auto_probe_shortcut_target(
            Path::new(r"C:\Users\demo\Downloads"),
            Path::new(r"\\evil.example\share\dir")
        ));
        assert!(!should_auto_probe_shortcut_target(
            Path::new(r"C:\Users\demo\Downloads"),
            Path::new(r"\\SERVER01")
        ));
        // UNC→別ホスト UNC は禁止
        assert!(!should_auto_probe_shortcut_target(
            Path::new(r"\\NAS01\Share"),
            Path::new(r"\\NAS02\Share\Sub")
        ));
        // 同一ホスト UNC→同一ホスト UNC は許可
        assert!(should_auto_probe_shortcut_target(
            Path::new(r"\\NAS01\Share"),
            Path::new(r"\\nas01\Share\Sub")
        ));

        // ShellExecuteW の lpDirectory 安全化: 通常ローカルは親ディレクトリ、書庫一時展開と UNC は None
        assert_eq!(
            safe_shell_execute_dir(Path::new(r"C:\Work\doc.txt")),
            Some(Path::new(r"C:\Work"))
        );
        assert_eq!(
            safe_shell_execute_dir(Path::new(r"\\NAS01\Share\doc.txt")),
            None
        );
        assert_eq!(
            safe_shell_execute_dir(&archive_preview_root().join("abc").join("doc.txt")),
            None
        );
    }
}
