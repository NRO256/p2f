use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use super::super::super::dialogs::run_cancellable_wait_dialog;
use super::super::super::ffi::HWND;
use super::super::super::helpers::show_error_dialog;
use super::super::super::pane::PaneSide;
use super::super::super::state::{with_state, with_state_mut};
use super::browse::navigate_pane_to;
use crate::fs::{self, DirectoryLoadError, FileEntry, NetworkPathKind};

pub(super) enum LoadOutcome {
    Loaded {
        entries: Vec<FileEntry>,
        disk_space: Option<(u64, u64)>,
    },
    Cancelled(String),
    Failed(String),
}

fn network_wait_message(path: &Path) -> (&'static str, String) {
    match fs::classify_network_path(path) {
        NetworkPathKind::NetworkRoot => (
            "ネットワーク検索",
            "ネットワーク上のコンピュータを検索しています...".to_string(),
        ),
        NetworkPathKind::Server(server) => (
            "共有フォルダの取得",
            format!(r"\\{server} の共有フォルダ一覧を取得しています..."),
        ),
        NetworkPathKind::SharePath { .. } | NetworkPathKind::Local => (
            "ネットワークフォルダの読み込み",
            format!("{} を開いています...", path.to_string_lossy()),
        ),
    }
}

type LoadedDirData = (Vec<FileEntry>, Option<(u64, u64)>);

fn load_entries_and_space_sync(
    path: &Path,
    cancel: &AtomicBool,
) -> Result<LoadedDirData, DirectoryLoadError> {
    let entries = fs::list_directory_detailed_cancellable(path, cancel)?;
    let disk_space = if fs::is_virtual_network_path(path) {
        None
    } else {
        fs::query_disk_space(path)
    };
    Ok((entries, disk_space))
}

fn load_network_with_wait(
    hwnd_main: HWND,
    path: &Path,
) -> Option<Result<LoadedDirData, DirectoryLoadError>> {
    let (title, msg) = network_wait_message(path);
    let target = path.to_path_buf();
    run_cancellable_wait_dialog(hwnd_main, title, &msg, move |cancel| {
        load_entries_and_space_sync(&target, cancel)
    })
}

pub(super) fn load_directory_outside_state(hwnd_main: HWND, path: &Path) -> LoadOutcome {
    if !fs::is_network_path(path) {
        let cancel = AtomicBool::new(false);
        return match load_entries_and_space_sync(path, &cancel) {
            Ok((entries, disk_space)) => LoadOutcome::Loaded {
                entries,
                disk_space,
            },
            Err(e) => LoadOutcome::Failed(e.into_message()),
        };
    }

    let first = match load_network_with_wait(hwnd_main, path) {
        Some(res) => res,
        None => {
            return LoadOutcome::Cancelled(
                "ネットワークの読み込みをキャンセルしました".to_string(),
            );
        }
    };

    match first {
        Ok((entries, disk_space)) => LoadOutcome::Loaded {
            entries,
            disk_space,
        },
        Err(DirectoryLoadError::Cancelled) => {
            LoadOutcome::Cancelled("ネットワークの読み込みをキャンセルしました".to_string())
        }
        Err(DirectoryLoadError::AuthRequired { target, .. }) => {
            match fs::prompt_network_credentials(hwnd_main, &target) {
                Ok(true) => match load_network_with_wait(hwnd_main, path) {
                    Some(Ok((entries, disk_space))) => LoadOutcome::Loaded {
                        entries,
                        disk_space,
                    },
                    Some(Err(DirectoryLoadError::Cancelled)) | None => LoadOutcome::Cancelled(
                        "ネットワークの読み込みをキャンセルしました".to_string(),
                    ),
                    Some(Err(e)) => LoadOutcome::Failed(e.into_message()),
                },
                Ok(false) => {
                    LoadOutcome::Cancelled("ネットワーク認証をキャンセルしました".to_string())
                }
                Err(e) => LoadOutcome::Failed(e),
            }
        }
        Err(e) => LoadOutcome::Failed(e.into_message()),
    }
}

fn load_startup_path_with_file_fallback(
    path: &Path,
    cancel: &AtomicBool,
) -> Result<(PathBuf, LoadedDirData), DirectoryLoadError> {
    if cancel.load(std::sync::atomic::Ordering::Acquire) {
        return Err(DirectoryLoadError::Cancelled);
    }
    if fs::is_unc_share_path(path)
        && let Ok(meta) = std::fs::metadata(path)
        && meta.is_file()
        && !path
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(fs::is_archive_file_name)
        && let Some(parent) = fs::logical_parent_path(path)
    {
        let data = load_entries_and_space_sync(&parent, cancel)?;
        return Ok((parent, data));
    }
    let data = load_entries_and_space_sync(path, cancel)?;
    Ok((path.to_path_buf(), data))
}

fn load_startup_network_with_wait(
    hwnd_main: HWND,
    path: &Path,
) -> Option<Result<(PathBuf, LoadedDirData), DirectoryLoadError>> {
    let (title, msg) = network_wait_message(path);
    let target = path.to_path_buf();
    run_cancellable_wait_dialog(hwnd_main, title, &msg, move |cancel| {
        load_startup_path_with_file_fallback(&target, cancel)
    })
}

fn fallback_startup_pane_to_local(side: PaneSide, focus_list: bool) {
    let fallback_dir = crate::config::AppConfig::default().left_path;
    with_state_mut(|state| {
        let pane = state.pane_mut(side);
        let _ = pane.load_directory(&fallback_dir);
        if focus_list {
            pane.set_focus();
        }
        state.update_title_and_status();
    });
}

pub(crate) fn load_startup_network_pane(side: PaneSide, target: &Path, focus_list: bool) {
    let Some(hwnd_main) = with_state(|state| state.hwnd_main) else {
        return;
    };

    let outcome = match load_startup_network_with_wait(hwnd_main, target) {
        None => Err(DirectoryLoadError::Cancelled),
        Some(Err(DirectoryLoadError::AuthRequired {
            target: auth_target,
            ..
        })) => match fs::prompt_network_credentials(hwnd_main, &auth_target) {
            Ok(true) => match load_startup_network_with_wait(hwnd_main, target) {
                Some(res) => res,
                None => Err(DirectoryLoadError::Cancelled),
            },
            Ok(false) => Err(DirectoryLoadError::Cancelled),
            Err(e) => Err(DirectoryLoadError::Other(e)),
        },
        Some(res) => res,
    };

    match outcome {
        Ok((resolved_dir, (entries, disk_space))) => {
            with_state_mut(|state| {
                state.status_notice = None;
                let pane = state.pane_mut(side);
                pane.apply_loaded_directory(&resolved_dir, entries, disk_space, true);
                let visible = pane.visible_actionable_count();
                if focus_list {
                    pane.set_focus();
                }
                state.update_title_and_status();
                if let Some(notice) = network_arrival_notice(&resolved_dir, visible) {
                    state.set_status_notice(notice);
                }
            });
        }
        Err(DirectoryLoadError::Cancelled) => {
            fallback_startup_pane_to_local(side, focus_list);
            with_state_mut(|state| {
                state.set_status_notice(
                    "起動時のネットワーク読み込みをキャンセルしたため既定フォルダを開きました",
                );
            });
        }
        Err(e) => {
            fallback_startup_pane_to_local(side, focus_list);
            show_error_dialog("初期フォルダ読み込みエラー", &e.into_message());
        }
    }
}

enum NetworkShortcutProbe {
    Loaded(LoadedDirData),
    OpenWithShell,
}

fn probe_and_load_network_shortcut_target(
    target: &Path,
    cancel: &AtomicBool,
) -> Result<NetworkShortcutProbe, DirectoryLoadError> {
    if cancel.load(std::sync::atomic::Ordering::Acquire) {
        return Err(DirectoryLoadError::Cancelled);
    }
    if fs::is_virtual_network_path(target) {
        let data = load_entries_and_space_sync(target, cancel)?;
        return Ok(NetworkShortcutProbe::Loaded(data));
    }
    match std::fs::metadata(target) {
        Ok(meta) => {
            let is_archive = meta.is_file()
                && target
                    .file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(fs::is_archive_file_name);
            if meta.is_dir() || is_archive {
                let data = load_entries_and_space_sync(target, cancel)?;
                Ok(NetworkShortcutProbe::Loaded(data))
            } else {
                Ok(NetworkShortcutProbe::OpenWithShell)
            }
        }
        Err(e) => {
            let msg = format!("ネットワークショートカットのリンク先を開けません: {e}");
            if fs::is_unc_share_path(target)
                && let Some(raw_code) = e.raw_os_error()
                && raw_code >= 0
            {
                let target_str = target.to_string_lossy();
                return Err(fs::classify_win32_network_error(
                    &target_str,
                    raw_code as u32,
                    msg,
                ));
            }
            Err(DirectoryLoadError::Other(msg))
        }
    }
}

pub(crate) fn open_approved_network_shortcut_target(
    hwnd_main: HWND,
    side: PaneSide,
    shortcut_path: &Path,
    resolved_target: &Path,
) {
    if fs::is_virtual_network_path(resolved_target) {
        let _ = navigate_pane_to(side, resolved_target, "フォルダ移動エラー", None, true);
        return;
    }

    let run_probe = |target: &Path| {
        let (title, msg) = network_wait_message(target);
        let owned = target.to_path_buf();
        run_cancellable_wait_dialog(hwnd_main, title, &msg, move |cancel| {
            probe_and_load_network_shortcut_target(&owned, cancel)
        })
    };

    let outcome = match run_probe(resolved_target) {
        None => Err(DirectoryLoadError::Cancelled),
        Some(Err(DirectoryLoadError::AuthRequired { target, .. })) => {
            match fs::prompt_network_credentials(hwnd_main, &target) {
                Ok(true) => match run_probe(resolved_target) {
                    Some(res) => res,
                    None => Err(DirectoryLoadError::Cancelled),
                },
                Ok(false) => Err(DirectoryLoadError::Cancelled),
                Err(e) => Err(DirectoryLoadError::Other(e)),
            }
        }
        Some(res) => res,
    };

    match outcome {
        Ok(NetworkShortcutProbe::Loaded((entries, disk_space))) => {
            with_state_mut(|state| {
                state.status_notice = None;
                let pane = state.pane_mut(side);
                pane.apply_loaded_directory(resolved_target, entries, disk_space, true);
                pane.set_focus();
                state.update_title_and_status();
            });
        }
        Ok(NetworkShortcutProbe::OpenWithShell) => {
            super::super::super::wndproc::open_file_with_default_app(shortcut_path);
        }
        Err(DirectoryLoadError::Cancelled) => {
            with_state_mut(|state| {
                state.set_status_notice("ネットワークショートカットを開く操作をキャンセルしました");
            });
        }
        Err(e) => {
            show_error_dialog("フォルダ移動エラー", &e.into_message());
        }
    }
}

pub(super) fn network_arrival_notice(target: &Path, visible_actionable: usize) -> Option<String> {
    match fs::classify_network_path(target) {
        NetworkPathKind::NetworkRoot => {
            if visible_actionable == 0 {
                Some(
                    "ネットワーク上のコンピュータが見つかりませんでした。Ctrl+L で \\\\サーバー名 を直接入力できます"
                        .to_string(),
                )
            } else {
                Some(format!(
                    "ネットワーク: {visible_actionable} 台のコンピュータを表示しました"
                ))
            }
        }
        NetworkPathKind::Server(server) => {
            if visible_actionable == 0 {
                Some(format!(r"\\{server} に表示できる共有フォルダがありません"))
            } else {
                Some(format!(
                    r"\\{server}: {visible_actionable} 件の共有フォルダを表示しました"
                ))
            }
        }
        _ => None,
    }
}
