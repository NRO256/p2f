use std::path::Path;

use super::super::dialogs::show_about_dialog;
use super::super::ffi::*;
use super::super::helpers::{
    ask_confirm_default_no_dialog, play_completion_sound, show_error_dialog, show_info_dialog,
    to_pcwstr,
};
use super::super::state::{with_state, with_state_mut};
use crate::fs;

fn launch_shell_in_current_dir(exe_path: &Path, display_name: &str, reject_unc: bool) {
    let info = with_state(|state| (state.hwnd_main, state.active_pane().current_path.clone()));
    let Some((hwnd_main, raw_dir)) = info else {
        return;
    };

    if fs::is_virtual_network_path(&raw_dir) {
        show_error_dialog(
            &format!("{display_name} 起動不可"),
            "ネットワーク一覧やサーバー一覧ではシェルを起動できません。共有フォルダを開いてから操作してください。",
        );
        return;
    }

    if !exe_path.is_file() {
        show_error_dialog(
            &format!("{display_name} 起動エラー"),
            &format!("{display_name} ({}) が見つかりません。", exe_path.display()),
        );
        return;
    }

    let current_dir = if let Some(loc) = fs::parse_archive_location(&raw_dir) {
        loc.archive_path
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or(raw_dir)
    } else {
        raw_dir
    };

    if reject_unc && fs::is_unc_share_path(&current_dir) {
        show_info_dialog(
            &format!("{display_name} 起動不可"),
            "コマンドプロンプトはネットワーク共有フォルダ（UNC パス）を作業フォルダとして開けません。\n代わりに PowerShell（Ctrl+T）をご利用ください。",
        );
        return;
    }

    if !current_dir.is_dir() {
        show_error_dialog(
            &format!("{display_name} 起動エラー"),
            "現在のフォルダが見つかりません。",
        );
        return;
    }

    let op_w = to_pcwstr("open");
    let exe_str = exe_path.to_string_lossy();
    let exe_w = to_pcwstr(&exe_str);
    let dir_str = current_dir.to_string_lossy();
    let dir_w = to_pcwstr(&dir_str);

    let ret = unsafe {
        ShellExecuteW(
            hwnd_main,
            op_w.as_ptr(),
            exe_w.as_ptr(),
            std::ptr::null(),
            dir_w.as_ptr(),
            SW_SHOWNORMAL,
        )
    };
    if ret <= 32 {
        show_error_dialog(
            &format!("{display_name} 起動エラー"),
            &format!("{display_name} ({exe_str}) を起動できませんでした (コード: {ret})。"),
        );
    } else {
        with_state_mut(|state| {
            state.set_status_notice(format!("{display_name} を現在のフォルダで起動しました"));
        });
    }
}

pub(crate) fn action_open_powershell() {
    let ps_path = fs::system32_dir()
        .join("WindowsPowerShell")
        .join("v1.0")
        .join("powershell.exe");
    launch_shell_in_current_dir(&ps_path, "PowerShell", false);
}

pub(crate) fn action_open_cmd() {
    let cmd_path = fs::system32_dir().join("cmd.exe");
    launch_shell_in_current_dir(&cmd_path, "コマンドプロンプト", true);
}

pub(crate) fn action_toggle_completion_sound() {
    let enabled = with_state_mut(|state| {
        state.completion_sound = !state.completion_sound;
        state.to_config().save();
        let msg = if state.completion_sound {
            "操作完了時の効果音を有効にしました（控えめな音色）"
        } else {
            "操作完了時の効果音を消音にしました"
        };
        state.set_status_notice(msg);
        state.completion_sound
    })
    .unwrap_or(false);

    if enabled {
        play_completion_sound();
    }
}

pub(crate) fn action_show_shortcuts() {
    let msg = "\
【移動・フォーカス】
  Enter / ダブルクリック : フォルダ・書庫(ZIP/7z/TAR)を開く / ファイルを実行
  BackSpace / Alt+↑ : 親フォルダへ戻る
  Alt+← / Alt+→ : フォルダ移動履歴を戻る / 進む
  Tab : 左右ペインの切り替え
  Alt+1 / Alt+2 : 左ペイン / 右ペインへ移動
  Ctrl+L : アドレス欄へ移動（Escで一覧に戻る）
  Ctrl+= : 反対ペインを現在のフォルダに同期
  Ctrl+U : 左右ペインのフォルダを入れ替え
  Ctrl+F : フォルダ内検索・絞り込み（複数語AND / *・?ワイルドカード対応、Escで解除）
  Ctrl+D : 現在のフォルダをブックマーク登録
  Ctrl+1〜Ctrl+9 : 登録済みブックマークへ移動
  Alt+D : ドライブメニューを開く（空き容量表示・ドライブ文字キーで即移動）

【ファイル操作】
  Space : 選択状態を切り替えて次の行へ移動（連続マーク）
  F2 : 名前の変更
  F5 : 反対ペインへコピー（既定で実行前確認あり・ツールメニューで切替可）
  F6 : 反対ペインへ移動（既定で実行前確認あり・ツールメニューで切替可）
  F7 / Ctrl+Shift+N : 新規フォルダ作成
  Shift+F7 / Ctrl+Alt+N : 新規ファイル作成
  Delete : ごみ箱へ移動
  Shift+Delete : 完全に削除
  Ctrl+C / Ctrl+X / Ctrl+V : コピー / 切り取り / 貼り付け（Explorer連携・D&D受入対応）
  Ctrl+Shift+C : 選択項目のフルパスをコピー
  Ctrl+I : 選択項目の詳細・合計サイズを確認
  Ctrl+Shift+H : 選択ファイルのハッシュ値表示・改ざん検証 (SHA-256/SHA-512/SHA-1/MD5)
  Ctrl+A : すべて選択
  Shift+↑/↓ : 範囲選択

【表示・外部連携・その他】
  Ctrl+H : 隠しファイルの表示切り替え
  Ctrl+T : 現在のフォルダで PowerShell を開く
  Alt+T : ツールメニューを開く（コマンドプロンプト / 書庫圧縮・展開 / 転送確認・効果音切替）
  列見出しクリック : 名前 / サイズ / 更新日時で左右独立並び替え（拡張子順は表示・移動メニュー）
  Ctrl+R : 最新の情報に更新
  Shift+F10 / アプリケーションキー : 右クリックメニュー表示
  Alt+F4 : 終了";
    show_info_dialog("キーボードショートカット一覧", msg);
}

const PORTAL_URL: &str = "https://nro256.github.io/portal/";
const RELEASES_URL: &str = "https://github.com/NRO256/p2f/releases";

fn is_allowed_external_url(url: &str) -> bool {
    url.starts_with("https://")
}

fn open_external_url(url: &str, err_title: &str) {
    if !is_allowed_external_url(url) {
        show_error_dialog(err_title, "安全な HTTPS 以外の URL は開けません。");
        return;
    }
    let hwnd_main = with_state(|state| state.hwnd_main).unwrap_or(0);
    let op_w = to_pcwstr("open");
    let url_w = to_pcwstr(url);
    let ret = unsafe {
        ShellExecuteW(
            hwnd_main,
            op_w.as_ptr(),
            url_w.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            SW_SHOWNORMAL,
        )
    };
    if ret <= 32 {
        show_error_dialog(
            err_title,
            &format!("ブラウザで URL を開けませんでした (コード: {ret})。\n{url}"),
        );
    }
}

pub(crate) fn action_open_portal() {
    open_external_url(PORTAL_URL, "公開ポータルサイトを開けませんでした");
}

pub(crate) fn action_open_releases() {
    open_external_url(
        RELEASES_URL,
        "ダウンロード・リリースページを開けませんでした",
    );
}

pub(crate) fn action_show_about() {
    let hwnd_main = with_state(|state| state.hwnd_main).unwrap_or(0);
    show_about_dialog(hwnd_main);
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
        return Err(format!(
            "プロセストークンの取得に失敗しました (エラーコード: {err})。"
        ));
    }
    let _token_guard = HandleGuard(token);

    let priv_name = to_pcwstr("SeShutdownPrivilege");
    let mut luid = LUID::default();
    if unsafe { LookupPrivilegeValueW(std::ptr::null(), priv_name.as_ptr(), &raw mut luid) } == 0 {
        let err = unsafe { GetLastError() };
        return Err(format!(
            "シャットダウン特権の参照に失敗しました (エラーコード: {err})。"
        ));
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
        return Err(format!(
            "シャットダウン特権の有効化に失敗しました (エラーコード: {err})。"
        ));
    }
    let last_err = unsafe { GetLastError() };
    if last_err != ERROR_SUCCESS {
        return Err(format!(
            "シャットダウン特権の付与が許可されませんでした (エラーコード: {last_err})。"
        ));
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

pub(crate) fn action_power_suspend(hibernate: bool) {
    let (title, state_label) = if hibernate {
        ("休止状態", "休止状態")
    } else {
        ("スリープ", "スリープ状態")
    };
    confirm_and_run_power_action(
        title,
        &format!("コンピューターを{state_label}にしますか？"),
        false,
        || {
            let _ = enable_shutdown_privilege();
            if unsafe { SetSuspendState(u8::from(hibernate), 0, 0) } == 0 {
                let err = unsafe { GetLastError() };
                return Err(format!(
                    "{title}への移行に失敗しました (エラーコード: {err})。"
                ));
            }
            Ok(())
        },
    );
}

fn exit_windows_with_privilege(title: &str, msg: &str, flags: UINT) {
    confirm_and_run_power_action(title, msg, true, || {
        enable_shutdown_privilege()?;
        if unsafe { ExitWindowsEx(flags, SHTDN_REASON_FLAG_PLANNED) } == 0 {
            let err = unsafe { GetLastError() };
            return Err(format!("{title}に失敗しました (エラーコード: {err})。"));
        }
        Ok(())
    });
}

pub(crate) fn action_power_lock() {
    if unsafe { LockWorkStation() } == 0 {
        let err = unsafe { GetLastError() };
        show_error_dialog(
            "ロック",
            &format!("画面のロックに失敗しました (エラーコード: {err})。"),
        );
    }
}

pub(crate) fn action_power_sign_out() {
    confirm_and_run_power_action(
        "サインアウト",
        "現在のWindowsセッションからサインアウトしますか？\n保存されていない作業内容は失われる可能性があります。",
        true,
        || {
            if unsafe { ExitWindowsEx(EWX_LOGOFF, SHTDN_REASON_FLAG_PLANNED) } == 0 {
                let err = unsafe { GetLastError() };
                return Err(format!(
                    "サインアウトに失敗しました (エラーコード: {err})。"
                ));
            }
            Ok(())
        },
    );
}

pub(crate) fn action_power_restart() {
    exit_windows_with_privilege(
        "再起動",
        "コンピューターを再起動しますか？\n保存されていない作業内容は失われる可能性があります。",
        EWX_REBOOT,
    );
}

pub(crate) fn action_power_shutdown() {
    exit_windows_with_privilege(
        "シャットダウン",
        "コンピューターをシャットダウンしますか？\n保存されていない作業内容は失われる可能性があります。",
        EWX_SHUTDOWN | EWX_POWEROFF,
    );
}

#[cfg(test)]
mod tests {
    use super::{PORTAL_URL, RELEASES_URL, is_allowed_external_url};

    #[test]
    fn test_help_external_urls() {
        assert_eq!(PORTAL_URL, "https://nro256.github.io/portal/");
        assert_eq!(RELEASES_URL, "https://github.com/NRO256/p2f/releases");
        assert!(is_allowed_external_url(PORTAL_URL));
        assert!(is_allowed_external_url(RELEASES_URL));
        assert!(!is_allowed_external_url("http://example.com"));
        assert!(!is_allowed_external_url("file:///C:/Windows/notepad.exe"));
        assert!(!is_allowed_external_url("javascript:alert(1)"));
    }
}
