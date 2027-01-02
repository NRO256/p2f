use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};

use super::super::dialogs::{prompt_input, run_with_progress_dialog};
use super::super::ffi::HWND;
use super::super::helpers::{
    ask_confirm_default_no_dialog, play_completion_sound, show_error_dialog, show_info_dialog,
};
use super::super::state::{with_state, with_state_mut};
use super::{
    ArchiveTaskResult, WriteBlockReason, check_path_writable, classify_archive_task_result,
    refresh_panes_with_affected, selected_single_entry,
};
use crate::fs;

const DANGEROUS_ARCHIVE_EXTENSIONS: &[&str] = &[
    "exe",
    "com",
    "bat",
    "cmd",
    "msi",
    "msp",
    "mst",
    "ps1",
    "psm1",
    "psd1",
    "vbs",
    "vbe",
    "js",
    "jse",
    "wsf",
    "wsh",
    "hta",
    "scr",
    "pif",
    "lnk",
    "reg",
    "msc",
    "cpl",
    "jar",
    "dll",
    "ocx",
    "sys",
    "drv",
    "inf",
    "url",
    "appref-ms",
    "chm",
    "iso",
    "img",
    "vhd",
    "vhdx",
];

pub(crate) fn is_potentially_dangerous_archive_entry(name: &str) -> bool {
    let cleaned = name.trim().trim_end_matches('.');
    let Some(ext) = Path::new(cleaned).extension().and_then(|e| e.to_str()) else {
        return false;
    };
    DANGEROUS_ARCHIVE_EXTENSIONS
        .iter()
        .any(|d| ext.eq_ignore_ascii_case(d))
}

fn propagate_zone_identifier(src_archive: &Path, dst_file: &Path) -> bool {
    let mut src_ads = src_archive.as_os_str().to_os_string();
    src_ads.push(":Zone.Identifier");
    let Ok(data) = std::fs::read(Path::new(&src_ads)) else {
        return false;
    };
    if data.is_empty() {
        return false;
    }
    let mut dst_ads = dst_file.as_os_str().to_os_string();
    dst_ads.push(":Zone.Identifier");
    std::fs::write(Path::new(&dst_ads), &data).is_ok()
}

fn archive_preview_dir_for(archive_path: &Path, inner_rel: &str) -> PathBuf {
    let mut hasher = DefaultHasher::new();
    archive_path
        .to_string_lossy()
        .to_lowercase()
        .hash(&mut hasher);
    inner_rel.to_lowercase().hash(&mut hasher);
    fs::archive_preview_root().join(format!("{:016x}", hasher.finish()))
}

fn open_extracted_archive_entry(loc: &fs::ArchiveLocation, preview_root: &Path, entry_name: &str) {
    let extracted = loc.temp_extract_base(preview_root).join(entry_name);
    if !extracted.exists() {
        show_error_dialog(
            "書庫ファイルを開くエラー",
            "書庫から該当ファイルを抽出できませんでした。",
        );
        return;
    }
    // 元書庫に Mark-of-the-Web (Zone.Identifier ADS) がある場合は展開先へ伝播する
    let _ = propagate_zone_identifier(&loc.archive_path, &extracted);
    if fs::is_archive_file_name(entry_name) && extracted.is_file() {
        let nav_err = with_state_mut(|state| {
            state.status_notice = None;
            let pane = state.active_pane_mut();
            let r = pane.load_directory(&extracted);
            if r.is_ok() {
                pane.set_focus();
            }
            state.update_title_and_status();
            r.err()
        })
        .flatten();
        if let Some(e) = nav_err {
            show_error_dialog("書庫を開くエラー", &e);
        }
    } else {
        super::super::wndproc::open_file_with_default_app(&extracted);
    }
}

pub(crate) fn action_open_archive_file(loc: &fs::ArchiveLocation, entry_name: &str) {
    let hwnd_main = with_state(|state| state.hwnd_main).unwrap_or(0);
    if !fs::is_archive_file_name(entry_name) && is_potentially_dangerous_archive_entry(entry_name) {
        let msg = format!(
            "書庫内のファイル「{entry_name}」はプログラムまたはスクリプトとして実行される可能性があります。\n信頼できる提供元の書庫である場合のみ開いてください。\n\n本当に開きますか？"
        );
        if !ask_confirm_default_no_dialog(hwnd_main, "危険なファイル形式の確認", &msg, true)
        {
            with_state_mut(|state| {
                state.set_status_notice("書庫内ファイルを開く操作をキャンセルしました");
            });
            return;
        }
    }
    let inner_rel = loc.join_inner(entry_name);
    let preview_root = archive_preview_dir_for(&loc.archive_path, &inner_rel);

    let arc_path = loc.archive_path.clone();
    let rel_clone = inner_rel.clone();
    let dir_clone = preview_root.clone();
    let name_owned = entry_name.to_string();

    let res = run_with_progress_dialog(
        hwnd_main,
        "書庫内のファイルを開いています",
        &format!("抽出中: {entry_name}"),
        move |reporter| {
            let mut last_tick = 0u64;
            fs::extract_archive_items_to_temp(
                &arc_path,
                &[rel_clone],
                &dir_clone,
                reporter.cancel_flag(),
                &mut |elapsed_ms| {
                    let secs = elapsed_ms / 100;
                    if secs != last_tick || last_tick == 0 {
                        last_tick = secs;
                        let bar = ((elapsed_ms / 120) % 100) * 10;
                        reporter.update(
                            &format!("{name_owned} を一時フォルダへ抽出中..."),
                            &format!("経過時間: {:.1} 秒", elapsed_ms as f64 / 1000.0),
                            bar,
                            1000,
                        );
                    }
                },
            )
        },
    );

    match classify_archive_task_result(res) {
        ArchiveTaskResult::Completed => {
            open_extracted_archive_entry(loc, &preview_root, entry_name);
        }
        ArchiveTaskResult::Cancelled | ArchiveTaskResult::DialogFailed => {
            with_state_mut(|state| {
                state.set_status_notice("書庫ファイルの展開をキャンセルしました");
            });
        }
        ArchiveTaskResult::Failed(e) => {
            show_error_dialog("書庫ファイルを開くエラー", &e);
        }
    }
}

fn default_archive_name(names: &[String], current_dir: &Path) -> String {
    if names.len() == 1 {
        let single = &names[0];
        let p = Path::new(single);
        let stem = p
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| single.clone());
        format!("{stem}.zip")
    } else {
        let folder = current_dir
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "archive".to_string());
        format!("{folder}.zip")
    }
}

pub(super) struct ArchiveTaskSpec<'a> {
    pub dlg_title: &'a str,
    pub initial_detail: &'a str,
    pub progress_detail: String,
    pub select_name: Option<&'a str>,
    pub affected_paths: &'a [PathBuf],
    pub success_notice: &'a str,
    pub cancel_notice: &'a str,
    pub err_title: &'a str,
}

pub(super) fn run_archive_task<F>(hwnd_main: HWND, spec: ArchiveTaskSpec<'_>, work_fn: F)
where
    F: FnOnce(
            &std::sync::atomic::AtomicBool,
            &mut dyn FnMut(u64),
        ) -> Result<fs::ArchiveOutcome, String>
        + Send
        + 'static,
{
    let progress_detail = spec.progress_detail;
    let res = run_with_progress_dialog(
        hwnd_main,
        spec.dlg_title,
        spec.initial_detail,
        move |reporter| {
            let mut last_tick_pulse = 0u64;
            work_fn(reporter.cancel_flag(), &mut |elapsed_ms| {
                let secs = elapsed_ms / 100;
                if secs != last_tick_pulse || last_tick_pulse == 0 {
                    last_tick_pulse = secs;
                    let bar = ((elapsed_ms / 120) % 100) * 10;
                    reporter.update(
                        &progress_detail,
                        &format!("経過時間: {:.1} 秒", elapsed_ms as f64 / 1000.0),
                        bar,
                        1000,
                    );
                }
            })
        },
    );

    match classify_archive_task_result(res) {
        ArchiveTaskResult::Completed => {
            refresh_panes_with_affected(spec.select_name, spec.affected_paths);
            with_state_mut(|state| {
                state.set_status_notice(spec.success_notice);
            });
            play_completion_sound();
        }
        ArchiveTaskResult::Cancelled => {
            refresh_panes_with_affected(None, spec.affected_paths);
            with_state_mut(|state| {
                state.set_status_notice(spec.cancel_notice);
            });
        }
        ArchiveTaskResult::Failed(e) => {
            refresh_panes_with_affected(None, spec.affected_paths);
            show_error_dialog(spec.err_title, &e);
        }
        ArchiveTaskResult::DialogFailed => {}
    }
}

fn is_self_compress_target(item_names: &[String], archive_name: &str) -> bool {
    item_names
        .iter()
        .any(|name| fs::components_equal_ignore_case(name, archive_name))
}

fn validate_extract_destination(dst_dir: &Path) -> Result<(), &'static str> {
    if dst_dir.as_os_str().is_empty() {
        return Err("展開先パスが無効です。");
    }
    if fs::is_virtual_network_path(dst_dir) {
        return Err(
            "ネットワーク一覧やサーバー一覧へは展開できません。共有フォルダを指定してください。",
        );
    }
    if fs::is_under_archive_preview_root(dst_dir) {
        return Err("入れ子書庫（一時展開先）配下へは展開できません。");
    }
    if fs::parse_archive_location(dst_dir).is_some() {
        return Err("書庫ファイル内へ直接展開することはできません。");
    }
    if dst_dir.is_file() {
        return Err("展開先に同名のファイルが存在するためフォルダを作成できません。");
    }
    Ok(())
}

fn confirm_archive_overwrite(
    hwnd_main: HWND,
    dst_archive: &Path,
    archive_name: &str,
) -> Option<bool> {
    match std::fs::symlink_metadata(dst_archive) {
        Ok(meta) => {
            if fs::is_link_or_junction(dst_archive, &meta) {
                show_error_dialog(
                    "書庫圧縮エラー",
                    "出力先がシンボリックリンクまたはジャンクションのため上書きできません。",
                );
                return None;
            }
            if meta.is_dir() {
                show_error_dialog(
                    "書庫圧縮エラー",
                    "出力先と同じ名前のフォルダが既に存在します。",
                );
                return None;
            }
            let msg = format!("「{archive_name}」は既に存在します。\n上書きしてもよろしいですか？");
            if !ask_confirm_default_no_dialog(hwnd_main, "上書き確認", &msg, true) {
                return None;
            }
            Some(true)
        }
        Err(_) => Some(false),
    }
}

pub(crate) fn action_zip_compress() {
    let info = with_state(|state| {
        let pane = state.active_pane();
        if pane.is_in_archive() {
            return None;
        }
        let names: Vec<String> = pane
            .get_actionable_selected_entries()
            .into_iter()
            .map(|e| e.name.clone())
            .collect();
        if names.is_empty() {
            None
        } else {
            Some((state.hwnd_main, pane.current_path.clone(), names))
        }
    })
    .flatten();

    let Some((hwnd_main, current_dir, item_names)) = info else {
        return;
    };

    match check_path_writable(&current_dir) {
        Ok(()) => {}
        Err(WriteBlockReason::VirtualNetwork) => {
            show_error_dialog(
                "書庫圧縮不可",
                "ネットワーク一覧やサーバー一覧では書庫圧縮できません。",
            );
            return;
        }
        Err(WriteBlockReason::NestedArchivePreview) => {
            show_error_dialog(
                "書庫圧縮不可",
                "入れ子書庫（一時展開先）は読み取り専用のため書庫を作成できません。",
            );
            return;
        }
    }

    let initial_name = default_archive_name(&item_names, &current_dir);
    let Some(input_name) = prompt_input(
        hwnd_main,
        "書庫の作成 (ZIP / 7z / TAR)",
        "作成する書庫ファイル名を入力してください (.zip / .7z / .tar)(&N):",
        &initial_name,
        true,
    ) else {
        return;
    };

    let archive_name = fs::normalize_archive_filename(&input_name);
    if let Err(e) = fs::validate_archive_entry_name(&archive_name) {
        show_error_dialog("書庫圧縮エラー", &e);
        return;
    }
    if is_self_compress_target(&item_names, &archive_name) {
        show_error_dialog(
            "書庫圧縮エラー",
            "選択した項目自身と同じ名前の書庫へ圧縮することはできません。",
        );
        return;
    }
    let dst_archive = current_dir.join(&archive_name);

    let Some(overwrite_existing) =
        confirm_archive_overwrite(hwnd_main, &dst_archive, &archive_name)
    else {
        return;
    };

    static COMPRESS_TMP_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    let seq = COMPRESS_TMP_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let item_count = item_names.len();
    let tmp_archive = current_dir.join(format!(
        ".p2f_compress_{}_{}_{}",
        std::process::id(),
        seq,
        archive_name
    ));
    let affected = [dst_archive.clone()];
    run_archive_task(
        hwnd_main,
        ArchiveTaskSpec {
            dlg_title: "書庫圧縮を実行中",
            initial_detail: &format!("圧縮先: {archive_name}"),
            progress_detail: format!("{archive_name} に {item_count} 件を圧縮中..."),
            select_name: Some(&archive_name),
            affected_paths: &affected,
            success_notice: &format!("書庫圧縮完了: {archive_name}"),
            cancel_notice: "書庫圧縮をキャンセルしました",
            err_title: "書庫圧縮エラー",
        },
        move |cancel, on_tick| {
            if !overwrite_existing {
                return fs::compress_to_archive(
                    &current_dir,
                    &item_names,
                    &dst_archive,
                    cancel,
                    on_tick,
                );
            }
            let _ = std::fs::remove_file(&tmp_archive);
            let res =
                fs::compress_to_archive(&current_dir, &item_names, &tmp_archive, cancel, on_tick);
            match res {
                Ok(fs::ArchiveOutcome::Completed) => {
                    if let Err(e) = fs::replace_file_safely(&tmp_archive, &dst_archive) {
                        let _ = std::fs::remove_file(&tmp_archive);
                        return Err(e);
                    }
                    Ok(fs::ArchiveOutcome::Completed)
                }
                other => {
                    let _ = std::fs::remove_file(&tmp_archive);
                    other
                }
            }
        },
    );
}

pub(crate) fn action_zip_extract() {
    let info = selected_single_entry(true)
        .filter(|(_, _, name, _)| fs::is_extractable_archive_name(name))
        .and_then(|(hwnd_main, archive_path, archive_name, _)| {
            with_state(|state| {
                let pane = state.active_pane();
                if pane.is_in_archive() || pane.is_virtual_network() {
                    return None;
                }
                Some((
                    hwnd_main,
                    pane.current_path.clone(),
                    archive_path,
                    archive_name,
                ))
            })
            .flatten()
        });

    let Some((hwnd_main, current_dir, archive_path, archive_name)) = info else {
        show_info_dialog(
            "書庫ファイルの展開",
            "展開したい書庫ファイル (.zip / .7z / .tar 等) を1つ選択してください。",
        );
        return;
    };

    let stripped = fs::strip_archive_extension(&archive_name);
    let default_folder = if stripped.is_empty() {
        "extracted".to_string()
    } else {
        stripped.to_string()
    };

    let Some(target_input) = prompt_input(
        hwnd_main,
        "書庫ファイルの展開",
        "展開先フォルダ名またはパスを入力してください(&P):",
        &default_folder,
        false,
    ) else {
        return;
    };

    let trimmed = target_input.trim();
    if trimmed.is_empty() {
        return;
    }

    let raw_target = PathBuf::from(trimmed);
    let combined = if raw_target.is_absolute() {
        raw_target
    } else {
        current_dir.join(raw_target)
    };
    let dst_dir = fs::normalize_user_path(&combined.to_string_lossy());

    if let Err(msg) = validate_extract_destination(&dst_dir) {
        show_error_dialog("書庫展開エラー", msg);
        return;
    }

    let focus_name = dst_dir
        .parent()
        .filter(|p| fs::paths_equal_ignore_case(p, &current_dir))
        .and_then(|_| dst_dir.file_name())
        .map(|n| n.to_string_lossy().into_owned());

    let dst_display = dst_dir.to_string_lossy().into_owned();
    let affected = [dst_dir.clone()];
    run_archive_task(
        hwnd_main,
        ArchiveTaskSpec {
            dlg_title: "書庫展開を実行中",
            initial_detail: &format!("展開中: {archive_name}"),
            progress_detail: format!("{archive_name} を展開中..."),
            select_name: focus_name.as_deref(),
            affected_paths: &affected,
            success_notice: &format!("書庫展開完了: {dst_display}"),
            cancel_notice: "書庫展開をキャンセルしました",
            err_title: "書庫展開エラー",
        },
        move |cancel, on_tick| fs::extract_archive(&archive_path, &dst_dir, cancel, on_tick),
    );
}

#[cfg(test)]
mod tests {
    use super::{
        default_archive_name, is_potentially_dangerous_archive_entry, is_self_compress_target,
        propagate_zone_identifier, validate_extract_destination,
    };
    use crate::fs::{
        NETWORK_ROOT_STR, archive_preview_root, is_archive_file_name, normalize_archive_filename,
    };
    use std::path::Path;

    #[test]
    fn test_archive_name_helpers() {
        assert!(is_archive_file_name("archive.zip"));
        assert!(is_archive_file_name("ARCHIVE.ZIP"));
        assert!(is_archive_file_name("backup.7z"));
        assert!(is_archive_file_name("bundle.tar"));
        assert!(!is_archive_file_name("archive.txt"));
        assert!(!is_archive_file_name("zip"));

        assert_eq!(normalize_archive_filename("backup"), "backup.zip");
        assert_eq!(normalize_archive_filename("backup.zip"), "backup.zip");
        assert_eq!(normalize_archive_filename("Backup.7Z"), "Backup.7Z");

        assert_eq!(
            default_archive_name(&["report.txt".to_string()], Path::new("C:\\Work")),
            "report.zip"
        );
        assert_eq!(
            default_archive_name(
                &["a.txt".to_string(), "b.txt".to_string()],
                Path::new("C:\\Work")
            ),
            "Work.zip"
        );
    }

    #[test]
    fn test_self_compress_and_extract_destination_guards() {
        assert!(is_self_compress_target(
            &["Data.zip".to_string(), "note.txt".to_string()],
            "data.zip"
        ));
        assert!(!is_self_compress_target(
            &["note.txt".to_string()],
            "data.zip"
        ));

        assert!(validate_extract_destination(Path::new("")).is_err());
        assert!(validate_extract_destination(Path::new(NETWORK_ROOT_STR)).is_err());
        assert!(validate_extract_destination(Path::new(r"\\SERVER01")).is_err());
        assert!(
            validate_extract_destination(&archive_preview_root().join("nested").join("out"))
                .is_err()
        );
    }

    #[test]
    fn test_dangerous_archive_entry_detection() {
        for dangerous in [
            "setup.exe",
            "INSTALL.MSI",
            "run.bat",
            "script.CMD",
            "payload.ps1",
            "macro.vbs",
            "loader.js",
            "dropper.hta",
            "invoice.pdf.exe",
            "shortcut.lnk",
            "settings.reg",
            "screen.scr",
            "helper.dll",
            "app.jar",
            "spoof.exe ",
        ] {
            assert!(
                is_potentially_dangerous_archive_entry(dangerous),
                "should flag {dangerous:?} as dangerous"
            );
        }

        for safe in [
            "readme.txt",
            "manual.pdf",
            "photo.jpg",
            "nested.zip",
            "report.docx",
            "Makefile",
            "data.csv",
        ] {
            assert!(
                !is_potentially_dangerous_archive_entry(safe),
                "should treat {safe:?} as non-executable"
            );
        }
    }

    #[test]
    fn test_propagate_zone_identifier_ads() {
        let base = std::env::temp_dir().join("p2f_phase4_motw_test");
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();

        let src_with_motw = base.join("downloaded.zip");
        let dst_with_motw = base.join("extracted_motw.txt");
        let src_clean = base.join("local.zip");
        let dst_clean = base.join("extracted_clean.txt");
        std::fs::write(&src_with_motw, b"zip1").unwrap();
        std::fs::write(&dst_with_motw, b"body1").unwrap();
        std::fs::write(&src_clean, b"zip2").unwrap();
        std::fs::write(&dst_clean, b"body2").unwrap();

        // 元書庫に Zone.Identifier が無い場合は作成しない
        assert!(!propagate_zone_identifier(&src_clean, &dst_clean));
        let mut clean_ads = dst_clean.as_os_str().to_os_string();
        clean_ads.push(":Zone.Identifier");
        assert!(std::fs::read(Path::new(&clean_ads)).is_err());

        // 元書庫に Zone.Identifier がある場合は同じ内容を伝播する（NTFS 環境）
        let motw_body = b"[ZoneTransfer]\r\nZoneId=3\r\n";
        let mut src_ads = src_with_motw.as_os_str().to_os_string();
        src_ads.push(":Zone.Identifier");
        if std::fs::write(Path::new(&src_ads), motw_body).is_ok() {
            assert!(propagate_zone_identifier(&src_with_motw, &dst_with_motw));
            let mut dst_ads = dst_with_motw.as_os_str().to_os_string();
            dst_ads.push(":Zone.Identifier");
            assert_eq!(std::fs::read(Path::new(&dst_ads)).unwrap(), motw_body);
        }

        let _ = std::fs::remove_dir_all(&base);
    }
}
