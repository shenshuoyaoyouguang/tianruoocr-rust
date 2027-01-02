//! GitHub Release discovery and verified Windows installer downloads.
//!
//! Installer metadata is authenticated with a detached Ed25519 release-record signature.

use ed25519_dalek::{Signature, Verifier, VerifyingKey};
use sha2::{Digest, Sha256};
use std::{
    env,
    fs::{self, File},
    io::{self, Read},
    path::{Path, PathBuf},
    process::Command,
    time::{Duration, SystemTime},
};

const REPOSITORY: &str = "zhusha483611-glitch/tianruoocr-rust";
const API_URL: &str =
    "https://api.github.com/repos/zhusha483611-glitch/tianruoocr-rust/releases/latest";
const MAX_METADATA_BYTES: u64 = 10 * 1024 * 1024;
const MAX_RECORD_BYTES: u64 = 64 * 1024;
const MAX_SIGNATURE_BYTES: u64 = 128;
const MAX_INSTALLER_BYTES: u64 = 2 * 1024 * 1024 * 1024;
const CACHE_MAX_AGE: Duration = Duration::from_secs(30 * 24 * 60 * 60);
// Release publisher's Ed25519 public key.
const RELEASE_RECORD_PUBLIC_KEY: [u8; 32] = [
    0x67, 0x81, 0x30, 0xaf, 0xac, 0xaf, 0xa9, 0x84, 0x05, 0x4c, 0xbd, 0x23, 0x40, 0x5c, 0xe8, 0x4f,
    0x66, 0xcd, 0x6f, 0x7f, 0x0f, 0x1b, 0x49, 0x41, 0x44, 0xd9, 0xe7, 0x54, 0x92, 0x40, 0x69, 0x71,
];

/// Stable release metadata after validating its signed installer record.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Release {
    /// Semantic version without the leading `v`.
    pub version: String,
    /// Exact HTTPS URL of the expected x64 Windows installer.
    pub asset_url: String,
    /// Lowercase hexadecimal SHA-256 digest.
    pub sha256: String,
    /// Exact installer size in bytes from the signed release record.
    pub size: u64,
}

/// Errors returned by release discovery or installer download.
#[derive(Debug)]
pub enum UpdateError {
    /// The GitHub release response or its asset metadata failed validation.
    InvalidRelease(String),
    /// `curl.exe` could not be started or returned an unsuccessful status.
    Curl(String),
    /// The current user has no usable LocalAppData directory.
    CacheUnavailable,
    /// A filesystem operation failed.
    Io(io::Error),
    /// The downloaded installer did not match the release SHA-256 digest.
    HashMismatch,
}

impl std::fmt::Display for UpdateError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidRelease(message) => write!(f, "invalid GitHub release: {message}"),
            Self::Curl(message) => write!(f, "curl.exe failed: {message}"),
            Self::CacheUnavailable => write!(f, "LocalAppData is unavailable"),
            Self::Io(error) => write!(f, "updater cache error: {error}"),
            Self::HashMismatch => write!(f, "downloaded installer SHA-256 did not match"),
        }
    }
}

impl std::error::Error for UpdateError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(error) => Some(error),
            _ => None,
        }
    }
}

/// Fetches and validates the latest stable release, returning it only if newer than this build.
pub fn check_for_update() -> Result<Option<Release>, UpdateError> {
    let response = fetch_metadata(
        API_URL,
        MAX_METADATA_BYTES,
        &[
            "--header",
            "Accept: application/vnd.github+json",
            "--header",
            "X-GitHub-Api-Version: 2022-11-28",
            "--header",
            "User-Agent: TianruoOCR-Updater",
        ],
    )?;
    let version = parse_latest_release(std::str::from_utf8(&response).map_err(|error| {
        UpdateError::InvalidRelease(format!("metadata was not UTF-8: {error}"))
    })?)?;
    let base_url = format!("https://github.com/{REPOSITORY}/releases/download/v{version}/");
    let record = fetch_metadata(
        &format!("{base_url}release-record.json"),
        MAX_RECORD_BYTES,
        &[],
    )?;
    let signature = fetch_metadata(
        &format!("{base_url}release-record.sig"),
        MAX_SIGNATURE_BYTES,
        &[],
    )?;
    let release = verify_release_record(&record, &signature, &version)?;
    let current = parse_version(env!("CARGO_PKG_VERSION"))
        .expect("Cargo package version must be a semantic vMAJOR.MINOR.PATCH version");
    Ok(
        (parse_version(&release.version).expect("release was validated") > current)
            .then_some(release),
    )
}

fn fetch_metadata(url: &str, max_bytes: u64, headers: &[&str]) -> Result<Vec<u8>, UpdateError> {
    let max_filesize = max_bytes.to_string();
    let mut command = curl_command();
    command.args([
        "--fail",
        "--silent",
        "--show-error",
        "--location",
        "--proto",
        "=https",
        "--connect-timeout",
        "15",
        "--max-time",
        "30",
        "--max-filesize",
        &max_filesize,
    ]);
    command.args(headers).arg(url);
    let response = command
        .output()
        .map_err(|error| UpdateError::Curl(error.to_string()))?;
    if !response.status.success() {
        return Err(UpdateError::Curl(
            String::from_utf8_lossy(&response.stderr).trim().to_owned(),
        ));
    }
    if response.stdout.len() as u64 > max_bytes {
        return Err(UpdateError::InvalidRelease(
            "metadata exceeded the size limit".into(),
        ));
    }
    Ok(response.stdout)
}

/// Parses GitHub's latest-release JSON to select its stable published tag.
fn parse_latest_release(body: &str) -> Result<String, UpdateError> {
    let json: serde_json::Value = serde_json::from_str(body)
        .map_err(|error| UpdateError::InvalidRelease(error.to_string()))?;
    if json.get("draft").and_then(serde_json::Value::as_bool) != Some(false)
        || json.get("prerelease").and_then(serde_json::Value::as_bool) != Some(false)
    {
        return Err(UpdateError::InvalidRelease(
            "release must be stable and published".into(),
        ));
    }
    let tag = json
        .get("tag_name")
        .and_then(serde_json::Value::as_str)
        .ok_or_else(|| UpdateError::InvalidRelease("missing tag_name".into()))?;
    let version = tag
        .strip_prefix('v')
        .ok_or_else(|| UpdateError::InvalidRelease("tag must begin with v".into()))?;
    parse_version(version)
        .ok_or_else(|| UpdateError::InvalidRelease("tag must be vMAJOR.MINOR.PATCH".into()))?;
    Ok(version.to_owned())
}

fn verify_release_record(
    record: &[u8],
    signature: &[u8],
    version: &str,
) -> Result<Release, UpdateError> {
    if record.len() as u64 > MAX_RECORD_BYTES || signature.len() as u64 > MAX_SIGNATURE_BYTES {
        return Err(UpdateError::InvalidRelease(
            "signed metadata exceeded the size limit".into(),
        ));
    }
    let key = VerifyingKey::from_bytes(&RELEASE_RECORD_PUBLIC_KEY).map_err(|error| {
        UpdateError::InvalidRelease(format!("invalid release public key: {error}"))
    })?;
    let signature = Signature::from_slice(signature).map_err(|error| {
        UpdateError::InvalidRelease(format!("invalid release signature: {error}"))
    })?;
    key.verify(record, &signature).map_err(|error| {
        UpdateError::InvalidRelease(format!("release signature verification failed: {error}"))
    })?;
    parse_release_record(record, version)
}

fn parse_release_record(record: &[u8], expected_version: &str) -> Result<Release, UpdateError> {
    let json: serde_json::Value = serde_json::from_slice(record)
        .map_err(|error| UpdateError::InvalidRelease(error.to_string()))?;
    if json.get("schema").and_then(serde_json::Value::as_u64) != Some(1)
        || json.get("target").and_then(serde_json::Value::as_str) != Some("x86_64-pc-windows-msvc")
    {
        return Err(UpdateError::InvalidRelease(
            "signed record schema or target was unsupported".into(),
        ));
    }
    let version = json
        .get("version")
        .and_then(serde_json::Value::as_str)
        .ok_or_else(|| UpdateError::InvalidRelease("missing version".into()))?;
    if version != expected_version {
        return Err(UpdateError::InvalidRelease(
            "signed record version did not match the latest release".into(),
        ));
    }
    let files = json
        .get("files")
        .and_then(serde_json::Value::as_array)
        .filter(|files| files.len() == 1)
        .ok_or_else(|| {
            UpdateError::InvalidRelease(
                "signed record must contain exactly one installer file".into(),
            )
        })?;
    let installer = &files[0];
    let asset_name = format!("TianruoOCR-v{version}-win-x64-setup.exe");
    if installer
        .get("category")
        .and_then(serde_json::Value::as_str)
        != Some("artifact")
        || installer.get("path").and_then(serde_json::Value::as_str) != Some(&asset_name)
    {
        return Err(UpdateError::InvalidRelease(
            "signed installer name or category did not match the expected asset".into(),
        ));
    }
    let asset_url =
        format!("https://github.com/{REPOSITORY}/releases/download/v{version}/{asset_name}");
    let hash = installer
        .get("sha256")
        .and_then(serde_json::Value::as_str)
        .ok_or_else(|| UpdateError::InvalidRelease("missing installer SHA-256".into()))?;
    if hash.len() != 64 || !hash.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err(UpdateError::InvalidRelease(
            "installer SHA-256 must contain 64 hex digits".into(),
        ));
    }
    let size = installer
        .get("size")
        .and_then(serde_json::Value::as_u64)
        .filter(|size| *size > 0 && *size <= MAX_INSTALLER_BYTES)
        .ok_or_else(|| {
            UpdateError::InvalidRelease("installer size is missing or out of range".into())
        })?;
    Ok(Release {
        version: version.to_owned(),
        asset_url: asset_url.to_owned(),
        sha256: hash.to_ascii_lowercase(),
        size,
    })
}

/// Downloads the installer to LocalAppData, resuming an existing partial and verifying all bytes.
pub fn download_release(release: &Release) -> Result<PathBuf, UpdateError> {
    let parsed = parse_version(&release.version)
        .ok_or_else(|| UpdateError::InvalidRelease("version must be vMAJOR.MINOR.PATCH".into()))?;
    let expected_asset = format!("TianruoOCR-v{}-win-x64-setup.exe", parsed.as_string());
    let expected_url = format!(
        "https://github.com/{REPOSITORY}/releases/download/v{}/{expected_asset}",
        parsed.as_string()
    );
    if release.asset_url != expected_url
        || release.size == 0
        || release.size > MAX_INSTALLER_BYTES
        || release.sha256.len() != 64
        || !release.sha256.bytes().all(|byte| byte.is_ascii_hexdigit())
    {
        return Err(UpdateError::InvalidRelease(
            "release URL or digest failed validation".into(),
        ));
    }

    let local_app_data = env::var_os("LOCALAPPDATA").ok_or(UpdateError::CacheUnavailable)?;
    let cache = PathBuf::from(local_app_data)
        .join("TianruoOCR")
        .join("updates");
    fs::create_dir_all(&cache).map_err(UpdateError::Io)?;
    clean_stale_cache(&cache)?;
    let installer = cache.join(expected_asset);
    let partial = installer.with_extension("exe.part");
    if installer.is_file() {
        if fs::metadata(&installer).map_err(UpdateError::Io)?.len() == release.size
            && verify_sha256(&installer, &release.sha256)?
        {
            return Ok(installer);
        }
        fs::remove_file(&installer).map_err(UpdateError::Io)?;
    }

    let response = curl_command()
        .args([
            "--fail",
            "--silent",
            "--show-error",
            "--location",
            "--proto",
            "=https",
            "--connect-timeout",
            "20",
            "--max-time",
            "900",
            "--retry",
            "3",
            "--retry-all-errors",
            "--retry-max-time",
            "900",
            "--max-filesize",
            &MAX_INSTALLER_BYTES.to_string(),
            "--continue-at",
            "-",
            "--output",
        ])
        .arg(&partial)
        .arg(&release.asset_url)
        .output()
        .map_err(|error| UpdateError::Curl(error.to_string()))?;
    if !response.status.success() {
        return Err(UpdateError::Curl(
            String::from_utf8_lossy(&response.stderr).trim().to_owned(),
        ));
    }
    if fs::metadata(&partial).map_err(UpdateError::Io)?.len() != release.size
        || !verify_sha256(&partial, &release.sha256)?
    {
        fs::remove_file(&partial).map_err(UpdateError::Io)?;
        return Err(UpdateError::HashMismatch);
    }
    fs::rename(&partial, &installer).map_err(UpdateError::Io)?;
    Ok(installer)
}

fn curl_command() -> Command {
    #[allow(unused_mut)]
    let mut command = Command::new("curl.exe");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x08000000);
    }
    command
}

fn clean_stale_cache(cache: &Path) -> Result<(), UpdateError> {
    let now = SystemTime::now();
    for entry in fs::read_dir(cache).map_err(UpdateError::Io)? {
        let entry = entry.map_err(UpdateError::Io)?;
        let metadata = entry.metadata().map_err(UpdateError::Io)?;
        if metadata.is_file()
            && entry
                .file_name()
                .to_string_lossy()
                .starts_with("TianruoOCR-v")
            && metadata
                .modified()
                .ok()
                .and_then(|modified| now.duration_since(modified).ok())
                .is_some_and(|age| age > CACHE_MAX_AGE)
        {
            fs::remove_file(entry.path()).map_err(UpdateError::Io)?;
        }
    }
    Ok(())
}

fn verify_sha256(path: &Path, expected: &str) -> Result<bool, UpdateError> {
    let mut file = File::open(path).map_err(UpdateError::Io)?;
    let mut hasher = Sha256::new();
    let mut buffer = [0; 64 * 1024];
    loop {
        let read = file.read(&mut buffer).map_err(UpdateError::Io)?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Ok(format!("{:x}", hasher.finalize()).eq_ignore_ascii_case(expected))
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
struct Version(u64, u64, u64);

impl Version {
    fn as_string(self) -> String {
        format!("{}.{}.{}", self.0, self.1, self.2)
    }
}

fn parse_version(version: &str) -> Option<Version> {
    let mut parts = version.split('.');
    let major = parse_component(parts.next()?)?;
    let minor = parse_component(parts.next()?)?;
    let patch = parse_component(parts.next()?)?;
    if parts.next().is_some() {
        return None;
    }
    Some(Version(major, minor, patch))
}

fn parse_component(component: &str) -> Option<u64> {
    if component.is_empty() || (component.len() > 1 && component.starts_with('0')) {
        return None;
    }
    component.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIGNED_RECORD: &[u8] = br#"{
  "files": [
    {
      "category": "artifact",
      "path": "TianruoOCR-v1.2.3-win-x64-setup.exe",
      "sha256": "abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789",
      "size": 123
    }
  ],
  "schema": 1,
  "target": "x86_64-pc-windows-msvc",
  "version": "1.2.3"
}
"#;
    const SIGNATURE: [u8; 64] = [
        0x05, 0xf2, 0xda, 0x0f, 0xe6, 0x5d, 0x57, 0xc8, 0x34, 0xd8, 0xd5, 0x9d, 0x2e, 0xeb, 0x6a,
        0x04, 0x8a, 0xce, 0xe1, 0x3e, 0x6e, 0x35, 0xc7, 0x97, 0xc2, 0xfe, 0x3d, 0x8b, 0x98, 0xd8,
        0x74, 0x34, 0xd4, 0x79, 0x25, 0x73, 0xda, 0x1b, 0xa2, 0x31, 0x58, 0xc0, 0x0f, 0xd6, 0x6a,
        0x68, 0x21, 0xdf, 0x3b, 0x13, 0x3d, 0x0d, 0xed, 0xf0, 0x7c, 0xae, 0xff, 0x42, 0xf6, 0x41,
        0xa7, 0x3f, 0x3d, 0x08,
    ];

    fn replace_json_value(record: &[u8], pointer: &str, value: serde_json::Value) -> Vec<u8> {
        let mut json: serde_json::Value = serde_json::from_slice(record).unwrap();
        let field = pointer.rsplit('/').next().unwrap();
        json["files"][0][field] = value;
        let mut encoded = serde_json::to_vec_pretty(&json).unwrap();
        encoded.push(b'\n');
        encoded
    }

    #[test]
    fn verifies_signed_release_record_and_rejects_tampering() {
        let release = verify_release_record(SIGNED_RECORD, &SIGNATURE, "1.2.3").unwrap();
        assert_eq!(release.version, "1.2.3");
        assert_eq!(
            release.asset_url,
            "https://github.com/zhusha483611-glitch/tianruoocr-rust/releases/download/v1.2.3/TianruoOCR-v1.2.3-win-x64-setup.exe"
        );
        assert_eq!(release.size, 123);
        assert_eq!(
            release.sha256,
            "abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789"
        );
        let mut tampered = SIGNED_RECORD.to_vec();
        tampered[20] ^= 1;
        assert!(verify_release_record(&tampered, &SIGNATURE, "1.2.3").is_err());
    }

    #[test]
    fn rejects_release_record_version_name_and_hash_failures() {
        assert!(parse_release_record(SIGNED_RECORD, "1.2.4").is_err());
        let changed_name = replace_json_value(
            SIGNED_RECORD,
            "/files/0/path",
            serde_json::json!("other.exe"),
        );
        assert!(parse_release_record(&changed_name, "1.2.3").is_err());
        let bad_hash =
            replace_json_value(SIGNED_RECORD, "/files/0/sha256", serde_json::json!("xyz"));
        assert!(parse_release_record(&bad_hash, "1.2.3").is_err());
    }

    #[test]
    fn parses_and_orders_strict_semantic_versions() {
        assert!(parse_version("1.10.0") > parse_version("1.9.9"));
        assert_eq!(parse_version("1.2.3"), Some(Version(1, 2, 3)));
        assert!(parse_version("v1.2.3").is_none());
        assert!(parse_version("1.2.3-rc1").is_none());
        assert!(parse_version("01.2.3").is_none());
    }

    #[test]
    fn verifies_sha256_from_the_file_start() {
        let path = env::temp_dir().join(format!("tianruo-update-hash-{}.tmp", std::process::id()));
        fs::write(&path, b"abc").unwrap();
        assert!(
            verify_sha256(
                &path,
                "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
            )
            .unwrap()
        );
        assert!(!verify_sha256(&path, &"0".repeat(64)).unwrap());
        fs::remove_file(path).unwrap();
    }
}
