use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use super::super::dialogs::{prompt_filter_keyword, prompt_input, run_cancellable_wait_dialog};
use super::super::ffi::*;
use super::super::helpers::*;
use super::super::pane::PaneSide;
use super::super::state::{AppState, with_state, with_state_mut};
use crate::config::{default_bookmark_name, remove_bookmark_by_path, upsert_bookmark};
use crate::fs::{self, DirectoryLoadError, FileEntry, NetworkPathKind, SortKey};

pub(crate) enum LoadOutcome {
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

pub(crate) fn load_directory_outside_state(hwnd_main: HWND, path: &Path) -> LoadOutcome {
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
            super::super::wndproc::open_file_with_default_app(shortcut_path);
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

fn network_arrival_notice(target: &Path, visible_actionable: usize) -> Option<String> {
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

pub(crate) fn navigate_pane_to(
    side: PaneSide,
    target: &Path,
    err_title: &str,
    select_name_after: Option<String>,
    focus_list: bool,
) -> bool {
    let Some(hwnd_main) = with_state(|state| state.hwnd_main) else {
        return false;
    };

    match load_directory_outside_state(hwnd_main, target) {
        LoadOutcome::Loaded {
            entries,
            disk_space,
        } => {
            with_state_mut(|state| {
                state.status_notice = None;
                let pane = state.pane_mut(side);
                pane.last_entered_dir_name = select_name_after;
                pane.apply_loaded_directory(target, entries, disk_space, true);
                let visible = pane.visible_actionable_count();
                if focus_list {
                    pane.set_focus();
                }
                state.update_title_and_status();
                if let Some(notice) = network_arrival_notice(target, visible) {
                    state.set_status_notice(notice);
                }
            });
            true
        }
        LoadOutcome::Cancelled(notice) => {
            with_state_mut(|state| {
                state.set_status_notice(notice);
            });
            false
        }
        LoadOutcome::Failed(err) => {
            show_error_dialog(err_title, &err);
            false
        }
    }
}

pub(crate) fn action_go_parent() {
    let info = with_state(|state| {
        let cur = &state.active_pane().current_path;
        let parent = fs::logical_parent_path(cur)?;
        let entry_name = fs::logical_entry_name(cur);
        Some((state.active_side, parent, entry_name))
    })
    .flatten();
    let Some((side, parent, entry_name)) = info else {
        return;
    };
    let _ = navigate_pane_to(side, &parent, "フォルダ移動エラー", entry_name, true);
}

pub(crate) fn action_go_back() {
    let info = with_state(|state| {
        let target = state.active_pane().peek_back_target()?;
        Some((state.hwnd_main, state.active_side, target))
    })
    .flatten();
    let Some((hwnd_main, side, target)) = info else {
        return;
    };

    match load_directory_outside_state(hwnd_main, &target) {
        LoadOutcome::Loaded {
            entries,
            disk_space,
        } => {
            with_state_mut(|state| {
                state.status_notice = None;
                state
                    .pane_mut(side)
                    .commit_go_back(&target, entries, disk_space);
                state.update_title_and_status();
            });
        }
        LoadOutcome::Cancelled(notice) => {
            with_state_mut(|state| state.set_status_notice(notice));
        }
        LoadOutcome::Failed(e) => {
            with_state_mut(|state| {
                state.pane_mut(side).discard_back_target(&target);
                state.update_title_and_status();
            });
            show_error_dialog("履歴移動エラー", &e);
        }
    }
}

pub(crate) fn action_go_forward() {
    let info = with_state(|state| {
        let target = state.active_pane().peek_forward_target()?;
        Some((state.hwnd_main, state.active_side, target))
    })
    .flatten();
    let Some((hwnd_main, side, target)) = info else {
        return;
    };

    match load_directory_outside_state(hwnd_main, &target) {
        LoadOutcome::Loaded {
            entries,
            disk_space,
        } => {
            with_state_mut(|state| {
                state.status_notice = None;
                state
                    .pane_mut(side)
                    .commit_go_forward(&target, entries, disk_space);
                state.update_title_and_status();
            });
        }
        LoadOutcome::Cancelled(notice) => {
            with_state_mut(|state| state.set_status_notice(notice));
        }
        LoadOutcome::Failed(e) => {
            with_state_mut(|state| {
                state.pane_mut(side).discard_forward_target(&target);
                state.update_title_and_status();
            });
            show_error_dialog("履歴移動エラー", &e);
        }
    }
}

pub(crate) fn action_toggle_mark_item() {
    with_state_mut(|state| {
        state.status_notice = None;
        state.active_pane_mut().toggle_select_and_advance();
        state.update_status();
    });
}

pub(crate) fn action_refresh() {
    let info = with_state(|state| {
        (
            state.hwnd_main,
            state.active_side,
            state.active_pane().current_path.clone(),
        )
    });
    let Some((hwnd_main, side, current_path)) = info else {
        return;
    };

    match load_directory_outside_state(hwnd_main, &current_path) {
        LoadOutcome::Loaded {
            entries,
            disk_space,
        } => {
            with_state_mut(|state| {
                state.status_notice = None;
                state.pane_mut(side).apply_loaded_directory(
                    &current_path,
                    entries,
                    disk_space,
                    false,
                );
                state.update_title_and_status();
            });
        }
        LoadOutcome::Cancelled(notice) => {
            with_state_mut(|state| state.set_status_notice(notice));
        }
        LoadOutcome::Failed(e) => show_error_dialog("更新エラー", &e),
    }
}

pub(crate) fn action_sync_opposite_pane() {
    let info = with_state(|state| {
        (
            state.hwnd_main,
            state.active_side.opposite(),
            state.active_pane().current_path.clone(),
        )
    });
    let Some((hwnd_main, opp_side, target_path)) = info else {
        return;
    };

    match load_directory_outside_state(hwnd_main, &target_path) {
        LoadOutcome::Loaded {
            entries,
            disk_space,
        } => {
            with_state_mut(|state| {
                state.pane_mut(opp_side).apply_loaded_directory(
                    &target_path,
                    entries,
                    disk_space,
                    true,
                );
                state.update_title();
                state.set_status_notice("反対ペインを現在のフォルダに同期しました");
            });
            play_completion_sound();
        }
        LoadOutcome::Cancelled(notice) => {
            with_state_mut(|state| state.set_status_notice(notice));
        }
        LoadOutcome::Failed(e) => show_error_dialog("ペイン同期エラー", &e),
    }
}

pub(crate) fn action_swap_panes() {
    let info = with_state(|state| {
        (
            state.hwnd_main,
            state.left_pane.current_path.clone(),
            state.right_pane.current_path.clone(),
        )
    });
    let Some((hwnd_main, left_path, right_path)) = info else {
        return;
    };

    let (right_entries, right_space) = match load_directory_outside_state(hwnd_main, &right_path) {
        LoadOutcome::Loaded {
            entries,
            disk_space,
        } => (entries, disk_space),
        LoadOutcome::Cancelled(notice) => {
            with_state_mut(|state| state.set_status_notice(notice));
            return;
        }
        LoadOutcome::Failed(e) => {
            show_error_dialog("ペイン入れ替えエラー", &e);
            return;
        }
    };

    let (left_entries, left_space) = match load_directory_outside_state(hwnd_main, &left_path) {
        LoadOutcome::Loaded {
            entries,
            disk_space,
        } => (entries, disk_space),
        LoadOutcome::Cancelled(notice) => {
            with_state_mut(|state| state.set_status_notice(notice));
            return;
        }
        LoadOutcome::Failed(e) => {
            show_error_dialog("ペイン入れ替えエラー", &e);
            return;
        }
    };

    with_state_mut(|state| {
        state
            .left_pane
            .apply_loaded_directory(&right_path, right_entries, right_space, true);
        state
            .right_pane
            .apply_loaded_directory(&left_path, left_entries, left_space, true);
        state.active_pane().set_focus();
        state.update_title_and_status();
        state.set_status_notice("左右ペインのフォルダを入れ替えました");
    });
    play_completion_sound();
}

pub(crate) fn action_filter_folder() {
    let Some((hwnd_main, prev_query, initial_matched, total_count)) = with_state(|state| {
        let pane = state.active_pane();
        let total = pane.total_actionable_count();
        let matched = if pane.is_filtered() {
            pane.visible_actionable_count()
        } else {
            total
        };
        (state.hwnd_main, pane.filter_query.clone(), matched, total)
    }) else {
        return;
    };

    let on_change = Box::new(|query: &str| {
        with_state_mut(|state| {
            state.status_notice = None;
            state
                .active_pane_mut()
                .apply_filter(Some(query.to_string()));
            state.update_status();
            state.active_pane().visible_actionable_count()
        })
        .unwrap_or(0)
    });

    match prompt_filter_keyword(
        hwnd_main,
        prev_query.as_deref(),
        initial_matched,
        total_count,
        on_change,
    ) {
        Some(final_query) => {
            let trimmed = final_query.trim();
            if trimmed.is_empty() {
                with_state_mut(|state| {
                    state.active_pane_mut().apply_filter(None);
                    let count = state.active_pane().visible_actionable_count();
                    state.set_status_notice(format!("絞り込みを解除しました ({count} 項目)"));
                });
            } else {
                with_state_mut(|state| {
                    state
                        .active_pane_mut()
                        .apply_filter(Some(trimmed.to_string()));
                    let matched = state.active_pane().visible_actionable_count();
                    let total = state.active_pane().total_actionable_count();
                    state.set_status_notice(format!(
                        "絞込 \"{trimmed}\": {matched} / {total} 件 (Escで解除)"
                    ));
                });
            }
            play_completion_sound();
        }
        None => {
            with_state_mut(|state| {
                state.status_notice = None;
                state.active_pane_mut().apply_filter(prev_query);
                state.update_status();
            });
        }
    }
}

pub(crate) fn action_clear_filter_if_active() -> bool {
    let cleared = with_state_mut(|state| {
        if state.active_pane_mut().clear_filter() {
            let count = state.active_pane().visible_actionable_count();
            state.set_status_notice(format!("絞り込みを解除しました ({count} 項目)"));
            true
        } else {
            false
        }
    })
    .unwrap_or(false);

    if cleared {
        play_completion_sound();
    }
    cleared
}

pub(crate) fn action_focus_address() {
    with_state(|state| {
        focus_and_select_all(state.active_pane().hwnd_edit);
    });
}

fn navigate_to_path(target: &Path, err_title: &str) {
    let Some(side) = with_state(|state| state.active_side) else {
        return;
    };
    let _ = navigate_pane_to(side, target, err_title, None, true);
}

fn get_known_folder_path(folder_id: &GUID) -> Option<PathBuf> {
    let mut raw_path: *mut u16 = std::ptr::null_mut();
    let hr = unsafe { SHGetKnownFolderPath(folder_id, 0, 0, &raw mut raw_path) };
    if raw_path.is_null() {
        return None;
    }

    let result = if hr == 0 {
        let s = unsafe { from_wide_ptr(raw_path) };
        if s.is_empty() {
            None
        } else {
            Some(PathBuf::from(s))
        }
    } else {
        None
    };

    unsafe {
        CoTaskMemFree(raw_path.cast());
    }
    result
}

pub(crate) fn action_switch_drive(letter: char) {
    let drive_root = PathBuf::from(format!("{letter}:\\"));
    navigate_to_path(&drive_root, "ドライブ移動エラー");
}

pub(crate) fn action_go_desktop() {
    if let Some(path) = get_known_folder_path(&FOLDERID_DESKTOP) {
        navigate_to_path(&path, "デスクトップ移動エラー");
    } else {
        show_error_dialog(
            "デスクトップ移動エラー",
            "デスクトップのパスを取得できませんでした。",
        );
    }
}

pub(crate) fn action_go_user_profile() {
    let path = get_known_folder_path(&FOLDERID_PROFILE)
        .or_else(|| std::env::var_os("USERPROFILE").map(PathBuf::from));
    if let Some(path) = path {
        navigate_to_path(&path, "ユーザーフォルダ移動エラー");
    } else {
        show_error_dialog(
            "ユーザーフォルダ移動エラー",
            "ユーザーフォルダのパスを取得できませんでした。",
        );
    }
}

pub(crate) fn action_go_network() {
    let path = PathBuf::from(fs::NETWORK_ROOT_STR);
    navigate_to_path(&path, "ネットワーク移動エラー");
}

pub(crate) fn action_add_bookmark() {
    let info = with_state(|state| (state.hwnd_main, state.active_pane().current_path.clone()));
    let Some((hwnd_main, path)) = info else {
        return;
    };

    if fs::is_network_root(&path) {
        show_info_dialog(
            "ブックマークの追加",
            "ネットワーク一覧は「表示・移動」メニューの「ネットワーク」から開けるため、ブックマーク登録は不要です。",
        );
        return;
    }

    let default_name = default_bookmark_name(&path);
    let Some(input_name) = prompt_input(
        hwnd_main,
        "ブックマークの追加",
        "ブックマーク名を入力してください(&N):",
        &default_name,
        false,
    ) else {
        return;
    };

    let err = with_state_mut(|state| {
        let final_name = input_name.trim().to_string();
        upsert_bookmark(&mut state.bookmarks, final_name.clone(), path.clone())?;
        state.to_config().save();
        state.set_status_notice(format!("ブックマーク「{final_name}」を登録しました"));
        Ok::<(), String>(())
    })
    .and_then(Result::err);

    if let Some(msg) = err {
        show_error_dialog("ブックマーク登録エラー", &msg);
    } else {
        play_completion_sound();
    }
}

pub(crate) fn action_remove_current_bookmark() {
    with_state_mut(|state| {
        let path = state.active_pane().current_path.clone();
        if remove_bookmark_by_path(&mut state.bookmarks, &path) {
            state.to_config().save();
            state.set_status_notice("現在のフォルダをブックマークから削除しました");
        }
    });
}

pub(crate) fn action_delete_bookmark(index: usize) {
    with_state_mut(|state| {
        if index < state.bookmarks.len() {
            let removed = state.bookmarks.remove(index);
            state.to_config().save();
            state.set_status_notice(format!("ブックマーク「{}」を削除しました", removed.name));
        }
    });
}

pub(crate) fn action_jump_bookmark(index: usize) {
    let bookmark = with_state(|state| state.bookmarks.get(index).map(|b| b.path.clone())).flatten();
    let Some(path) = bookmark else {
        with_state_mut(|state| {
            state.set_status_notice(format!("ブックマーク {} は未登録です", index + 1));
        });
        return;
    };
    navigate_to_path(&path, "ブックマーク移動エラー");
}

fn sort_key_label_ja(key: SortKey) -> &'static str {
    match key {
        SortKey::Name => "名前順",
        SortKey::Size => "サイズ順",
        SortKey::Modified => "更新日時順",
        SortKey::Extension => "拡張子順",
    }
}

fn apply_and_save_active_pane_sort(state: &mut AppState) {
    state.active_pane_mut().rebuild_visible_entries();
    state.active_pane().sync_sort_header();
    state.to_config().save();
    let (sort_key, sort_asc) = {
        let pane = state.active_pane();
        (pane.sort_key, pane.sort_asc)
    };
    let dir = if sort_asc { "昇順" } else { "降順" };
    state.update_title_and_status();
    state.set_status_notice(format!(
        "{}の並び替え: {} ({dir})",
        state.active_side.name_ja(),
        sort_key_label_ja(sort_key)
    ));
}

pub(crate) fn action_set_sort(key: SortKey) {
    with_state_mut(|state| {
        let pane = state.active_pane_mut();
        if pane.sort_key == key {
            pane.sort_asc = !pane.sort_asc;
        } else {
            pane.sort_key = key;
            pane.sort_asc = true;
        }
        apply_and_save_active_pane_sort(state);
    });
}

pub(crate) fn action_set_sort_asc(asc: bool) {
    with_state_mut(|state| {
        state.active_pane_mut().sort_asc = asc;
        apply_and_save_active_pane_sort(state);
    });
}

pub(crate) fn action_click_column_sort(side: PaneSide, col_idx: i32) {
    let key = match col_idx {
        0 => SortKey::Name,
        1 => SortKey::Size,
        2 => SortKey::Modified,
        _ => return,
    };
    with_state_mut(|state| {
        state.set_active_side_without_list_focus(side);
    });
    action_set_sort(key);
}

pub(crate) fn action_toggle_show_hidden() {
    with_state_mut(|state| {
        state.show_hidden = !state.show_hidden;
        state.apply_show_hidden_to_panes(true);
        state.to_config().save();
        let msg = if state.show_hidden {
            "隠しファイルを表示します"
        } else {
            "隠しファイルを非表示にしました"
        };
        state.update_title_and_status();
        state.set_status_notice(msg);
    });
}
