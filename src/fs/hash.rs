use std::ffi::c_void;
use std::fs::File;
use std::io::Read;
use std::path::Path;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, Ordering};

const HASH_CHUNK_SIZE: usize = 512 * 1024;

type NtStatus = i32;
type BcryptAlgHandle = *mut c_void;
type BcryptHashHandle = *mut c_void;

#[link(name = "bcrypt")]
unsafe extern "system" {
    fn BCryptOpenAlgorithmProvider(
        phAlgorithm: *mut BcryptAlgHandle,
        pszAlgId: *const u16,
        pszImplementation: *const u16,
        dwFlags: u32,
    ) -> NtStatus;
    fn BCryptCloseAlgorithmProvider(hAlgorithm: BcryptAlgHandle, dwFlags: u32) -> NtStatus;
    fn BCryptCreateHash(
        hAlgorithm: BcryptAlgHandle,
        phHash: *mut BcryptHashHandle,
        pbHashObject: *mut u8,
        cbHashObject: u32,
        pbSecret: *mut u8,
        cbSecret: u32,
        dwFlags: u32,
    ) -> NtStatus;
    fn BCryptHashData(
        hHash: BcryptHashHandle,
        pbInput: *const u8,
        cbInput: u32,
        dwFlags: u32,
    ) -> NtStatus;
    fn BCryptFinishHash(
        hHash: BcryptHashHandle,
        pbOutput: *mut u8,
        cbOutput: u32,
        dwFlags: u32,
    ) -> NtStatus;
    fn BCryptDestroyHash(hHash: BcryptHashHandle) -> NtStatus;
}

const ALG_SHA256_W: &[u16] = &[
    b'S' as u16,
    b'H' as u16,
    b'A' as u16,
    b'2' as u16,
    b'5' as u16,
    b'6' as u16,
    0,
];
const ALG_SHA512_W: &[u16] = &[
    b'S' as u16,
    b'H' as u16,
    b'A' as u16,
    b'5' as u16,
    b'1' as u16,
    b'2' as u16,
    0,
];
const ALG_SHA1_W: &[u16] = &[b'S' as u16, b'H' as u16, b'A' as u16, b'1' as u16, 0];
const ALG_MD5_W: &[u16] = &[b'M' as u16, b'D' as u16, b'5' as u16, 0];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HashAlgorithm {
    Sha256,
    Sha512,
    Sha1,
    Md5,
}

impl HashAlgorithm {
    pub fn display_name(self) -> &'static str {
        match self {
            HashAlgorithm::Sha256 => "SHA-256",
            HashAlgorithm::Sha512 => "SHA-512",
            HashAlgorithm::Sha1 => "SHA-1",
            HashAlgorithm::Md5 => "MD5",
        }
    }

    const fn digest_len(self) -> usize {
        match self {
            HashAlgorithm::Sha256 => 32,
            HashAlgorithm::Sha512 => 64,
            HashAlgorithm::Sha1 => 20,
            HashAlgorithm::Md5 => 16,
        }
    }

    const fn bcrypt_alg_id(self) -> &'static [u16] {
        match self {
            HashAlgorithm::Sha256 => ALG_SHA256_W,
            HashAlgorithm::Sha512 => ALG_SHA512_W,
            HashAlgorithm::Sha1 => ALG_SHA1_W,
            HashAlgorithm::Md5 => ALG_MD5_W,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileHashes {
    pub sha256: String,
    pub sha512: String,
    pub sha1: String,
    pub md5: String,
    pub bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HashOutcome {
    Completed(FileHashes),
    Cancelled,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HashVerificationResult {
    Empty,
    Matched {
        algorithm: HashAlgorithm,
        target_name: Option<String>,
    },
    Mismatch {
        invalid_format: bool,
    },
}

struct AlgorithmGuard(BcryptAlgHandle);

impl Drop for AlgorithmGuard {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                BCryptCloseAlgorithmProvider(self.0, 0);
            }
        }
    }
}

struct HashGuard(BcryptHashHandle);

impl Drop for HashGuard {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                BCryptDestroyHash(self.0);
            }
        }
    }
}

struct BcryptHasher {
    // 破棄順序保証: ハッシュオブジェクトを先に破棄してからアルゴリズムプロバイダを閉じる
    hash: HashGuard,
    _alg: AlgorithmGuard,
    digest_len: usize,
    name: &'static str,
}

impl BcryptHasher {
    fn new(alg: HashAlgorithm) -> Result<Self, String> {
        let mut h_alg: BcryptAlgHandle = null_mut();
        let status = unsafe {
            BCryptOpenAlgorithmProvider(&raw mut h_alg, alg.bcrypt_alg_id().as_ptr(), null(), 0)
        };
        if status < 0 || h_alg.is_null() {
            return Err(format!(
                "{} ハッシュプロバイダの初期化に失敗しました (NTSTATUS: 0x{:08X})",
                alg.display_name(),
                status as u32
            ));
        }
        let alg_guard = AlgorithmGuard(h_alg);

        let mut h_hash: BcryptHashHandle = null_mut();
        let status = unsafe {
            BCryptCreateHash(
                alg_guard.0,
                &raw mut h_hash,
                null_mut(),
                0,
                null_mut(),
                0,
                0,
            )
        };
        if status < 0 || h_hash.is_null() {
            return Err(format!(
                "{} ハッシュコンテキストの作成に失敗しました (NTSTATUS: 0x{:08X})",
                alg.display_name(),
                status as u32
            ));
        }
        Ok(Self {
            _alg: alg_guard,
            hash: HashGuard(h_hash),
            digest_len: alg.digest_len(),
            name: alg.display_name(),
        })
    }

    fn update(&mut self, data: &[u8]) -> Result<(), String> {
        if data.is_empty() {
            return Ok(());
        }
        let len = u32::try_from(data.len())
            .map_err(|_| format!("{} ハッシュ入力サイズ超過", self.name))?;
        let status = unsafe { BCryptHashData(self.hash.0, data.as_ptr(), len, 0) };
        if status < 0 {
            return Err(format!(
                "{} ハッシュ更新に失敗しました (NTSTATUS: 0x{:08X})",
                self.name, status as u32
            ));
        }
        Ok(())
    }

    fn finish_hex(self) -> Result<String, String> {
        let mut out = vec![0u8; self.digest_len];
        let status =
            unsafe { BCryptFinishHash(self.hash.0, out.as_mut_ptr(), out.len() as u32, 0) };
        if status < 0 {
            return Err(format!(
                "{} ハッシュ確定に失敗しました (NTSTATUS: 0x{:08X})",
                self.name, status as u32
            ));
        }
        Ok(encode_hex_lower(&out))
    }
}

fn encode_hex_lower(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0F) as usize] as char);
    }
    out
}

pub fn compute_bytes_hashes(data: &[u8]) -> Result<FileHashes, String> {
    let mut sha256 = BcryptHasher::new(HashAlgorithm::Sha256)?;
    let mut sha512 = BcryptHasher::new(HashAlgorithm::Sha512)?;
    let mut sha1 = BcryptHasher::new(HashAlgorithm::Sha1)?;
    let mut md5 = BcryptHasher::new(HashAlgorithm::Md5)?;

    for chunk in data.chunks(HASH_CHUNK_SIZE) {
        sha256.update(chunk)?;
        sha512.update(chunk)?;
        sha1.update(chunk)?;
        md5.update(chunk)?;
    }

    Ok(FileHashes {
        sha256: sha256.finish_hex()?,
        sha512: sha512.finish_hex()?,
        sha1: sha1.finish_hex()?,
        md5: md5.finish_hex()?,
        bytes: data.len() as u64,
    })
}

pub fn compute_file_hashes_with_progress(
    path: &Path,
    cancel: &AtomicBool,
    on_progress: &mut dyn FnMut(u64, u64),
) -> Result<HashOutcome, String> {
    if cancel.load(Ordering::Relaxed) {
        return Ok(HashOutcome::Cancelled);
    }

    let meta = std::fs::metadata(path)
        .map_err(|e| format!("ファイルの参照に失敗しました ({}): {e}", path.display()))?;
    if meta.is_dir() {
        return Err(format!(
            "フォルダのハッシュ値は計算できません: {}",
            path.display()
        ));
    }
    let expected_total = meta.len();

    let mut file = File::open(path)
        .map_err(|e| format!("ファイルを開けませんでした ({}): {e}", path.display()))?;

    let mut sha256 = BcryptHasher::new(HashAlgorithm::Sha256)?;
    let mut sha512 = BcryptHasher::new(HashAlgorithm::Sha512)?;
    let mut sha1 = BcryptHasher::new(HashAlgorithm::Sha1)?;
    let mut md5 = BcryptHasher::new(HashAlgorithm::Md5)?;

    let mut buf = vec![0u8; HASH_CHUNK_SIZE];
    let mut done_bytes = 0u64;
    on_progress(0, expected_total);

    loop {
        if cancel.load(Ordering::Relaxed) {
            return Ok(HashOutcome::Cancelled);
        }
        let read_len = file
            .read(&mut buf)
            .map_err(|e| format!("ファイルの読み込みに失敗しました ({}): {e}", path.display()))?;
        if read_len == 0 {
            break;
        }
        let slice = &buf[..read_len];
        sha256.update(slice)?;
        sha512.update(slice)?;
        sha1.update(slice)?;
        md5.update(slice)?;

        done_bytes = done_bytes.saturating_add(read_len as u64);
        on_progress(done_bytes, expected_total.max(done_bytes));
    }

    if cancel.load(Ordering::Relaxed) {
        return Ok(HashOutcome::Cancelled);
    }

    on_progress(done_bytes, done_bytes);
    Ok(HashOutcome::Completed(FileHashes {
        sha256: sha256.finish_hex()?,
        sha512: sha512.finish_hex()?,
        sha1: sha1.finish_hex()?,
        md5: md5.finish_hex()?,
        bytes: done_bytes,
    }))
}

fn is_valid_hex_digest_len(len: usize) -> bool {
    matches!(len, 32 | 40 | 64 | 128)
}

fn strip_algorithm_prefix(s: &str) -> &str {
    let Some((prefix, rest)) = s.split_once(':') else {
        return s;
    };
    let normalized_prefix: String = prefix
        .chars()
        .filter(|c| !c.is_whitespace() && *c != '-' && *c != '_')
        .map(|c| c.to_ascii_lowercase())
        .collect();
    if matches!(
        normalized_prefix.as_str(),
        "sha256" | "sha512" | "sha1" | "md5"
    ) {
        rest.trim()
    } else {
        s
    }
}

pub fn normalize_expected_hash(input: &str) -> Option<String> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return None;
    }

    let body = strip_algorithm_prefix(trimmed);

    let tokens: Vec<&str> = body.split_whitespace().collect();
    if tokens.len() >= 2
        && is_valid_hex_digest_len(tokens[0].len())
        && tokens[0].bytes().all(|b| b.is_ascii_hexdigit())
    {
        let first = tokens[0];
        let after_first = &body[first.len()..];
        let has_double_space_or_tab =
            after_first.starts_with("  ") || after_first.starts_with('\t');
        let second_starts_with_star = tokens[1].starts_with('*');
        let all_tokens_hex = tokens
            .iter()
            .all(|t| !t.is_empty() && t.bytes().all(|b| b.is_ascii_hexdigit()));
        let uniform_len = tokens.iter().all(|t| t.len() == first.len());
        let total_len: usize = tokens.iter().map(|t| t.len()).sum();

        // 2連続空白・タブ・先頭'*' がなく、全トークンが均等長の16進数で連結長が有効ダイジェスト長
        // （例: 32+32=64 の SHA-256 や 64+64=128 の SHA-512）の場合は分割貼り付けとして連結する
        if !has_double_space_or_tab
            && !second_starts_with_star
            && all_tokens_hex
            && uniform_len
            && is_valid_hex_digest_len(total_len)
        {
            let mut joined = String::with_capacity(total_len);
            for t in &tokens {
                joined.push_str(&t.to_ascii_lowercase());
            }
            return Some(joined);
        }

        // それ以外は SHA256SUMS 形式（"<hex>  filename" / "<hex> *filename" / 16進数ファイル名）
        return Some(first.to_ascii_lowercase());
    }

    // 空白・ハイフン・コロン区切り（例: "AA:BB:..." や 8文字ごとの空白）を除去
    let mut cleaned = String::with_capacity(body.len());
    for ch in body.chars() {
        if ch.is_whitespace() || ch == '-' || ch == ':' {
            continue;
        }
        if !ch.is_ascii_hexdigit() {
            return None;
        }
        cleaned.push(ch.to_ascii_lowercase());
    }

    if is_valid_hex_digest_len(cleaned.len()) {
        Some(cleaned)
    } else {
        None
    }
}

fn ct_eq_bytes(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (&x, &y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

fn match_normalized_against_hashes(hashes: &FileHashes, normalized: &str) -> Option<HashAlgorithm> {
    let (alg, actual) = match normalized.len() {
        64 => (HashAlgorithm::Sha256, hashes.sha256.as_bytes()),
        128 => (HashAlgorithm::Sha512, hashes.sha512.as_bytes()),
        40 => (HashAlgorithm::Sha1, hashes.sha1.as_bytes()),
        32 => (HashAlgorithm::Md5, hashes.md5.as_bytes()),
        _ => return None,
    };
    if ct_eq_bytes(actual, normalized.as_bytes()) {
        Some(alg)
    } else {
        None
    }
}

pub fn verify_single_file_hash(hashes: &FileHashes, expected_raw: &str) -> HashVerificationResult {
    if expected_raw.trim().is_empty() {
        return HashVerificationResult::Empty;
    }
    let Some(normalized) = normalize_expected_hash(expected_raw) else {
        return HashVerificationResult::Mismatch {
            invalid_format: true,
        };
    };
    match match_normalized_against_hashes(hashes, &normalized) {
        Some(algorithm) => HashVerificationResult::Matched {
            algorithm,
            target_name: None,
        },
        None => HashVerificationResult::Mismatch {
            invalid_format: false,
        },
    }
}

pub fn verify_multi_file_hashes(
    items: &[(String, FileHashes)],
    expected_raw: &str,
) -> HashVerificationResult {
    if expected_raw.trim().is_empty() {
        return HashVerificationResult::Empty;
    }
    let Some(normalized) = normalize_expected_hash(expected_raw) else {
        return HashVerificationResult::Mismatch {
            invalid_format: true,
        };
    };
    for (name, hashes) in items {
        if let Some(algorithm) = match_normalized_against_hashes(hashes, &normalized) {
            return HashVerificationResult::Matched {
                algorithm,
                target_name: Some(name.clone()),
            };
        }
    }
    HashVerificationResult::Mismatch {
        invalid_format: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::env::temp_dir;

    #[test]
    fn test_known_hash_vectors_empty_and_abc() {
        // 空データの公式テストベクタ
        let empty = compute_bytes_hashes(b"").expect("empty hashes");
        assert_eq!(
            empty.sha256,
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            empty.sha512,
            "cf83e1357eefb8bdf1542850d66d8007d620e4050b5715dc83f4a921d36ce9ce\
             47d0d13c5d85f2b0ff8318d2877eec2f63b931bd47417a81a538327af927da3e"
        );
        assert_eq!(empty.sha1, "da39a3ee5e6b4b0d3255bfef95601890afd80709");
        assert_eq!(empty.md5, "d41d8cd98f00b204e9800998ecf8427e");
        assert_eq!(empty.bytes, 0);

        // "abc" の公式テストベクタ (FIPS 180-4 / RFC 1321)
        let abc = compute_bytes_hashes(b"abc").expect("abc hashes");
        assert_eq!(
            abc.sha256,
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(
            abc.sha512,
            "ddaf35a193617abacc417349ae20413112e6fa4e89a97ea20a9eeee64b55d39a\
             2192992a274fc1a836ba3c23a3feebbd454d4423643ce80e2a9ac94fa54ca49f"
        );
        assert_eq!(abc.sha1, "a9993e364706816aba3e25717850c26c9cd0d89d");
        assert_eq!(abc.md5, "900150983cd24fb0d6963f7d28e17f72");
        assert_eq!(abc.bytes, 3);
    }

    #[test]
    fn test_compute_file_hashes_multichunk_and_cancellation() {
        let dir = temp_dir().join(format!("p2f_hash_unit_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        // 512 KiB を超える 1.2 MiB データで複数チャンク処理と進捗通知を検証
        let payload = vec![b'A'; 1_250_000];
        let expected = compute_bytes_hashes(&payload).unwrap();
        let file_path = dir.join("chunked.bin");
        std::fs::write(&file_path, &payload).unwrap();

        let cancel = AtomicBool::new(false);
        let mut callbacks = Vec::new();
        let outcome = compute_file_hashes_with_progress(&file_path, &cancel, &mut |done, total| {
            callbacks.push((done, total));
        })
        .expect("file hash");

        assert_eq!(outcome, HashOutcome::Completed(expected));
        assert!(callbacks.len() >= 3);
        assert_eq!(callbacks.first().copied(), Some((0, 1_250_000)));
        assert_eq!(callbacks.last().copied(), Some((1_250_000, 1_250_000)));

        // 途中キャンセル検証
        let cancel_mid = AtomicBool::new(false);
        let cancel_clone = &cancel_mid;
        let outcome_cancelled =
            compute_file_hashes_with_progress(&file_path, &cancel_mid, &mut |done, _| {
                if done > 0 {
                    cancel_clone.store(true, Ordering::Relaxed);
                }
            })
            .expect("cancelled outcome");
        assert_eq!(outcome_cancelled, HashOutcome::Cancelled);

        // ディレクトリ・不在ファイルのエラー検証
        assert!(compute_file_hashes_with_progress(&dir, &cancel, &mut |_, _| {}).is_err());
        assert!(
            compute_file_hashes_with_progress(&dir.join("missing.bin"), &cancel, &mut |_, _| {})
                .is_err()
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_normalize_and_verify_hashes() {
        let abc = compute_bytes_hashes(b"abc").unwrap();

        assert_eq!(
            verify_single_file_hash(&abc, ""),
            HashVerificationResult::Empty
        );
        assert_eq!(
            verify_single_file_hash(&abc, "   \r\n "),
            HashVerificationResult::Empty
        );

        // 大文字・プレフィックス・SHA256SUMS 形式・コロン区切り
        assert_eq!(
            verify_single_file_hash(
                &abc,
                "SHA256: BA7816BF8F01CFEA414140DE5DAE2223B00361A396177A9CB410FF61F20015AD"
            ),
            HashVerificationResult::Matched {
                algorithm: HashAlgorithm::Sha256,
                target_name: None,
            }
        );
        assert_eq!(
            verify_single_file_hash(
                &abc,
                "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad  abc.txt"
            ),
            HashVerificationResult::Matched {
                algorithm: HashAlgorithm::Sha256,
                target_name: None,
            }
        );
        assert_eq!(
            verify_single_file_hash(&abc, "90:01:50:98:3c:d2:4f:b0:d6:96:3f:7d:28:e1:7f:72"),
            HashVerificationResult::Matched {
                algorithm: HashAlgorithm::Md5,
                target_name: None,
            }
        );
        assert_eq!(
            verify_single_file_hash(&abc, "A9993E36 4706816A BA3E2571 7850C26C 9CD0D89D"),
            HashVerificationResult::Matched {
                algorithm: HashAlgorithm::Sha1,
                target_name: None,
            }
        );
        assert_eq!(
            verify_single_file_hash(&abc, &abc.sha512.to_ascii_uppercase()),
            HashVerificationResult::Matched {
                algorithm: HashAlgorithm::Sha512,
                target_name: None,
            }
        );

        // 1文字改ざんは必ず不一致
        let tampered = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ae";
        assert_eq!(
            verify_single_file_hash(&abc, tampered),
            HashVerificationResult::Mismatch {
                invalid_format: false,
            }
        );

        // 不正形式・桁不足
        assert_eq!(
            verify_single_file_hash(&abc, "not-a-hash"),
            HashVerificationResult::Mismatch {
                invalid_format: true,
            }
        );
        assert_eq!(
            verify_single_file_hash(&abc, "ba7816bf"),
            HashVerificationResult::Mismatch {
                invalid_format: true,
            }
        );

        // 複数ファイル照合
        let empty = compute_bytes_hashes(b"").unwrap();
        let items = vec![
            ("empty.txt".to_string(), empty),
            ("abc.txt".to_string(), abc.clone()),
        ];
        assert_eq!(
            verify_multi_file_hashes(&items, &abc.sha256),
            HashVerificationResult::Matched {
                algorithm: HashAlgorithm::Sha256,
                target_name: Some("abc.txt".to_string()),
            }
        );
        assert_eq!(
            verify_multi_file_hashes(&items, tampered),
            HashVerificationResult::Mismatch {
                invalid_format: false,
            }
        );
    }

    #[test]
    fn test_normalize_expected_hash_split_blocks_and_hex_filename_guard() {
        let abc = compute_bytes_hashes(b"abc").unwrap();

        // 32文字 + 単一空白 + 32文字 (SHA-256 分割貼り付け)
        let sha256_split = format!("{} {}", &abc.sha256[..32], &abc.sha256[32..]);
        assert_eq!(
            normalize_expected_hash(&sha256_split),
            Some(abc.sha256.clone())
        );

        // 32文字 + 改行 + 32文字 (SHA-256 折り返し貼り付け)
        let sha256_newline = format!("{}\r\n{}", &abc.sha256[..32], &abc.sha256[32..]);
        assert_eq!(
            normalize_expected_hash(&sha256_newline),
            Some(abc.sha256.clone())
        );

        // 64文字 + 単一空白 + 64文字 (SHA-512 分割貼り付け)
        let sha512_split = format!("{} {}", &abc.sha512[..64], &abc.sha512[64..]);
        assert_eq!(
            normalize_expected_hash(&sha512_split),
            Some(abc.sha512.clone())
        );

        // 2連続空白区切り（SHA256SUMS 形式で16進数のみのファイル名）は誤連結しない
        let md5_double_space = format!("{}  {}", abc.md5, "0123456789abcdef0123456789abcdef");
        assert_eq!(
            normalize_expected_hash(&md5_double_space),
            Some(abc.md5.clone())
        );

        // 先頭 '*' 付きバイナリモードは誤連結しない
        let md5_star = format!("{} *{}", abc.md5, "0123456789abcdef0123456789abcdef");
        assert_eq!(normalize_expected_hash(&md5_star), Some(abc.md5.clone()));

        // トークン長が不均等（32 + 8 = 40 で SHA-1 長に化けるケース）は誤連結しない
        let md5_short_hex_name = format!("{} deadbeef", abc.md5);
        assert_eq!(
            normalize_expected_hash(&md5_short_hex_name),
            Some(abc.md5.clone())
        );
    }
}
