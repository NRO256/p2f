use std::collections::HashSet;
use std::path::{Component, Path, PathBuf};

pub const NETWORK_ROOT_STR: &str = r"\\";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NetworkPathKind {
    NetworkRoot,
    Server(String),
    SharePath { server: String, share: String },
    Local,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DirectoryLoadError {
    AuthRequired {
        target: String,
        code: u32,
        message: String,
    },
    CredentialConflict {
        target: String,
        message: String,
    },
    Cancelled,
    Other(String),
}

impl DirectoryLoadError {
    pub fn into_message(self) -> String {
        match self {
            DirectoryLoadError::AuthRequired { message, .. }
            | DirectoryLoadError::CredentialConflict { message, .. }
            | DirectoryLoadError::Other(message) => message,
            DirectoryLoadError::Cancelled => "読み込みをキャンセルしました".to_string(),
        }
    }
}

fn to_normalized_unc_tail(raw: &str) -> Option<String> {
    let unified = raw.replace('/', "\\");
    if unified
        .as_bytes()
        .get(..8)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case(br"\\?\UNC\"))
    {
        return Some(unified[8..].to_string());
    }
    if unified.starts_with(r"\\?\") || unified.starts_with(r"\\.\") {
        return None;
    }
    unified.strip_prefix(r"\\").map(str::to_string)
}

pub fn classify_network_path(path: &Path) -> NetworkPathKind {
    let raw = path.to_string_lossy();
    let Some(tail) = to_normalized_unc_tail(&raw) else {
        return NetworkPathKind::Local;
    };

    let mut parts = tail.split('\\').filter(|s| !s.is_empty());
    let Some(server) = parts.next() else {
        return NetworkPathKind::NetworkRoot;
    };
    if !is_safe_share_name(server) {
        return NetworkPathKind::Local;
    }
    let Some(share) = parts.next() else {
        return NetworkPathKind::Server(server.to_string());
    };
    if !is_safe_share_name(share) {
        return NetworkPathKind::Local;
    }
    NetworkPathKind::SharePath {
        server: server.to_string(),
        share: share.to_string(),
    }
}

pub fn is_network_root(path: &Path) -> bool {
    matches!(classify_network_path(path), NetworkPathKind::NetworkRoot)
}

pub fn is_virtual_network_path(path: &Path) -> bool {
    matches!(
        classify_network_path(path),
        NetworkPathKind::NetworkRoot | NetworkPathKind::Server(_)
    )
}

pub fn is_unc_share_path(path: &Path) -> bool {
    matches!(
        classify_network_path(path),
        NetworkPathKind::SharePath { .. }
    )
}

pub fn is_network_path(path: &Path) -> bool {
    !matches!(classify_network_path(path), NetworkPathKind::Local)
}

pub fn network_server_name(path: &Path) -> Option<String> {
    match classify_network_path(path) {
        NetworkPathKind::Server(s) | NetworkPathKind::SharePath { server: s, .. } => Some(s),
        NetworkPathKind::NetworkRoot | NetworkPathKind::Local => None,
    }
}

fn normalize_local_lexical_path(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for comp in path.components() {
        match comp {
            Component::CurDir => {}
            Component::ParentDir => {
                if !matches!(
                    out.components().next_back(),
                    Some(Component::RootDir | Component::Prefix(_)) | None
                ) {
                    out.pop();
                }
            }
            other => out.push(other),
        }
    }
    out
}

pub fn normalize_user_path(input: &str) -> PathBuf {
    let trimmed = input.trim();
    if trimmed.len() == 2 && trimmed.ends_with(':') && trimmed.as_bytes()[0].is_ascii_alphabetic() {
        let drive = (trimmed.as_bytes()[0] as char).to_ascii_uppercase();
        return PathBuf::from(format!("{drive}:\\"));
    }

    if let Some(tail) = to_normalized_unc_tail(trimmed) {
        let mut raw_parts = tail.split('\\').filter(|s| !s.is_empty());
        let Some(server) = raw_parts.next() else {
            return PathBuf::from(NETWORK_ROOT_STR);
        };
        if !is_safe_share_name(server) {
            return PathBuf::new();
        }
        let Some(share) = raw_parts.next() else {
            return PathBuf::from(format!(r"\\{server}"));
        };
        if !is_safe_share_name(share) {
            return PathBuf::new();
        }
        let mut sub_parts: Vec<&str> = Vec::new();
        for seg in raw_parts {
            match seg {
                "." => {}
                ".." => {
                    let _ = sub_parts.pop();
                }
                other => sub_parts.push(other),
            }
        }
        let mut normalized = format!(r"\\{server}\{share}");
        for seg in sub_parts {
            normalized.push('\\');
            normalized.push_str(seg);
        }
        return PathBuf::from(normalized);
    }

    let raw = PathBuf::from(trimmed);
    normalize_local_lexical_path(&raw)
}

pub fn logical_parent_path(path: &Path) -> Option<PathBuf> {
    match classify_network_path(path) {
        NetworkPathKind::NetworkRoot => None,
        NetworkPathKind::Server(_) => Some(PathBuf::from(NETWORK_ROOT_STR)),
        NetworkPathKind::SharePath { server, .. } => {
            let norm = normalize_user_path(&path.to_string_lossy());
            match norm.parent() {
                Some(p) => Some(normalize_user_path(&p.to_string_lossy())),
                None => Some(PathBuf::from(format!(r"\\{server}"))),
            }
        }
        NetworkPathKind::Local => path.parent().map(Path::to_path_buf),
    }
}

pub fn logical_entry_name(path: &Path) -> Option<String> {
    match classify_network_path(path) {
        NetworkPathKind::NetworkRoot => None,
        NetworkPathKind::Server(server) => Some(server),
        NetworkPathKind::SharePath { share, .. } => {
            let norm = normalize_user_path(&path.to_string_lossy());
            if let Some(name) = norm.file_name() {
                let s = name.to_string_lossy().into_owned();
                if !s.is_empty() {
                    return Some(s);
                }
            }
            Some(share)
        }
        NetworkPathKind::Local => path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .filter(|s| !s.is_empty()),
    }
}

pub(crate) fn virtual_network_paths_equal(a: &Path, b: &Path) -> Option<bool> {
    let ka = classify_network_path(a);
    let kb = classify_network_path(b);
    let a_virtual = matches!(
        ka,
        NetworkPathKind::NetworkRoot | NetworkPathKind::Server(_)
    );
    let b_virtual = matches!(
        kb,
        NetworkPathKind::NetworkRoot | NetworkPathKind::Server(_)
    );
    if !a_virtual && !b_virtual {
        return None;
    }
    Some(match (ka, kb) {
        (NetworkPathKind::NetworkRoot, NetworkPathKind::NetworkRoot) => true,
        (NetworkPathKind::Server(sa), NetworkPathKind::Server(sb)) => sa.eq_ignore_ascii_case(&sb),
        _ => false,
    })
}

pub(crate) fn classify_win32_network_error(
    target: &str,
    code: u32,
    fallback_msg: String,
) -> DirectoryLoadError {
    const ERROR_ACCESS_DENIED: u32 = 5;
    const ERROR_INVALID_PASSWORD: u32 = 86;
    const ERROR_EXTENDED_ERROR: u32 = 1208;
    const ERROR_SESSION_CREDENTIAL_CONFLICT: u32 = 1219;
    const ERROR_NO_SUCH_LOGON_SESSION: u32 = 1312;
    const ERROR_LOGON_FAILURE: u32 = 1326;
    const ERROR_BAD_USERNAME: u32 = 2202;

    match code {
        ERROR_SESSION_CREDENTIAL_CONFLICT => DirectoryLoadError::CredentialConflict {
            target: target.to_string(),
            message: format!(
                "{target} には既に別のユーザー名で接続されています（エラーコード: 1219）。\n既存の接続を切断してから再試行してください。"
            ),
        },
        ERROR_ACCESS_DENIED
        | ERROR_INVALID_PASSWORD
        | ERROR_EXTENDED_ERROR
        | ERROR_NO_SUCH_LOGON_SESSION
        | ERROR_LOGON_FAILURE
        | ERROR_BAD_USERNAME => DirectoryLoadError::AuthRequired {
            target: target.to_string(),
            code,
            message: fallback_msg,
        },
        _ => DirectoryLoadError::Other(fallback_msg),
    }
}

pub(crate) fn is_disk_share_type(share_type: u32) -> bool {
    const STYPE_DISKTREE: u32 = 0;
    const STYPE_TYPE_MASK: u32 = 0x0FFF_FFFF;
    (share_type & STYPE_TYPE_MASK) == STYPE_DISKTREE
}

pub(crate) fn is_hidden_share(name: &str, share_type: u32) -> bool {
    const STYPE_SPECIAL: u32 = 0x8000_0000;
    name.ends_with('$') || (share_type & STYPE_SPECIAL) != 0
}

pub(crate) fn is_safe_share_name(name: &str) -> bool {
    if name.is_empty() || name == "." || name == ".." {
        return false;
    }
    if name.contains(['\\', '/', '\0']) || name.chars().any(char::is_control) {
        return false;
    }
    true
}

pub(super) fn merge_unique_server_names(sources: impl IntoIterator<Item = String>) -> Vec<String> {
    let mut seen: HashSet<String> = HashSet::new();
    let mut result: Vec<String> = Vec::new();
    for raw in sources {
        let trimmed = raw.trim().trim_start_matches('\\').trim_end_matches('\\');
        if trimmed.is_empty() || trimmed.contains('\\') || trimmed.contains('/') {
            continue;
        }
        let key = trimmed.to_ascii_lowercase();
        if seen.insert(key) {
            result.push(trimmed.to_string());
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_classify_network_path() {
        assert_eq!(
            classify_network_path(Path::new(r"\\")),
            NetworkPathKind::NetworkRoot
        );
        assert_eq!(
            classify_network_path(Path::new(r"\\\")),
            NetworkPathKind::NetworkRoot
        );
        assert_eq!(
            classify_network_path(Path::new(r"\\NAS01")),
            NetworkPathKind::Server("NAS01".to_string())
        );
        assert_eq!(
            classify_network_path(Path::new(r"\\192.168.1.10\")),
            NetworkPathKind::Server("192.168.1.10".to_string())
        );
        assert_eq!(
            classify_network_path(Path::new(r"\\NAS01\Share")),
            NetworkPathKind::SharePath {
                server: "NAS01".to_string(),
                share: "Share".to_string(),
            }
        );
        assert_eq!(
            classify_network_path(Path::new(r"\\?\UNC\NAS01\Share\Sub")),
            NetworkPathKind::SharePath {
                server: "NAS01".to_string(),
                share: "Share".to_string(),
            }
        );
        assert_eq!(
            classify_network_path(Path::new(r"C:\Windows")),
            NetworkPathKind::Local
        );
        assert_eq!(
            classify_network_path(Path::new(r"\\?\C:\Windows")),
            NetworkPathKind::Local
        );
    }

    #[test]
    fn test_normalize_user_path_unc_and_local() {
        assert_eq!(normalize_user_path("c:"), PathBuf::from(r"C:\"));
        assert_eq!(normalize_user_path(r"\\"), PathBuf::from(r"\\"));
        assert_eq!(normalize_user_path("//"), PathBuf::from(r"\\"));
        assert_eq!(normalize_user_path(r"\\NAS01\"), PathBuf::from(r"\\NAS01"));
        assert_eq!(
            normalize_user_path("//nas.local/"),
            PathBuf::from(r"\\nas.local")
        );
        assert_eq!(
            normalize_user_path(r"\\NAS01\Share\"),
            PathBuf::from(r"\\NAS01\Share")
        );
        assert_eq!(
            normalize_user_path(r"\\NAS01\Share\a\..\b\.\c"),
            PathBuf::from(r"\\NAS01\Share\b\c")
        );
        assert_eq!(
            normalize_user_path(r"\\NAS01\Share\..\..\x"),
            PathBuf::from(r"\\NAS01\Share\x")
        );
    }

    #[test]
    fn test_logical_parent_and_entry_name_chain() {
        let sub = Path::new(r"\\NAS01\Share\Docs");
        let share = logical_parent_path(sub).expect("share parent");
        assert_eq!(share, PathBuf::from(r"\\NAS01\Share"));
        assert_eq!(logical_entry_name(sub).as_deref(), Some("Docs"));

        let server = logical_parent_path(&share).expect("server parent");
        assert_eq!(server, PathBuf::from(r"\\NAS01"));
        assert_eq!(logical_entry_name(&share).as_deref(), Some("Share"));

        let root = logical_parent_path(&server).expect("network root");
        assert_eq!(root, PathBuf::from(r"\\"));
        assert_eq!(logical_entry_name(&server).as_deref(), Some("NAS01"));

        assert_eq!(logical_parent_path(&root), None);
        assert_eq!(logical_entry_name(&root), None);
    }

    #[test]
    fn test_virtual_network_paths_equal() {
        assert_eq!(
            virtual_network_paths_equal(Path::new(r"\\"), Path::new(r"\\")),
            Some(true)
        );
        assert_eq!(
            virtual_network_paths_equal(Path::new(r"\\NAS01"), Path::new(r"\\nas01\")),
            Some(true)
        );
        assert_eq!(
            virtual_network_paths_equal(Path::new(r"\\NAS01"), Path::new(r"\NAS01")),
            Some(false)
        );
        assert_eq!(
            virtual_network_paths_equal(Path::new(r"C:\Work"), Path::new(r"c:\work")),
            None
        );
    }

    #[test]
    fn test_share_type_and_hidden_detection() {
        assert!(is_disk_share_type(0));
        assert!(is_disk_share_type(0x8000_0000)); // STYPE_DISKTREE | STYPE_SPECIAL (C$, ADMIN$)
        assert!(!is_disk_share_type(1)); // STYPE_PRINTQ
        assert!(!is_disk_share_type(3)); // STYPE_IPC
        assert!(!is_disk_share_type(0x8000_0003)); // IPC$

        assert!(!is_hidden_share("SharedDocs", 0));
        assert!(is_hidden_share("ADMIN$", 0x8000_0000));
        assert!(is_hidden_share("HiddenShare$", 0));
        assert!(is_hidden_share("Special", 0x8000_0000));

        assert!(is_safe_share_name("SharedDocs"));
        assert!(is_safe_share_name("Share$"));
        assert!(is_safe_share_name("日本語 共有"));
        assert!(!is_safe_share_name(""));
        assert!(!is_safe_share_name("."));
        assert!(!is_safe_share_name(".."));
        assert!(!is_safe_share_name("../x"));
        assert!(!is_safe_share_name(r"a\b"));
        assert!(!is_safe_share_name("bad\x00share"));
        assert!(!is_safe_share_name("bad\nshare"));
    }

    #[test]
    fn test_merge_unique_server_names_dedup_ignore_case() {
        let merged = merge_unique_server_names(vec![
            r"\\NAS01".to_string(),
            "nas01".to_string(),
            "192.168.1.20".to_string(),
            r"NAS02\".to_string(),
            "".to_string(),
            r"invalid\path".to_string(),
        ]);
        assert_eq!(merged, vec!["NAS01", "192.168.1.20", "NAS02"]);
    }

    #[test]
    fn test_classify_win32_network_error() {
        assert!(matches!(
            classify_win32_network_error(r"\\NAS", 5, "denied".to_string()),
            DirectoryLoadError::AuthRequired { code: 5, .. }
        ));
        assert!(matches!(
            classify_win32_network_error(r"\\NAS", 1326, "logon".to_string()),
            DirectoryLoadError::AuthRequired { code: 1326, .. }
        ));
        assert!(matches!(
            classify_win32_network_error(r"\\NAS", 1219, "conflict".to_string()),
            DirectoryLoadError::CredentialConflict { .. }
        ));
        assert!(matches!(
            classify_win32_network_error(r"\\NAS", 53, "not found".to_string()),
            DirectoryLoadError::Other(_)
        ));
    }

    #[test]
    fn test_classify_network_path_handles_multibyte_across_byte_8() {
        // "C:\テスト" は 8 バイト目が 'ス' の途中になるため、文字境界未確認のスライスでパニックする回帰防止
        assert_eq!(
            classify_network_path(Path::new(r"C:\テスト")),
            NetworkPathKind::Local
        );
        assert_eq!(
            classify_network_path(Path::new(r"D:\ソフト\p2f")),
            NetworkPathKind::Local
        );
        assert_eq!(
            classify_network_path(Path::new(r"\\?\Unc\サーバー\共有")),
            NetworkPathKind::SharePath {
                server: "サーバー".to_string(),
                share: "共有".to_string(),
            }
        );
    }

    #[test]
    fn test_invalid_unc_server_and_share_segments_rejected() {
        for bad in [
            r"\\.",
            r"\\..",
            r"\\.\share",
            r"\\..\share",
            r"\\NAS01\.",
            r"\\NAS01\..",
            "\\\\NAS01\\bad\nshare",
            "\\\\bad\tserver\\share",
        ] {
            assert_eq!(
                classify_network_path(Path::new(bad)),
                NetworkPathKind::Local,
                "classify_network_path should treat {bad:?} as Local"
            );
            if !bad.starts_with(r"\\.\") {
                assert_eq!(
                    normalize_user_path(bad),
                    PathBuf::new(),
                    "normalize_user_path should return empty path for {bad:?}"
                );
            }
        }
    }
}
