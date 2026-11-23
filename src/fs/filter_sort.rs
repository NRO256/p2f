use super::entry::{FileEntry, SortKey};
use super::with_wide_z;

#[link(name = "shlwapi")]
unsafe extern "system" {
    fn StrCmpLogicalW(psz1: *const u16, psz2: *const u16) -> i32;
}

pub fn natural_cmp(s1: &str, s2: &str) -> std::cmp::Ordering {
    with_wide_z(s1, |p1| {
        with_wide_z(s2, |p2| {
            let res = unsafe { StrCmpLogicalW(p1, p2) };
            res.cmp(&0)
        })
    })
}

fn contains_ascii_ignore_case(haystack: &str, needle_lower: &str) -> bool {
    let n = needle_lower.as_bytes();
    if n.is_empty() {
        return true;
    }
    haystack
        .as_bytes()
        .windows(n.len())
        .any(|w| w.eq_ignore_ascii_case(n))
}

fn wildcard_match_slices<T: Copy>(
    text: &[T],
    pattern: &[T],
    star: T,
    qmark: T,
    eq: impl Fn(T, T) -> bool,
) -> bool {
    let mut ti = 0usize;
    let mut pi = 0usize;
    let mut star_pi: Option<usize> = None;
    let mut match_ti = 0usize;

    while ti < text.len() {
        if pi < pattern.len() && (eq(pattern[pi], qmark) || eq(pattern[pi], text[ti])) {
            ti += 1;
            pi += 1;
        } else if pi < pattern.len() && eq(pattern[pi], star) {
            star_pi = Some(pi);
            match_ti = ti;
            pi += 1;
        } else if let Some(sp) = star_pi {
            pi = sp + 1;
            match_ti += 1;
            ti = match_ti;
        } else {
            return false;
        }
    }

    while pi < pattern.len() && eq(pattern[pi], star) {
        pi += 1;
    }
    pi == pattern.len()
}

pub fn wildcard_match_ignore_case(text: &str, pattern: &str) -> bool {
    if text.is_ascii() && pattern.is_ascii() {
        return wildcard_match_slices(text.as_bytes(), pattern.as_bytes(), b'*', b'?', |a, b| {
            a.eq_ignore_ascii_case(&b)
        });
    }
    let text_chars: Vec<char> = text.to_lowercase().chars().collect();
    let pat_chars: Vec<char> = pattern.to_lowercase().chars().collect();
    wildcard_match_slices(&text_chars, &pat_chars, '*', '?', |a, b| a == b)
}

fn entry_matches_token(entry_name: &str, entry_lower: &mut Option<String>, token: &str) -> bool {
    if token.contains(['*', '?']) {
        return wildcard_match_ignore_case(entry_name, token);
    }
    if entry_name.is_ascii() && token.is_ascii() {
        return contains_ascii_ignore_case(entry_name, token);
    }
    let lower = entry_lower.get_or_insert_with(|| entry_name.to_lowercase());
    lower.contains(token)
}

fn entry_matches_query(entry: &FileEntry, query_lower: &str) -> bool {
    if entry.name == ".." {
        return false;
    }
    let mut entry_lower: Option<String> = None;
    query_lower
        .split_whitespace()
        .all(|token| entry_matches_token(&entry.name, &mut entry_lower, token))
}

fn compare_entries(a: &FileEntry, b: &FileEntry, key: SortKey, asc: bool) -> std::cmp::Ordering {
    use std::cmp::Ordering;

    match (a.name == "..", b.name == "..") {
        (true, true) => return Ordering::Equal,
        (true, false) => return Ordering::Less,
        (false, true) => return Ordering::Greater,
        (false, false) => {}
    }

    if a.is_dir != b.is_dir {
        return if a.is_dir {
            Ordering::Less
        } else {
            Ordering::Greater
        };
    }

    let apply_dir = |ord: Ordering| if asc { ord } else { ord.reverse() };

    if a.is_dir {
        return match key {
            SortKey::Modified => apply_dir(a.modified_ms.cmp(&b.modified_ms))
                .then_with(|| natural_cmp(&a.name, &b.name)),
            SortKey::Name => apply_dir(natural_cmp(&a.name, &b.name)),
            SortKey::Size | SortKey::Extension => natural_cmp(&a.name, &b.name),
        };
    }

    match key {
        SortKey::Name => apply_dir(natural_cmp(&a.name, &b.name)),
        SortKey::Size => apply_dir(a.size.cmp(&b.size)).then_with(|| natural_cmp(&a.name, &b.name)),
        SortKey::Modified => {
            apply_dir(a.modified_ms.cmp(&b.modified_ms)).then_with(|| natural_cmp(&a.name, &b.name))
        }
        SortKey::Extension => {
            apply_dir(a.ext_lower.cmp(&b.ext_lower)).then_with(|| natural_cmp(&a.name, &b.name))
        }
    }
}

pub fn sort_entries(entries: &mut [FileEntry], key: SortKey, asc: bool) {
    entries.sort_by(|a, b| compare_entries(a, b, key, asc));
}

pub fn build_visible_entries(
    all_entries: &[FileEntry],
    show_hidden: bool,
    filter_query: Option<&str>,
    sort_key: SortKey,
    sort_asc: bool,
) -> Vec<FileEntry> {
    let trimmed_query = filter_query.map(str::trim).filter(|q| !q.is_empty());
    let query_lower = trimmed_query.map(str::to_lowercase);

    let mut visible: Vec<FileEntry> = all_entries
        .iter()
        .filter(|e| {
            if !show_hidden && e.name != ".." && e.is_hidden {
                return false;
            }
            if let Some(ref ql) = query_lower {
                return entry_matches_query(e, ql);
            }
            true
        })
        .cloned()
        .collect();

    sort_entries(&mut visible, sort_key, sort_asc);
    visible
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn test_contains_ascii_ignore_case() {
        assert!(contains_ascii_ignore_case("Report_010.TXT", "report"));
        assert!(contains_ascii_ignore_case("Report_010.TXT", "txt"));
        assert!(contains_ascii_ignore_case("Report_010.TXT", ""));
        assert!(!contains_ascii_ignore_case("note.md", "txt"));
        assert!(!contains_ascii_ignore_case("ab", "abcd"));
    }

    #[test]
    fn test_wildcard_and_multi_token_and_filter() {
        assert!(wildcard_match_ignore_case("Report_2026.TXT", "*.txt"));
        assert!(wildcard_match_ignore_case("report_01.md", "report_??.md"));
        assert!(!wildcard_match_ignore_case("report_1.md", "report_??.md"));
        assert!(wildcard_match_ignore_case(
            "資料_2026_最終版.pdf",
            "*2026*最終*"
        ));
        assert!(!wildcard_match_ignore_case("資料_2025.pdf", "*2026*"));

        let entries = vec![
            FileEntry::new_parent_dir(PathBuf::from("C:\\")),
            FileEntry {
                name: "report_2026_final.txt".to_string(),
                path: PathBuf::from("C:\\report_2026_final.txt"),
                ..Default::default()
            },
            FileEntry {
                name: "report_2025_draft.txt".to_string(),
                path: PathBuf::from("C:\\report_2025_draft.txt"),
                ..Default::default()
            },
            FileEntry {
                name: "日本語_議事録_2026.md".to_string(),
                path: PathBuf::from("C:\\日本語_議事録_2026.md"),
                ..Default::default()
            },
        ];

        // 複数語 AND 検索
        let res_and =
            build_visible_entries(&entries, true, Some("report 2026"), SortKey::Name, true);
        assert_eq!(res_and.len(), 1);
        assert_eq!(res_and[0].name, "report_2026_final.txt");

        // ワイルドカード + キーワード AND 検索
        let res_wc =
            build_visible_entries(&entries, true, Some("*.md 議事録"), SortKey::Name, true);
        assert_eq!(res_wc.len(), 1);
        assert_eq!(res_wc[0].name, "日本語_議事録_2026.md");
    }
}
