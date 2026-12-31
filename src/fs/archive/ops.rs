use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};

use super::super::{
    ArchiveOutcome, DirectoryLoadError, components_equal_ignore_case, paths_equal_ignore_case,
};
use super::command::{
    NON_INTERACTIVE_7Z_PASS_ARG, abs_path, escape_7z_local_arg, escape_tar_rel_arg, find_7z_exe,
    find_tar_exe, normalize_tar_extract_arg, push_7z_archive_item_args, run_command_with_cancel,
    to_os_arg,
};
use super::parse::{
    list_archive_directory_cancellable, list_archive_raw_entries_cancellable,
    validate_archive_extract_limits, validate_archive_selected_extract_limits,
};
use super::temp::TempDirGuard;
use super::{
    ArchiveLocation, is_archive_self_or_ancestor, is_compound_tar_name, is_safe_archive_rel_path,
    validate_archive_entry_name,
};

pub fn compress_to_archive(
    src_base_dir: &Path,
    item_names: &[String],
    dst_archive: &Path,
    cancel: &AtomicBool,
    on_tick: &mut dyn FnMut(u64),
) -> Result<ArchiveOutcome, String> {
    if item_names.is_empty() {
        return Err("圧縮する項目が選択されていません".to_string());
    }

    let abs_dst = abs_path(dst_archive);
    for name in item_names {
        let src = src_base_dir.join(name);
        if is_archive_self_or_ancestor(&src, &abs_dst) {
            return Err(
                "書庫ファイル自身またはその親フォルダを圧縮対象に含めることはできません"
                    .to_string(),
            );
        }
        ensure_no_symlinks_recursive(&src)?;
    }

    if !is_compound_tar_name(&abs_dst.to_string_lossy())
        && let Some(exe_7z) = find_7z_exe()
    {
        let mut cmd = Command::new(exe_7z);
        cmd.current_dir(src_base_dir)
            .args(["a", "-y", "--"])
            .arg(&abs_dst);
        for name in item_names {
            cmd.arg(escape_7z_local_arg(name));
        }
        return run_command_with_cancel(&mut cmd, cancel, on_tick, Some(&abs_dst), "書庫圧縮失敗");
    }

    let mut cmd = Command::new(find_tar_exe());
    cmd.arg("-a")
        .arg("-c")
        .arg("-f")
        .arg(&abs_dst)
        .arg("-C")
        .arg(src_base_dir)
        .arg("--");
    for name in item_names {
        cmd.arg(escape_tar_rel_arg(name));
    }

    run_command_with_cancel(&mut cmd, cancel, on_tick, Some(&abs_dst), "書庫圧縮失敗")
}

pub fn extract_archive(
    archive_path: &Path,
    dst_dir: &Path,
    cancel: &AtomicBool,
    on_tick: &mut dyn FnMut(u64),
) -> Result<ArchiveOutcome, String> {
    let abs_archive = abs_path(archive_path);
    // 展開前にZip Slip検証・暗号化ヘッダ確認・Zip Bomb上限検査を実施
    let raw_entries = match list_archive_raw_entries_cancellable(&abs_archive, cancel) {
        Ok(entries) => entries,
        Err(DirectoryLoadError::Cancelled) => return Ok(ArchiveOutcome::Cancelled),
        Err(e) => return Err(e.into_message()),
    };
    validate_archive_extract_limits(&raw_entries)?;
    fs::create_dir_all(dst_dir).map_err(|e| format!("展開先フォルダを作成できません: {e}"))?;

    if !is_compound_tar_name(&abs_archive.to_string_lossy())
        && let Some(exe_7z) = find_7z_exe()
    {
        let out_switch = format!("-o{}", dst_dir.to_string_lossy());
        let mut cmd = Command::new(exe_7z);
        cmd.args(["x", "-y", "-aoa", NON_INTERACTIVE_7Z_PASS_ARG])
            .arg(out_switch)
            .arg("--")
            .arg(&abs_archive);
        return run_command_with_cancel(&mut cmd, cancel, on_tick, None, "書庫展開失敗");
    }

    let mut cmd = Command::new(find_tar_exe());
    cmd.arg("-x")
        .arg("-f")
        .arg(&abs_archive)
        .arg("-C")
        .arg(dst_dir);
    run_command_with_cancel(&mut cmd, cancel, on_tick, None, "書庫展開失敗")
}

fn reject_7z_wildcards(rel: &str) -> Result<(), String> {
    if rel.contains(['*', '?']) {
        return Err(format!(
            "ワイルドカード文字 (*, ?) を含む書庫内項目は安全のため操作できません: {rel}"
        ));
    }
    Ok(())
}

fn reject_tar_globs(rel: &str) -> Result<(), String> {
    if rel.contains(['*', '?', '[', ']']) {
        return Err(format!(
            "グロブ文字 (*, ?, [, ]) を含む書庫内項目は安全のため操作できません: {rel}"
        ));
    }
    Ok(())
}

pub fn extract_archive_items_to_temp(
    archive_path: &Path,
    inner_paths: &[String],
    temp_dir: &Path,
    cancel: &AtomicBool,
    on_tick: &mut dyn FnMut(u64),
) -> Result<ArchiveOutcome, String> {
    if inner_paths.is_empty() {
        return Ok(ArchiveOutcome::Completed);
    }
    for rel in inner_paths {
        if !is_safe_archive_rel_path(rel) {
            return Err(format!("不正な書庫内パスです: {rel}"));
        }
    }
    let abs_archive = abs_path(archive_path);
    let raw_entries = match list_archive_raw_entries_cancellable(&abs_archive, cancel) {
        Ok(entries) => entries,
        Err(DirectoryLoadError::Cancelled) => return Ok(ArchiveOutcome::Cancelled),
        Err(e) => return Err(e.into_message()),
    };
    validate_archive_selected_extract_limits(&raw_entries, inner_paths)?;
    fs::create_dir_all(temp_dir).map_err(|e| format!("一時展開フォルダを作成できません: {e}"))?;

    if !is_compound_tar_name(&abs_archive.to_string_lossy())
        && let Some(exe_7z) = find_7z_exe()
    {
        for rel in inner_paths {
            reject_7z_wildcards(rel)?;
        }
        let out_switch = format!("-o{}", temp_dir.to_string_lossy());
        let os_items: Vec<String> = inner_paths.iter().map(|r| to_os_arg(r)).collect();
        let mut cmd = Command::new(exe_7z);
        cmd.args(["x", "-y", "-aoa", NON_INTERACTIVE_7Z_PASS_ARG])
            .arg(out_switch);
        push_7z_archive_item_args(&mut cmd, &abs_archive, os_items.iter().map(String::as_str));
        return run_command_with_cancel(&mut cmd, cancel, on_tick, None, "書庫項目抽出失敗");
    }

    for rel in inner_paths {
        reject_tar_globs(rel)?;
    }
    let mut cmd = Command::new(find_tar_exe());
    cmd.arg("-x")
        .arg("-f")
        .arg(&abs_archive)
        .arg("-C")
        .arg(temp_dir)
        .arg("--");
    for rel in inner_paths {
        cmd.arg(normalize_tar_extract_arg(rel));
    }
    run_command_with_cancel(&mut cmd, cancel, on_tick, None, "書庫項目抽出失敗")
}

fn copy_path_into_stage(src: &Path, dst: &Path, cancel: &AtomicBool) -> Result<bool, String> {
    if cancel.load(Ordering::Relaxed) {
        return Ok(false);
    }
    let meta = fs::symlink_metadata(src).map_err(|e| format!("追加元の参照失敗: {e}"))?;
    let ft = meta.file_type();
    if crate::fs::is_link_or_junction(src, &meta) {
        return Err(format!(
            "シンボリックリンクまたはジャンクションは書庫へ追加できません: {}",
            src.display()
        ));
    }
    if ft.is_dir() {
        fs::create_dir_all(dst).map_err(|e| format!("一時フォルダ作成失敗: {e}"))?;
        let entries = fs::read_dir(src).map_err(|e| format!("フォルダ読み込み失敗: {e}"))?;
        for entry_res in entries {
            if cancel.load(Ordering::Relaxed) {
                return Ok(false);
            }
            let entry = entry_res.map_err(|e| format!("項目読み込み失敗: {e}"))?;
            if !copy_path_into_stage(&entry.path(), &dst.join(entry.file_name()), cancel)? {
                return Ok(false);
            }
        }
    } else {
        if let Some(parent) = dst.parent() {
            fs::create_dir_all(parent).map_err(|e| format!("一時フォルダ作成失敗: {e}"))?;
        }
        fs::copy(src, dst).map_err(|e| format!("一時コピー失敗: {e}"))?;
    }
    Ok(true)
}

fn replace_archive_file(src: &Path, dst: &Path) -> Result<(), String> {
    super::super::move_file_replace_existing(src, dst)
        .map_err(|e| format!("書庫の更新置換に失敗しました: {e}"))
}

pub fn replace_file_safely(src_tmp: &Path, dst: &Path) -> Result<(), String> {
    use std::sync::atomic::AtomicU64;
    static SEQ: AtomicU64 = AtomicU64::new(0);

    let parent = dst
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let same_dir = src_tmp
        .parent()
        .is_some_and(|sp| paths_equal_ignore_case(sp, parent));

    if same_dir {
        return replace_archive_file(src_tmp, dst);
    }

    let seq = SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp_name = format!(".p2f_replace_{}_{}.tmp", std::process::id(), seq);
    let staged = parent.join(tmp_name);

    if fs::rename(src_tmp, &staged).is_err()
        && let Err(e) = fs::copy(src_tmp, &staged)
    {
        let _ = fs::remove_file(&staged);
        return Err(format!("書庫の更新コピーに失敗しました: {e}"));
    }

    if let Err(e) = replace_archive_file(&staged, dst) {
        let _ = fs::remove_file(&staged);
        return Err(e);
    }
    if src_tmp.exists() {
        let _ = fs::remove_file(src_tmp);
    }
    Ok(())
}

fn repack_with_tar(
    stage_dir: &Path,
    archive_path: &Path,
    cancel: &AtomicBool,
    on_tick: &mut dyn FnMut(u64),
    err_prefix: &str,
) -> Result<ArchiveOutcome, String> {
    let mut names = Vec::new();
    let entries = fs::read_dir(stage_dir).map_err(|e| format!("{err_prefix}: {e}"))?;
    for entry_res in entries {
        let entry = entry_res.map_err(|e| format!("{err_prefix}: {e}"))?;
        names.push(entry.file_name().to_string_lossy().into_owned());
    }

    let tmp_archive_guard = TempDirGuard::new("p2f_repack_arc")?;
    let archive_name = archive_path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "repack.zip".to_string());
    let tmp_archive = tmp_archive_guard.path().join(archive_name);

    let mut cmd = Command::new(find_tar_exe());
    cmd.arg("-a")
        .arg("-c")
        .arg("-f")
        .arg(&tmp_archive)
        .arg("-C")
        .arg(stage_dir);
    if !names.is_empty() {
        cmd.arg("--");
        for n in &names {
            cmd.arg(escape_tar_rel_arg(n));
        }
    } else {
        return Err(format!(
            "{err_prefix}: tar.exe では空の書庫を作成できません（7-Zip が必要です）"
        ));
    }

    let outcome =
        run_command_with_cancel(&mut cmd, cancel, on_tick, Some(&tmp_archive), err_prefix)?;
    if outcome == ArchiveOutcome::Completed {
        replace_file_safely(&tmp_archive, archive_path)?;
    }
    Ok(outcome)
}

fn ensure_no_symlinks_recursive(path: &Path) -> Result<(), String> {
    let meta = fs::symlink_metadata(path).map_err(|e| format!("追加元の参照失敗: {e}"))?;
    let ft = meta.file_type();
    if crate::fs::is_link_or_junction(path, &meta) {
        return Err(format!(
            "シンボリックリンクまたはジャンクションは書庫へ追加できません: {}",
            path.display()
        ));
    }
    if ft.is_dir() {
        let entries = fs::read_dir(path).map_err(|e| format!("フォルダ読み込み失敗: {e}"))?;
        for entry_res in entries {
            let entry = entry_res.map_err(|e| format!("項目読み込み失敗: {e}"))?;
            ensure_no_symlinks_recursive(&entry.path())?;
        }
    }
    Ok(())
}

pub fn add_entries_to_archive(
    loc: &ArchiveLocation,
    src_paths: &[PathBuf],
    cancel: &AtomicBool,
    on_tick: &mut dyn FnMut(u64),
) -> Result<ArchiveOutcome, String> {
    if src_paths.is_empty() {
        return Ok(ArchiveOutcome::Completed);
    }
    let abs_archive = abs_path(&loc.archive_path);
    for src in src_paths {
        if is_archive_self_or_ancestor(src, &abs_archive) {
            return Err("書庫ファイル自身をその書庫内に追加することはできません".to_string());
        }
        ensure_no_symlinks_recursive(src)?;
    }

    if let Some(exe_7z) = find_7z_exe() {
        if abs_archive.is_file() {
            match list_archive_raw_entries_cancellable(&abs_archive, cancel) {
                Ok(_) => {}
                Err(DirectoryLoadError::Cancelled) => return Ok(ArchiveOutcome::Cancelled),
                Err(e) => return Err(e.into_message()),
            }
        }
        let common_parent = src_paths[0].parent().filter(|p| {
            loc.inner_dir.is_empty()
                && src_paths
                    .iter()
                    .all(|s| s.parent().is_some_and(|sp| paths_equal_ignore_case(sp, p)))
        });

        if let Some(base_dir) = common_parent {
            let mut cmd = Command::new(exe_7z);
            cmd.current_dir(base_dir)
                .args(["a", "-y", "--"])
                .arg(&abs_archive);
            for src in src_paths {
                let Some(name) = src.file_name() else {
                    return Err("追加対象のファイル名が不正です".to_string());
                };
                cmd.arg(escape_7z_local_arg(&name.to_string_lossy()));
            }
            return run_command_with_cancel(&mut cmd, cancel, on_tick, None, "書庫への追加失敗");
        }

        let stage = TempDirGuard::new("p2f_add_stage")?;
        let target_dir = loc.temp_extract_base(stage.path());
        fs::create_dir_all(&target_dir)
            .map_err(|e| format!("ステージングフォルダ作成失敗: {e}"))?;

        let mut arg_rel_paths = Vec::with_capacity(src_paths.len());
        for src in src_paths {
            let Some(file_name) = src.file_name() else {
                return Err("追加対象のファイル名が不正です".to_string());
            };
            let dst = target_dir.join(file_name);
            if !copy_path_into_stage(src, &dst, cancel)? {
                return Ok(ArchiveOutcome::Cancelled);
            }
            let name_str = file_name.to_string_lossy();
            arg_rel_paths.push(to_os_arg(&loc.join_inner(&name_str)));
        }

        let mut cmd = Command::new(exe_7z);
        cmd.current_dir(stage.path())
            .args(["a", "-y", "--"])
            .arg(&abs_archive);
        for rel in &arg_rel_paths {
            cmd.arg(escape_7z_local_arg(rel));
        }
        return run_command_with_cancel(&mut cmd, cancel, on_tick, None, "書庫への追加失敗");
    }

    // tar.exe フォールバック: 一時展開後に追加分をコピーして再パック
    let stage = TempDirGuard::new("p2f_tar_add_stage")?;
    if extract_archive(&abs_archive, stage.path(), cancel, on_tick)? == ArchiveOutcome::Cancelled {
        return Ok(ArchiveOutcome::Cancelled);
    }
    let target_dir = loc.temp_extract_base(stage.path());
    fs::create_dir_all(&target_dir).map_err(|e| format!("追加先フォルダ作成失敗: {e}"))?;
    for src in src_paths {
        let Some(file_name) = src.file_name() else {
            return Err("追加対象のファイル名が不正です".to_string());
        };
        if !copy_path_into_stage(src, &target_dir.join(file_name), cancel)? {
            return Ok(ArchiveOutcome::Cancelled);
        }
    }
    repack_with_tar(
        stage.path(),
        &abs_archive,
        cancel,
        on_tick,
        "書庫への追加失敗",
    )
}

pub fn delete_from_archive(
    archive_path: &Path,
    inner_paths: &[String],
    cancel: &AtomicBool,
    on_tick: &mut dyn FnMut(u64),
) -> Result<ArchiveOutcome, String> {
    if inner_paths.is_empty() {
        return Ok(ArchiveOutcome::Completed);
    }
    for rel in inner_paths {
        if !is_safe_archive_rel_path(rel) {
            return Err(format!("不正な書庫内パスです: {rel}"));
        }
    }

    let abs_archive = abs_path(archive_path);
    if let Some(exe_7z) = find_7z_exe() {
        for rel in inner_paths {
            reject_7z_wildcards(rel)?;
        }
        let os_items: Vec<String> = inner_paths.iter().map(|r| to_os_arg(r)).collect();
        let mut cmd = Command::new(exe_7z);
        cmd.args(["d", "-y", NON_INTERACTIVE_7Z_PASS_ARG]);
        push_7z_archive_item_args(&mut cmd, &abs_archive, os_items.iter().map(String::as_str));
        return run_command_with_cancel(&mut cmd, cancel, on_tick, None, "書庫内項目の削除失敗");
    }

    let stage = TempDirGuard::new("p2f_tar_del_stage")?;
    if extract_archive(&abs_archive, stage.path(), cancel, on_tick)? == ArchiveOutcome::Cancelled {
        return Ok(ArchiveOutcome::Cancelled);
    }
    for rel in inner_paths {
        let target = stage.path().join(to_os_arg(rel));
        crate::fs::remove_dir_all_safely(&target)
            .map_err(|e| format!("書庫内項目の削除失敗: {e}"))?;
    }
    repack_with_tar(
        stage.path(),
        &abs_archive,
        cancel,
        on_tick,
        "書庫内項目の削除失敗",
    )
}

pub fn rename_in_archive(
    loc: &ArchiveLocation,
    old_name: &str,
    new_name: &str,
) -> Result<(), String> {
    let cancel = AtomicBool::new(false);
    rename_in_archive_cancellable(loc, old_name, new_name, &cancel, &mut |_| {}).map(|_| ())
}

pub fn rename_in_archive_cancellable(
    loc: &ArchiveLocation,
    old_name: &str,
    new_name: &str,
    cancel: &AtomicBool,
    on_tick: &mut dyn FnMut(u64),
) -> Result<ArchiveOutcome, String> {
    let valid_new = validate_archive_entry_name(new_name)?;
    let existing = match list_archive_directory_cancellable(loc, cancel) {
        Ok(list) => list,
        Err(DirectoryLoadError::Cancelled) => return Ok(ArchiveOutcome::Cancelled),
        Err(e) => return Err(e.into_message()),
    };
    if existing.iter().any(|e| {
        e.name != ".."
            && components_equal_ignore_case(&e.name, valid_new)
            && !components_equal_ignore_case(&e.name, old_name)
    }) {
        return Err("同名のファイルまたはフォルダが書庫内に既に存在します".to_string());
    }

    let old_rel = loc.join_inner(old_name);
    let new_rel = loc.join_inner(valid_new);
    if !is_safe_archive_rel_path(&old_rel) || !is_safe_archive_rel_path(&new_rel) {
        return Err("不正な書庫内パスのため名前変更できません".to_string());
    }
    let abs_archive = abs_path(&loc.archive_path);
    let is_7z_format = abs_archive
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("7z"));

    if let Some(exe_7z) = find_7z_exe() {
        reject_7z_wildcards(&old_rel)?;
        reject_7z_wildcards(&new_rel)?;
        let starts_with_at = old_rel.starts_with('@') || new_rel.starts_with('@');
        // `@` 始まり引数が環境依存でリストファイル誤読されないよう空の一時ディレクトリを CWD に隔離する
        let isolated_cwd = if starts_with_at {
            Some(TempDirGuard::new("p2f_7z_rn_cwd")?)
        } else {
            None
        };
        let mut cmd = Command::new(exe_7z);
        if let Some(ref cwd) = isolated_cwd {
            cmd.current_dir(cwd.path());
        }
        cmd.args(["rn", "-y", NON_INTERACTIVE_7Z_PASS_ARG, "--"])
            .arg(&abs_archive)
            .arg(to_os_arg(&old_rel))
            .arg(to_os_arg(&new_rel));
        match run_command_with_cancel(
            &mut cmd,
            cancel,
            on_tick,
            None,
            "書庫内項目の名前変更に失敗しました",
        ) {
            Ok(outcome) => return Ok(outcome),
            Err(e) if !starts_with_at || is_7z_format => return Err(e),
            Err(_) => {
                // 非 .7z 書庫で `@` 始まり名のリネームが 7-Zip で失敗した場合のみ tar.exe へフォールバック
            }
        }
    }

    let stage = TempDirGuard::new("p2f_tar_rn_stage")?;
    if extract_archive(&abs_archive, stage.path(), cancel, on_tick)? == ArchiveOutcome::Cancelled {
        return Ok(ArchiveOutcome::Cancelled);
    }
    let old_p = stage.path().join(to_os_arg(&old_rel));
    let new_p = stage.path().join(to_os_arg(&new_rel));
    fs::rename(&old_p, &new_p).map_err(|e| format!("名前変更に失敗しました: {e}"))?;
    repack_with_tar(
        stage.path(),
        &abs_archive,
        cancel,
        on_tick,
        "書庫内項目の名前変更に失敗しました",
    )
}

fn ensure_archive_child_absent<'a>(
    loc: &ArchiveLocation,
    name: &'a str,
    cancel: &AtomicBool,
) -> Result<Option<&'a str>, String> {
    let valid = validate_archive_entry_name(name)?;
    let existing = match list_archive_directory_cancellable(loc, cancel) {
        Ok(list) => list,
        Err(DirectoryLoadError::Cancelled) => return Ok(None),
        Err(e) => return Err(e.into_message()),
    };
    if existing
        .iter()
        .any(|e| e.name != ".." && components_equal_ignore_case(&e.name, valid))
    {
        return Err("同名のファイルまたはフォルダが既に存在します".to_string());
    }
    Ok(Some(valid))
}

pub fn create_folder_in_archive(loc: &ArchiveLocation, name: &str) -> Result<PathBuf, String> {
    let cancel = AtomicBool::new(false);
    let valid = validate_archive_entry_name(name)?;
    create_folder_in_archive_cancellable(loc, valid, &cancel, &mut |_| {})?;
    Ok(loc.virtual_child_path(valid))
}

pub fn create_folder_in_archive_cancellable(
    loc: &ArchiveLocation,
    name: &str,
    cancel: &AtomicBool,
    on_tick: &mut dyn FnMut(u64),
) -> Result<ArchiveOutcome, String> {
    let Some(valid_name) = ensure_archive_child_absent(loc, name, cancel)? else {
        return Ok(ArchiveOutcome::Cancelled);
    };
    let stage = TempDirGuard::new("p2f_arc_mkdir")?;
    let folder_path = stage.path().join(valid_name);
    fs::create_dir(&folder_path).map_err(|e| format!("フォルダ作成失敗: {e}"))?;
    add_entries_to_archive(loc, &[folder_path], cancel, on_tick)
}

pub fn create_empty_file_in_archive(loc: &ArchiveLocation, name: &str) -> Result<PathBuf, String> {
    let cancel = AtomicBool::new(false);
    let valid = validate_archive_entry_name(name)?;
    create_empty_file_in_archive_cancellable(loc, valid, &cancel, &mut |_| {})?;
    Ok(loc.virtual_child_path(valid))
}

pub fn create_empty_file_in_archive_cancellable(
    loc: &ArchiveLocation,
    name: &str,
    cancel: &AtomicBool,
    on_tick: &mut dyn FnMut(u64),
) -> Result<ArchiveOutcome, String> {
    let Some(valid_name) = ensure_archive_child_absent(loc, name, cancel)? else {
        return Ok(ArchiveOutcome::Cancelled);
    };
    let stage = TempDirGuard::new("p2f_arc_mkfile")?;
    let file_path = stage.path().join(valid_name);
    let mut f = fs::File::create(&file_path).map_err(|e| format!("ファイル作成失敗: {e}"))?;
    f.flush().map_err(|e| format!("ファイル作成失敗: {e}"))?;
    drop(f);
    add_entries_to_archive(loc, &[file_path], cancel, on_tick)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fs::calculate_archive_selection_stats_cancellable;

    #[test]
    fn test_archive_ops_respect_pre_cancelled_flag() {
        let base = std::env::temp_dir().join(format!("p2f_arc_cancel_test_{}", std::process::id()));
        let _ = crate::fs::remove_dir_all_safely(&base);
        fs::create_dir_all(&base).unwrap();

        let src_file = base.join("sample.txt");
        fs::write(&src_file, b"hello").unwrap();
        let archive_path = base.join("sample.zip");
        let no_cancel = AtomicBool::new(false);
        assert_eq!(
            compress_to_archive(
                &base,
                &["sample.txt".to_string()],
                &archive_path,
                &no_cancel,
                &mut |_| {},
            )
            .unwrap(),
            ArchiveOutcome::Completed
        );

        let cancelled = AtomicBool::new(true);
        let dst_dir = base.join("out");
        assert_eq!(
            extract_archive(&archive_path, &dst_dir, &cancelled, &mut |_| {}).unwrap(),
            ArchiveOutcome::Cancelled
        );
        assert_eq!(
            extract_archive_items_to_temp(
                &archive_path,
                &["sample.txt".to_string()],
                &dst_dir,
                &cancelled,
                &mut |_| {},
            )
            .unwrap(),
            ArchiveOutcome::Cancelled
        );

        let loc = ArchiveLocation {
            archive_path: archive_path.clone(),
            inner_dir: String::new(),
        };
        let extra = base.join("extra.txt");
        fs::write(&extra, b"more").unwrap();
        assert_eq!(
            add_entries_to_archive(&loc, &[extra], &cancelled, &mut |_| {}).unwrap(),
            ArchiveOutcome::Cancelled
        );

        let stats_res = calculate_archive_selection_stats_cancellable(
            &loc,
            &[("sample.txt".to_string(), false, 5)],
            100,
            &cancelled,
        )
        .unwrap();
        assert!(stats_res.is_none());

        let _ = crate::fs::remove_dir_all_safely(&base);
    }
}
