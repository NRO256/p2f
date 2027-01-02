use super::super::super::format_size;
use super::super::archive_rel_is_same_or_descendant;
use super::RawArchiveEntry;

pub const MAX_ARCHIVE_EXTRACT_ENTRIES: usize = 100_000;
pub const MAX_ARCHIVE_EXTRACT_TOTAL_BYTES: u64 = 8 * 1024 * 1024 * 1024;

pub fn validate_archive_extract_limits(entries: &[RawArchiveEntry]) -> Result<(), String> {
    validate_archive_extract_limits_with(
        entries,
        MAX_ARCHIVE_EXTRACT_ENTRIES,
        MAX_ARCHIVE_EXTRACT_TOTAL_BYTES,
    )
}

pub(crate) fn validate_archive_extract_limits_with(
    entries: &[RawArchiveEntry],
    max_entries: usize,
    max_total_bytes: u64,
) -> Result<(), String> {
    if entries.len() > max_entries {
        return Err(format!(
            "書庫内の項目数が上限（{max_entries} 件）を超えているため安全のため展開を中止しました"
        ));
    }
    let mut total_bytes = 0u64;
    for entry in entries {
        if !entry.is_dir {
            total_bytes = total_bytes.checked_add(entry.size).ok_or_else(|| {
                "書庫の展開後合計サイズが上限を超えているため安全のため展開を中止しました"
                    .to_string()
            })?;
            if total_bytes > max_total_bytes {
                return Err(format!(
                    "書庫の展開後合計サイズが上限（{}）を超えているため安全のため展開を中止しました",
                    format_size(max_total_bytes)
                ));
            }
        }
    }
    Ok(())
}

pub(in crate::fs::archive) fn validate_archive_selected_extract_limits(
    entries: &[RawArchiveEntry],
    inner_paths: &[String],
) -> Result<(), String> {
    if entries.len() > MAX_ARCHIVE_EXTRACT_ENTRIES {
        return Err(format!(
            "書庫内の項目数が上限（{MAX_ARCHIVE_EXTRACT_ENTRIES} 件）を超えているため安全のため展開を中止しました"
        ));
    }
    let mut selected_bytes = 0u64;
    for entry in entries {
        if entry.is_dir {
            continue;
        }
        let matched = inner_paths
            .iter()
            .any(|sel| archive_rel_is_same_or_descendant(sel, &entry.path));
        if matched {
            selected_bytes = selected_bytes.checked_add(entry.size).ok_or_else(|| {
                "書庫の展開後合計サイズが上限を超えているため安全のため展開を中止しました"
                    .to_string()
            })?;
            if selected_bytes > MAX_ARCHIVE_EXTRACT_TOTAL_BYTES {
                return Err(format!(
                    "書庫の展開後合計サイズが上限（{}）を超えているため安全のため展開を中止しました",
                    format_size(MAX_ARCHIVE_EXTRACT_TOTAL_BYTES)
                ));
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_archive_extract_limits_zip_bomb() {
        let big = vec![RawArchiveEntry {
            path: "bomb.bin".to_string(),
            is_dir: false,
            size: 1000,
            modified_str: String::new(),
            modified_ms: 0,
            is_hidden: false,
            attr_str: String::new(),
        }];
        assert!(validate_archive_extract_limits_with(&big, 10, 999).is_err());
        assert!(validate_archive_extract_limits_with(&big, 10, 1000).is_ok());
        assert!(validate_archive_extract_limits_with(&big, 0, 10_000).is_err());
    }
}
