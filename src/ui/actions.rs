use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;
use std::path::{Path, PathBuf};

use crate::fs;
use super::dialogs::prompt_input;
use super::ffi::*;
use super::helpers::*;
use super::state::{with_state, with_state_mut};

pub fn action_rename() {
    let mut selected_info: Option<(isize, PathBuf, String, bool)> = None;

    with_state(|state| {
        let active = state.active_pane();
        let entries = active.get_actionable_selected_entries();
        if entries.len() == 1 {
            let entry = entries[0];
            selected_info = Some((
                state.hwnd_main,
                entry.path.clone(),
                entry.name.clone(),
                entry.is_dir,
            ));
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
    let mut targets: Vec<(PathBuf, String, bool)> = Vec::new();

    with_state(|state| {
        let active = state.active_pane();
        for entry in active.get_actionable_selected_entries() {
            targets.push((entry.path.clone(), entry.name.clone(), entry.is_dir));
        }
    });

    if targets.is_empty() {
        return;
    }

    let confirm_msg = if targets.len() == 1 {
        let (_, name, is_dir) = &targets[0];
        let item_type = if *is_dir { "フォルダ" } else { "ファイル" };
        if permanently {
            format!("{item_type}「{name}」を完全に削除しますか？\nこの操作は元に戻せません。")
        } else {
            format!("{item_type}「{name}」をごみ箱へ移動しますか？")
        }
    } else {
        let count = targets.len();
        if permanently {
            format!("選択した {count} 件の項目を完全に削除しますか？\nこの操作は元に戻せません。")
        } else {
            format!("選択した {count} 件の項目をごみ箱へ移動しますか？")
        }
    };

    let title = if permanently {
        "完全削除の確認"
    } else {
        "ごみ箱へ移動の確認"
    };

    if !ask_yes_no_dialog(title, &confirm_msg) {
        return;
    }

    let mut any_deleted = false;
    let mut first_error = None;
    for (path, _, _) in targets {
        let result = if permanently {
            fs::delete_permanently(&path)
        } else {
            fs::delete_to_recycle_bin(&path)
        };
        match result {
            Ok(_) => any_deleted = true,
            Err(e) => {
                first_error = Some(e);
                break;
            }
        }
    }

    if let Some(e) = first_error {
        show_error_dialog("削除に失敗しました", &e);
    } else if any_deleted {
        beep();
    }

    if any_deleted {
        refresh_both_if_same(None);
    }
}

fn transfer_to_opposite(is_move: bool) {
    let mut op_info: Option<(Vec<(PathBuf, String)>, PathBuf)> = None;

    with_state(|state| {
        let entries = state.active_pane().get_actionable_selected_entries();
        if !entries.is_empty() {
            let items = entries
                .into_iter()
                .map(|e| (e.path.clone(), e.name.clone()))
                .collect();
            let dst_dir = state.opposite_pane().current_path.clone();
            op_info = Some((items, dst_dir));
        }
    });

    let (items, dst_dir) = match op_info {
        Some(info) => info,
        None => return,
    };

    let op_label = if is_move { "移動" } else { "コピー" };

    // 同一フォルダ自己操作ガード
    if let Some((first_src, _)) = items.first()
        && let Some(src_parent) = first_src.parent()
        && src_parent == dst_dir
    {
        show_error_dialog(
            &format!("{op_label}不可"),
            &format!("同一フォルダへの{op_label}はできません。"),
        );
        return;
    }

    let mut last_name: Option<String> = None;
    let mut first_error = None;

    for (src_path, name) in items {
        let res = if is_move {
            fs::move_entry(&src_path, &dst_dir)
        } else {
            fs::copy_entry(&src_path, &dst_dir)
        };
        match res {
            Ok(_) => {
                last_name = Some(name);
            }
            Err(e) => {
                first_error = Some(e);
                break;
            }
        }
    }

    if let Some(name) = last_name {
        with_state_mut(|state| {
            if is_move {
                let _ = state.active_pane_mut().refresh();
            }
            state.opposite_pane_mut().last_entered_dir_name = Some(name);
            let _ = state.opposite_pane_mut().refresh();
            state.update_title_and_status();
        });
    }

    if let Some(e) = first_error {
        show_error_dialog(&format!("{op_label}失敗"), &e);
    } else {
        beep();
    }
}

pub fn action_copy_to_opposite() {
    transfer_to_opposite(false);
}

pub fn action_move_to_opposite() {
    transfer_to_opposite(true);
}

pub fn action_copy_selection() {
    set_clipboard_selection(false);
}

pub fn action_cut_selection() {
    set_clipboard_selection(true);
}

fn set_clipboard_selection(is_cut: bool) {
    with_state_mut(|state| {
        let paths: Vec<PathBuf> = state
            .active_pane()
            .get_actionable_selected_entries()
            .into_iter()
            .map(|e| e.path.clone())
            .collect();
        if !paths.is_empty() {
            state.clipboard_paths = paths;
            state.is_cut_operation = is_cut;
            beep();
        }
    });
}

pub fn action_select_all() {
    with_state(|state| {
        state.active_pane().select_all();
        state.update_status();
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
        // 切り取り成功時のみクリップボードをクリア
        if is_cut {
            with_state_mut(|state| {
                state.clipboard_paths.clear();
                state.is_cut_operation = false;
            });
        }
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

pub fn action_go_parent() {
    with_state_mut(|state| {
        state.active_pane_mut().go_parent();
        state.update_title_and_status();
    });
}

pub fn action_refresh() {
    with_state_mut(|state| {
        let _ = state.active_pane_mut().refresh();
        state.update_title_and_status();
    });
}

pub fn action_focus_address() {
    with_state(|state| {
        let active = state.active_pane();
        if active.hwnd_edit != 0 {
            unsafe {
                SetFocus(active.hwnd_edit);
                SendMessageW(active.hwnd_edit, 0x00B1, 0, -1); // EM_SETSEL
            }
        }
    });
}

pub fn action_properties() {
    let mut target_info: Option<(HWND, PathBuf)> = None;
    with_state(|state| {
        let entries = state.active_pane().get_actionable_selected_entries();
        if entries.len() == 1 {
            target_info = Some((state.hwnd_main, entries[0].path.clone()));
        }
    });

    let (hwnd, path) = match target_info {
        Some(info) => info,
        None => return,
    };

    let verb = to_pcwstr("properties");
    let file = to_pcwstr(&path.to_string_lossy());
    let mut sei = SHELLEXECUTEINFOW {
        fMask: SEE_MASK_INVOKEIDLIST,
        hwnd,
        lpVerb: verb.as_ptr(),
        lpFile: file.as_ptr(),
        nShow: SW_SHOWNORMAL,
        ..Default::default()
    };

    unsafe {
        if ShellExecuteExW(&raw mut sei) == 0 {
            show_error_dialog("プロパティ表示エラー", "プロパティを開けませんでした。");
        }
    }
}

pub fn action_run_as_admin() {
    let mut target_info: Option<(HWND, PathBuf)> = None;

    with_state(|state| {
        let active = state.active_pane();
        let entries = active.get_actionable_selected_entries();
        if entries.len() == 1 && !entries[0].is_dir {
            target_info = Some((state.hwnd_main, entries[0].path.clone()));
        }
    });

    let (hwnd, path) = match target_info {
        Some(info) => info,
        None => return,
    };

    const ERROR_CANCELLED: DWORD = 1223;
    let verb = to_pcwstr("runas");
    let file = to_pcwstr(&path.to_string_lossy());
    let dir_w = path.parent().map(|p| to_pcwstr(&p.to_string_lossy()));
    let dir_ptr = dir_w.as_ref().map_or(std::ptr::null(), |v| v.as_ptr());

    let mut sei = SHELLEXECUTEINFOW {
        hwnd,
        lpVerb: verb.as_ptr(),
        lpFile: file.as_ptr(),
        lpDirectory: dir_ptr,
        nShow: SW_SHOWNORMAL,
        ..Default::default()
    };

    unsafe {
        if ShellExecuteExW(&raw mut sei) == 0 {
            let err = GetLastError();
            if err != ERROR_CANCELLED {
                show_error_dialog(
                    "管理者として実行エラー",
                    &format!("管理者権限で実行できませんでした。\n(コード: {err})"),
                );
            }
        }
    }
}

fn navigate_to_path(target: &Path, err_title: &str) {
    let err_msg = with_state_mut(|state| {
        let res = {
            let active = state.active_pane_mut();
            let r = active.load_directory(target);
            if r.is_ok() {
                active.set_focus();
            }
            r
        };
        state.update_title_and_status();
        res.err()
    })
    .flatten();

    if let Some(e) = err_msg {
        show_error_dialog(err_title, &e);
    }
}

fn get_known_folder_path(folder_id: &GUID) -> Option<PathBuf> {
    let mut raw_path: *mut u16 = std::ptr::null_mut();
    let hr = unsafe { SHGetKnownFolderPath(folder_id, 0, 0, &raw mut raw_path) };
    if raw_path.is_null() {
        return None;
    }

    let result = if hr == 0 {
        let mut len = 0usize;
        unsafe {
            while *raw_path.add(len) != 0 {
                len += 1;
            }
            let slice = std::slice::from_raw_parts(raw_path, len);
            Some(PathBuf::from(OsString::from_wide(slice)))
        }
    } else {
        None
    };

    unsafe {
        CoTaskMemFree(raw_path.cast());
    }
    result
}

pub fn action_switch_drive(letter: char) {
    let drive_root = PathBuf::from(format!("{letter}:\\"));
    navigate_to_path(&drive_root, "ドライブ移動エラー");
}

pub fn action_go_desktop() {
    if let Some(path) = get_known_folder_path(&FOLDERID_DESKTOP) {
        navigate_to_path(&path, "デスクトップ移動エラー");
    } else {
        show_error_dialog("デスクトップ移動エラー", "デスクトップのパスを取得できませんでした。");
    }
}

pub fn action_go_user_profile() {
    let path = get_known_folder_path(&FOLDERID_PROFILE)
        .or_else(|| std::env::var_os("USERPROFILE").map(PathBuf::from));
    if let Some(path) = path {
        navigate_to_path(&path, "ユーザーフォルダ移動エラー");
    } else {
        show_error_dialog("ユーザーフォルダ移動エラー", "ユーザーフォルダのパスを取得できませんでした。");
    }
}

pub fn action_show_shortcuts() {
    let msg = "\
【移動・フォーカス】
  Enter / ダブルクリック : フォルダを開く / ファイルを既定のアプリで実行
  BackSpace / Alt+↑ : 親フォルダへ戻る
  Tab : 左右ペインの切り替え
  Alt+1 / Alt+2 : 左ペイン / 右ペインへ移動
  Ctrl+L : アドレス欄へ移動（Escで一覧に戻る）
  Alt+D : ドライブメニューを開く（ドライブ文字キーで即移動）

【ファイル操作】
  F2 : 名前の変更
  F5 : 反対ペインへコピー
  F6 : 反対ペインへ移動
  F7 / Ctrl+Shift+N : 新規フォルダ作成
  Shift+F7 / Ctrl+Alt+N : 新規ファイル作成
  Delete : ごみ箱へ移動
  Shift+Delete : 完全に削除
  Ctrl+C / Ctrl+X / Ctrl+V : コピー / 切り取り / 貼り付け
  Ctrl+A : すべて選択
  Shift+↑/↓ : 範囲選択

【その他】
  Ctrl+R : 最新の情報に更新
  Shift+F10 / アプリケーションキー : 右クリックメニュー表示
  Alt+F4 : 終了";
    show_info_dialog("キーボードショートカット一覧", msg);
}

pub fn action_show_about() {
    let version = env!("CARGO_PKG_VERSION");
    let msg = format!(
        "P2F - 2-Pane Filer (v{version})\n\n\
        レジストリを使用しない軽量・ポータブルなツインペイン・ファイルマネージャーです。\n\
        スクリーンリーダーおよびキーボード操作に最適化されています。"
    );
    show_info_dialog("P2F について", &msg);
}

struct HandleGuard(HANDLE);

impl Drop for HandleGuard {
    fn drop(&mut self) {
        if self.0 != 0 {
            unsafe {
                CloseHandle(self.0);
            }
        }
    }
}

fn enable_shutdown_privilege() -> Result<(), String> {
    let mut token: HANDLE = 0;
    let ok = unsafe {
        OpenProcessToken(
            GetCurrentProcess(),
            TOKEN_ADJUST_PRIVILEGES | TOKEN_QUERY,
            &raw mut token,
        )
    };
    if ok == 0 {
        let err = unsafe { GetLastError() };
        return Err(format!("プロセストークンの取得に失敗しました (エラーコード: {err})。"));
    }
    let _token_guard = HandleGuard(token);

    let priv_name = to_pcwstr("SeShutdownPrivilege");
    let mut luid = LUID::default();
    if unsafe { LookupPrivilegeValueW(std::ptr::null(), priv_name.as_ptr(), &raw mut luid) } == 0 {
        let err = unsafe { GetLastError() };
        return Err(format!("シャットダウン特権の参照に失敗しました (エラーコード: {err})。"));
    }

    let tp = TOKEN_PRIVILEGES {
        PrivilegeCount: 1,
        Privileges: [LUID_AND_ATTRIBUTES {
            Luid: luid,
            Attributes: SE_PRIVILEGE_ENABLED,
        }],
    };
    if unsafe {
        AdjustTokenPrivileges(
            token,
            0,
            &raw const tp,
            0,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    } == 0
    {
        let err = unsafe { GetLastError() };
        return Err(format!("シャットダウン特権の有効化に失敗しました (エラーコード: {err})。"));
    }
    let last_err = unsafe { GetLastError() };
    if last_err != ERROR_SUCCESS {
        return Err(format!("シャットダウン特権の付与が許可されませんでした (エラーコード: {last_err})。"));
    }
    Ok(())
}

fn confirm_and_run_power_action<F>(title: &str, msg: &str, is_warning: bool, op: F)
where
    F: FnOnce() -> Result<(), String>,
{
    let hwnd_main = with_state(|state| state.hwnd_main).unwrap_or(0);
    if !ask_confirm_default_no_dialog(hwnd_main, title, msg, is_warning) {
        return;
    }
    if let Err(err) = op() {
        show_error_dialog(title, &err);
    }
}

pub fn action_power_sleep() {
    confirm_and_run_power_action(
        "スリープ",
        "コンピューターをスリープ状態にしますか？",
        false,
        || {
            let _ = enable_shutdown_privilege();
            if unsafe { SetSuspendState(0, 0, 0) } == 0 {
                let err = unsafe { GetLastError() };
                return Err(format!("スリープへの移行に失敗しました (エラーコード: {err})。"));
            }
            Ok(())
        },
    );
}

pub fn action_power_hibernate() {
    confirm_and_run_power_action(
        "休止状態",
        "コンピューターを休止状態にしますか？",
        false,
        || {
            let _ = enable_shutdown_privilege();
            if unsafe { SetSuspendState(1, 0, 0) } == 0 {
                let err = unsafe { GetLastError() };
                return Err(format!("休止状態への移行に失敗しました (エラーコード: {err})。"));
            }
            Ok(())
        },
    );
}

pub fn action_power_lock() {
    if unsafe { LockWorkStation() } == 0 {
        let err = unsafe { GetLastError() };
        show_error_dialog(
            "ロック",
            &format!("画面のロックに失敗しました (エラーコード: {err})。"),
        );
    }
}

pub fn action_power_sign_out() {
    confirm_and_run_power_action(
        "サインアウト",
        "現在のWindowsセッションからサインアウトしますか？\n保存されていない作業内容は失われる可能性があります。",
        true,
        || {
            if unsafe { ExitWindowsEx(EWX_LOGOFF, SHTDN_REASON_FLAG_PLANNED) } == 0 {
                let err = unsafe { GetLastError() };
                return Err(format!("サインアウトに失敗しました (エラーコード: {err})。"));
            }
            Ok(())
        },
    );
}

pub fn action_power_restart() {
    confirm_and_run_power_action(
        "再起動",
        "コンピューターを再起動しますか？\n保存されていない作業内容は失われる可能性があります。",
        true,
        || {
            enable_shutdown_privilege()?;
            if unsafe { ExitWindowsEx(EWX_REBOOT, SHTDN_REASON_FLAG_PLANNED) } == 0 {
                let err = unsafe { GetLastError() };
                return Err(format!("再起動に失敗しました (エラーコード: {err})。"));
            }
            Ok(())
        },
    );
}

pub fn action_power_shutdown() {
    confirm_and_run_power_action(
        "シャットダウン",
        "コンピューターをシャットダウンしますか？\n保存されていない作業内容は失われる可能性があります。",
        true,
        || {
            enable_shutdown_privilege()?;
            if unsafe {
                ExitWindowsEx(EWX_SHUTDOWN | EWX_POWEROFF, SHTDN_REASON_FLAG_PLANNED)
            } == 0
            {
                let err = unsafe { GetLastError() };
                return Err(format!("シャットダウンに失敗しました (エラーコード: {err})。"));
            }
            Ok(())
        },
    );
}
