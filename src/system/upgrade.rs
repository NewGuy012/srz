use crate::system::sha256::sha256_hex;
use crate::ui::Ui;
use anyhow::{Context, Result, bail};
use flate2::read::GzDecoder;
use serde::Serialize;
use std::cmp::Ordering;
use std::env;
use std::io::{Cursor, Read};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::time::Duration;

const DEFAULT_REPO: &str = "NewGuy012/srz";
const MAX_ARCHIVE_BYTES: usize = 50 * 1024 * 1024;
const MAX_BINARY_BYTES: u64 = 100 * 1024 * 1024;
const MAX_TAR_STREAM_BYTES: u64 = MAX_BINARY_BYTES + 20 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ArchiveFormat {
    TarGz,
    Zip,
}

impl ArchiveFormat {
    fn extension(self) -> &'static str {
        match self {
            Self::TarGz => "tar.gz",
            Self::Zip => "zip",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct TargetInfo {
    target: &'static str,
    format: ArchiveFormat,
    binary_name: &'static str,
}

fn detect_target_from(os: &str, arch: &str) -> Result<TargetInfo, String> {
    match (os, arch) {
        ("macos", "aarch64") => Ok(TargetInfo {
            target: "aarch64-apple-darwin",
            format: ArchiveFormat::TarGz,
            binary_name: "srz",
        }),
        ("macos", "x86_64") => Err(
            "Intel Macs (x86_64) are not supported with prebuilt binaries. Please install from source using 'cargo install srz'.".to_string(),
        ),
        ("linux", "x86_64") => Ok(TargetInfo {
            target: "x86_64-unknown-linux-gnu",
            format: ArchiveFormat::TarGz,
            binary_name: "srz",
        }),
        ("linux", "aarch64") => Ok(TargetInfo {
            target: "aarch64-unknown-linux-gnu",
            format: ArchiveFormat::TarGz,
            binary_name: "srz",
        }),
        ("windows", "x86_64") => Ok(TargetInfo {
            target: "x86_64-pc-windows-msvc",
            format: ArchiveFormat::Zip,
            binary_name: "srz.exe",
        }),
        (unsupported_os, unsupported_arch) => Err(format!(
            "Unsupported platform: {}-{}. Please build from source using 'cargo install srz'.",
            unsupported_os, unsupported_arch
        )),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum InstallOrigin {
    Homebrew,
    Cargo,
    Direct,
}

fn detect_install_origin(exe_path: &Path) -> InstallOrigin {
    let lower = exe_path.to_string_lossy().to_ascii_lowercase();
    if lower.contains("/opt/homebrew/")
        || lower.contains("/usr/local/cellar/")
        || lower.contains("/cellar/srz/")
        || lower.contains("/.linuxbrew/")
    {
        InstallOrigin::Homebrew
    } else if lower.contains("/.cargo/bin/") || lower.contains("\\.cargo\\bin\\") {
        InstallOrigin::Cargo
    } else {
        InstallOrigin::Direct
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Version {
    major: u64,
    minor: u64,
    patch: u64,
    pre: Option<String>,
}

fn is_semver_ident(s: &str) -> bool {
    !s.is_empty()
        && s.bytes()
            .all(|c| c.is_ascii_alphanumeric() || c == b'.' || c == b'-')
}

impl Version {
    fn parse(v: &str) -> Result<Self> {
        let s = v.trim();
        let s = s.strip_prefix(['v', 'V']).unwrap_or(s);
        let version_pre = match s.split_once('+') {
            Some((vp, b)) => {
                if !is_semver_ident(b) {
                    bail!("Invalid build metadata: {}", b);
                }
                vp
            }
            None => s,
        };
        let (core, pre) = match version_pre.split_once('-') {
            Some((c, p)) => {
                if !is_semver_ident(p) {
                    bail!("Invalid prerelease identifier: {}", p);
                }
                (c, Some(p.to_string()))
            }
            None => (version_pre, None),
        };

        let mut parts = core.split('.');
        let (Some(maj), Some(min), Some(pat), None) =
            (parts.next(), parts.next(), parts.next(), parts.next())
        else {
            bail!("Expected major.minor.patch, got: {}", core);
        };
        Ok(Self {
            major: maj.parse().context("Invalid major version")?,
            minor: min.parse().context("Invalid minor version")?,
            patch: pat.parse().context("Invalid patch version")?,
            pre,
        })
    }
}

impl std::fmt::Display for Version {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)?;
        if let Some(ref pre) = self.pre {
            write!(f, "-{}", pre)?;
        }
        Ok(())
    }
}

impl PartialOrd for Version {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Version {
    fn cmp(&self, other: &Self) -> Ordering {
        (self.major, self.minor, self.patch)
            .cmp(&(other.major, other.minor, other.patch))
            .then_with(|| match (&self.pre, &other.pre) {
                (None, None) => Ordering::Equal,
                (Some(_), None) => Ordering::Less,
                (None, Some(_)) => Ordering::Greater,
                (Some(a), Some(b)) => a
                    .split('.')
                    .zip(b.split('.'))
                    .map(|(pa, pb)| match (pa.parse::<u64>(), pb.parse::<u64>()) {
                        (Ok(na), Ok(nb)) => na.cmp(&nb),
                        (Ok(_), Err(_)) => Ordering::Less,
                        (Err(_), Ok(_)) => Ordering::Greater,
                        (Err(_), Err(_)) => pa.cmp(pb),
                    })
                    .find(|&ord| ord != Ordering::Equal)
                    .unwrap_or_else(|| a.split('.').count().cmp(&b.split('.').count())),
            })
    }
}

fn is_sha256_hex(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit())
}

fn parse_sha256_checksum<'a>(content: &'a str, expected_asset: &str) -> Option<&'a str> {
    let lines: Vec<&str> = content
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .collect();
    for &line in &lines {
        let mut parts = line.split_whitespace();
        let hex = parts.next().filter(|h| is_sha256_hex(h))?;
        match (parts.next(), parts.next()) {
            (Some(file_col), None) => {
                let clean = file_col
                    .trim_start_matches('*')
                    .rsplit(['/', '\\'])
                    .next()
                    .unwrap_or("");
                if clean == expected_asset {
                    return Some(hex);
                }
            }
            (None, None) if lines.len() == 1 => return Some(hex),
            _ => return None,
        }
    }
    None
}

fn verify_tar_header_checksum(header: &[u8; 512]) -> bool {
    let cksum_str = std::str::from_utf8(&header[148..156])
        .unwrap_or("")
        .trim_matches(['\0', ' ']);
    let Ok(expected) = u32::from_str_radix(cksum_str, 8) else {
        return false;
    };
    let unsigned: u32 = header
        .iter()
        .enumerate()
        .map(|(i, &b)| {
            if (148..156).contains(&i) {
                32
            } else {
                b as u32
            }
        })
        .sum();
    let signed: i32 = header
        .iter()
        .enumerate()
        .map(|(i, &b)| {
            if (148..156).contains(&i) {
                32
            } else {
                (b as i8) as i32
            }
        })
        .sum();
    unsigned == expected || signed == expected as i32
}

fn extract_binary_from_tar_gz(bytes: &[u8], binary_name: &str) -> Result<Vec<u8>> {
    extract_binary_from_tar_gz_limited(bytes, binary_name, MAX_TAR_STREAM_BYTES)
}

fn tar_str(slice: &[u8]) -> &str {
    let end = slice.iter().position(|&b| b == 0).unwrap_or(slice.len());
    std::str::from_utf8(&slice[..end]).unwrap_or("")
}

fn extract_binary_from_tar_gz_limited(
    bytes: &[u8],
    binary_name: &str,
    max_stream_bytes: u64,
) -> Result<Vec<u8>> {
    let mut gz = GzDecoder::new(Cursor::new(bytes)).take(max_stream_bytes.saturating_add(1));
    let mut header = [0u8; 512];

    loop {
        match gz.read_exact(&mut header) {
            Ok(()) => {}
            Err(_) if gz.limit() == 0 => bail!("Decompressed tar archive exceeds security limit"),
            Err(err) if err.kind() == std::io::ErrorKind::UnexpectedEof => break,
            Err(err) => return Err(err).context("Failed to read tar header from release archive"),
        }

        if header.iter().all(|&b| b == 0) {
            break;
        }
        if !verify_tar_header_checksum(&header) {
            bail!("Corrupt tar archive: invalid USTAR header checksum");
        }

        let name = tar_str(&header[0..100]);
        let prefix = if header[257..262] == *b"ustar" {
            tar_str(&header[345..500])
        } else {
            ""
        };
        let full_name = if prefix.is_empty() {
            name.to_string()
        } else {
            format!("{}/{}", prefix, name)
        };
        let norm_name = full_name.strip_prefix("./").unwrap_or(&full_name);

        let size_str = std::str::from_utf8(&header[124..136])
            .unwrap_or("")
            .trim_matches(['\0', ' ']);
        let size = if size_str.is_empty() {
            0
        } else {
            u64::from_str_radix(size_str, 8)
                .context("Corrupt tar archive: invalid octal entry size")?
        };

        let is_regular_file = matches!(header[156], 0 | b'0' | b'7');
        if is_regular_file && norm_name == binary_name {
            if size == 0 {
                bail!(
                    "Corrupt tar archive: release binary '{}' is empty",
                    binary_name
                );
            }
            if size > MAX_BINARY_BYTES || size > max_stream_bytes {
                bail!("Decompressed binary exceeds security limit");
            }
            let initial_cap = (size as usize).min(64 * 1024);
            let mut binary_buf = Vec::with_capacity(initial_cap);
            let bytes_read = gz
                .by_ref()
                .take(size)
                .read_to_end(&mut binary_buf)
                .context("Failed to read binary data from tar")?;
            if gz.limit() == 0 && (bytes_read as u64) < size {
                bail!("Decompressed tar archive exceeds security limit");
            }
            if bytes_read as u64 != size {
                bail!("Corrupt tar archive: unexpected EOF while reading binary payload");
            }
            return Ok(binary_buf);
        }

        let rem = size % 512;
        let pad = if rem == 0 { 0 } else { 512 - rem };
        let padded_size = size
            .checked_add(pad)
            .context("Corrupt tar archive: entry size overflow")?;
        if padded_size > gz.limit() {
            bail!("Decompressed tar archive exceeds security limit");
        }
        if padded_size > 0 {
            let mut discard = gz.by_ref().take(padded_size);
            let skipped = std::io::copy(&mut discard, &mut std::io::sink())
                .context("Failed to skip entry in tar archive")?;
            if gz.limit() == 0 {
                bail!("Decompressed tar archive exceeds security limit");
            }
            if skipped != padded_size {
                bail!("Corrupt tar archive: unexpected EOF while skipping tar entry");
            }
        }
    }

    bail!("Binary '{}' not found in release archive", binary_name)
}

fn extract_binary_from_zip(bytes: &[u8], binary_name: &str) -> Result<Vec<u8>> {
    let reader = crate::system::zip::ZipReader::new(bytes).context("Failed to read zip archive")?;
    for entry in reader.entries() {
        let norm = entry.name.strip_prefix("./").unwrap_or(entry.name);
        if entry.is_regular_file && norm == binary_name {
            let data = reader.decompress_entry(entry, MAX_BINARY_BYTES as usize)?;
            if data.is_empty() {
                bail!(
                    "Corrupt zip archive: release binary '{}' is empty",
                    binary_name
                );
            }
            return Ok(data);
        }
    }
    bail!("Binary '{}' not found in release zip archive", binary_name)
}

#[derive(Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
enum UpgradeStatus {
    AlreadyUpToDate,
    UpdateAvailable,
    Upgraded,
    HomebrewManaged,
    CargoManaged,
}

#[derive(Debug, Serialize)]
struct UpgradeResult {
    current_version: String,
    target_version: String,
    target_platform: String,
    status: UpgradeStatus,
    message: String,
}

impl UpgradeResult {
    fn emit(
        status: UpgradeStatus,
        target_version: impl Into<String>,
        target_platform: &str,
        message: impl Into<String>,
        json: bool,
    ) -> Result<()> {
        let message = message.into();
        if json {
            let res = Self {
                current_version: env!("CARGO_PKG_VERSION").to_string(),
                target_version: target_version.into(),
                target_platform: target_platform.to_string(),
                status,
                message,
            };
            println!("{}", serde_json::to_string_pretty(&res)?);
            return Ok(());
        }
        match status {
            UpgradeStatus::Upgraded | UpgradeStatus::AlreadyUpToDate => Ui::success(&message),
            UpgradeStatus::UpdateAvailable | UpgradeStatus::HomebrewManaged => Ui::info(&message),
            UpgradeStatus::CargoManaged => Ui::warn(&message),
        }
        Ok(())
    }
}

fn is_allowed_upgrade_host(host: &str) -> bool {
    matches!(
        host.trim_end_matches('.').to_ascii_lowercase().as_str(),
        "github.com"
            | "api.github.com"
            | "objects.githubusercontent.com"
            | "release-assets.githubusercontent.com"
    )
}

/// Validates that an upgrade redirect target remains HTTPS on an exact GitHub release host.
fn validate_upgrade_redirect_url(url: &reqwest::Url) -> Result<()> {
    if url.scheme() != "https" {
        bail!("Refusing non-HTTPS upgrade redirect: {}", url.scheme());
    }
    crate::scraper::validate_parsed_public_http_url(url)?;
    let host = url
        .host_str()
        .context("Upgrade redirect URL missing host")?;
    if !is_allowed_upgrade_host(host) {
        bail!("Refusing upgrade redirect to untrusted host '{}'", host);
    }
    Ok(())
}

fn build_upgrade_client(
    user_agent: &str,
    redirect: reqwest::redirect::Policy,
) -> std::result::Result<reqwest::Client, reqwest::Error> {
    reqwest::Client::builder()
        .https_only(true)
        .user_agent(user_agent)
        .dns_resolver(Arc::new(crate::scraper::PublicDnsResolver))
        .redirect(redirect)
        .connect_timeout(Duration::from_secs(5))
        .read_timeout(Duration::from_secs(30))
        .timeout(Duration::from_secs(300))
        .build()
}

async fn resolve_latest_version(client: &reqwest::Client, repo: &str) -> Result<String> {
    let latest_url = format!("https://github.com/{}/releases/latest", repo);
    if let Ok(resp) = client
        .head(&latest_url)
        .timeout(Duration::from_secs(15))
        .send()
        .await
        && (resp.status().is_success() || resp.status() == reqwest::StatusCode::METHOD_NOT_ALLOWED)
        && resp
            .url()
            .host_str()
            .is_some_and(|h| h.eq_ignore_ascii_case("github.com"))
        && let Some(pos) = resp.url().path().rfind("/releases/tag/")
    {
        let clean_tag = resp.url().path()[pos + "/releases/tag/".len()..].trim_matches('/');
        if let Ok(ver) = Version::parse(clean_tag) {
            return Ok(format!("v{}", ver));
        }
    }

    let api_url = format!("https://api.github.com/repos/{}/releases/latest", repo);
    let resp = client
        .get(&api_url)
        .timeout(Duration::from_secs(15))
        .header(reqwest::header::ACCEPT, "application/vnd.github.v3+json")
        .send()
        .await
        .context("Failed to query GitHub releases API")?
        .error_for_status()
        .context("GitHub API error")?;

    let bytes = crate::scraper::read_response_bytes_limited(resp, 1024 * 1024)
        .await
        .context("Failed to read GitHub release response")?;
    let release_json: serde_json::Value =
        serde_json::from_slice(&bytes).context("Failed to parse GitHub release JSON")?;
    let tag = release_json["tag_name"]
        .as_str()
        .ok_or_else(|| anyhow::anyhow!("Missing 'tag_name' in GitHub release response"))?;
    let ver = Version::parse(tag).context("Failed to parse GitHub release tag_name as semver")?;
    Ok(format!("v{}", ver))
}

async fn download_and_verify_archive(
    client: &reqwest::Client,
    repo: &str,
    tag: &str,
    versioned_name: &str,
    latest_alias: &str,
) -> Result<Vec<u8>> {
    let base_dl = format!("https://github.com/{}/releases/download/{}", repo, tag);
    let v_url = format!("{}/{}", base_dl, versioned_name);
    let alias_url = format!("{}/{}", base_dl, latest_alias);

    let first_resp = client
        .get(&v_url)
        .send()
        .await
        .context("Failed to initiate archive download")?;
    let (asset_name, archive_url, archive_res) =
        if first_resp.status() == reqwest::StatusCode::NOT_FOUND {
            let alias_resp = client
                .get(&alias_url)
                .send()
                .await
                .context("Failed to initiate fallback archive download")?;
            (latest_alias, alias_url, alias_resp)
        } else {
            (versioned_name, v_url, first_resp)
        };

    if !archive_res.status().is_success() {
        bail!(
            "Failed to download release archive (HTTP status: {})",
            archive_res.status()
        );
    }

    let archive_bytes = Ui::with_spinner(
        "Downloading release archive...",
        "Downloaded release archive.",
        crate::scraper::read_response_bytes_limited(archive_res, MAX_ARCHIVE_BYTES),
    )
    .await?;

    let sha_url = format!("{}.sha256", archive_url);
    let sha_pb = Ui::spinner("Verifying SHA256 checksum...");
    let sha_resp = match client.get(&sha_url).send().await {
        Ok(r) if r.status().is_success() => r,
        Ok(r) => {
            sha_pb.finish_and_clear();
            bail!(
                "Failed to retrieve SHA256 checksum file from {} (HTTP status: {})",
                sha_url,
                r.status()
            );
        }
        Err(err) => {
            sha_pb.finish_and_clear();
            return Err(err).with_context(|| {
                format!("Failed to retrieve SHA256 checksum file from {}", sha_url)
            });
        }
    };

    let sha_text = match crate::scraper::read_response_text_limited(sha_resp, 64 * 1024).await {
        Ok(t) => t,
        Err(err) => {
            sha_pb.finish_and_clear();
            return Err(err).context("Failed to read SHA256 checksum file");
        }
    };
    let Some(expected_hash) = parse_sha256_checksum(&sha_text, asset_name) else {
        sha_pb.finish_and_clear();
        bail!(
            "SHA256 checksum file from {} was empty or malformed. Aborting upgrade.",
            sha_url
        );
    };

    let computed_hash = sha256_hex(&archive_bytes);
    if !expected_hash.eq_ignore_ascii_case(&computed_hash) {
        sha_pb.finish_and_clear();
        bail!(
            "SHA256 checksum verification failed!\nExpected: {}\nComputed: {}",
            expected_hash,
            computed_hash
        );
    }
    Ui::finish_spinner(
        &sha_pb,
        &format!("Checksum verified ({:.8}...).", computed_hash),
    );
    Ok(archive_bytes)
}

fn replace_binary(new_binary: &Path, target_exe: &Path) -> std::io::Result<()> {
    crate::system::fs_util::reject_symlink(target_exe, "replace binary at symlink")?;
    if std::fs::rename(new_binary, target_exe).is_ok() {
        return Ok(());
    }

    let parent = target_exe.parent().unwrap_or_else(|| Path::new("."));
    let backup_path = crate::system::fs_util::create_temp_file_path(parent, ".srz-old", ".tmp");
    std::fs::rename(target_exe, &backup_path)?;
    if let Err(err) = std::fs::rename(new_binary, target_exe) {
        let _ = std::fs::rename(&backup_path, target_exe);
        return Err(err);
    }
    let _ = std::fs::remove_file(&backup_path);
    Ok(())
}

pub(crate) async fn run_upgrade(
    check: bool,
    force: bool,
    custom_version: Option<&str>,
    json: bool,
) -> Result<()> {
    let current_version_str = env!("CARGO_PKG_VERSION");
    let current_version =
        Version::parse(current_version_str).context("Failed to parse current CARGO_PKG_VERSION")?;
    let current_exe =
        env::current_exe().context("Failed to determine path to current executable")?;
    let canonical_exe = std::fs::canonicalize(&current_exe).unwrap_or_else(|_| current_exe.clone());
    let origin = detect_install_origin(&canonical_exe);

    if origin == InstallOrigin::Homebrew {
        return UpgradeResult::emit(
            UpgradeStatus::HomebrewManaged,
            current_version_str,
            env::consts::OS,
            "srz was installed via Homebrew. Please run `brew upgrade srz` instead.",
            json,
        );
    }

    let target_info = detect_target_from(env::consts::OS, env::consts::ARCH)
        .map_err(|err| anyhow::anyhow!("{}", err))?;
    let user_agent = format!("srz/{}", current_version_str);
    let redirect_policy = reqwest::redirect::Policy::custom(|attempt| {
        if attempt.previous().len() >= 10 {
            return attempt.error("Too many redirects during upgrade");
        }
        if let Err(err) = validate_upgrade_redirect_url(attempt.url()) {
            return attempt.error(err.to_string());
        }
        attempt.follow()
    });
    let client = build_upgrade_client(&user_agent, redirect_policy)
        .context("Failed to build HTTP client")?;

    let spinner = Ui::spinner("Checking for updates...");
    let raw_target = match custom_version {
        Some(v) => v.to_string(),
        None => match resolve_latest_version(&client, DEFAULT_REPO).await {
            Ok(tag) => tag,
            Err(err) => {
                spinner.finish_and_clear();
                return Err(err).context(
                    "Failed to resolve latest version tag from GitHub. Ensure you have internet connectivity.",
                );
            }
        },
    };
    spinner.finish_and_clear();

    let target_version = Version::parse(&raw_target).with_context(|| {
        format!(
            "Failed to parse release tag '{}' as a semver version",
            raw_target
        )
    })?;
    let target_tag = format!("v{}", target_version);
    let is_newer = target_version > current_version;

    if check {
        let (status, msg) = if is_newer {
            (
                UpgradeStatus::UpdateAvailable,
                format!(
                    "A newer version of srz is available: v{} (current: v{}). Run `srz upgrade` to install.",
                    target_version, current_version
                ),
            )
        } else if target_version == current_version {
            (
                UpgradeStatus::AlreadyUpToDate,
                format!("srz is already up to date (v{}).", current_version),
            )
        } else {
            (
                UpgradeStatus::AlreadyUpToDate,
                format!(
                    "srz is running a newer build (v{}) than the requested release (v{}).",
                    current_version, target_version
                ),
            )
        };
        return UpgradeResult::emit(
            status,
            target_version.to_string(),
            target_info.target,
            msg,
            json,
        );
    }

    if !is_newer && !force && custom_version.is_none() {
        return UpgradeResult::emit(
            UpgradeStatus::AlreadyUpToDate,
            target_version.to_string(),
            target_info.target,
            format!("srz is already up to date (v{}).", current_version),
            json,
        );
    }

    if origin == InstallOrigin::Cargo && !force {
        return UpgradeResult::emit(
            UpgradeStatus::CargoManaged,
            target_version.to_string(),
            target_info.target,
            "srz was installed via Cargo (~/.cargo/bin). You can update with `cargo install srz`, or use `srz upgrade --force` to overwrite directly.",
            json,
        );
    }

    crate::system::fs_util::reject_symlink(&current_exe, "replace binary at symlink")?;
    let temp_dir = current_exe
        .parent()
        .map(PathBuf::from)
        .unwrap_or_else(env::temp_dir);
    let probe =
        crate::system::fs_util::write_staged_temp_file(&temp_dir, ".srz-perm", ".tmp", b"", 0o600)
            .with_context(|| {
                format!(
                    "Install directory {:?} is not writable; re-run with appropriate permissions",
                    temp_dir
                )
            })?;
    let _ = std::fs::remove_file(&probe);

    let ext = target_info.format.extension();
    let versioned_name = format!("srz-{}-{}.{}", target_tag, target_info.target, ext);
    let latest_alias = format!("srz-{}.{}", target_info.target, ext);

    let archive_bytes = download_and_verify_archive(
        &client,
        DEFAULT_REPO,
        &target_tag,
        &versioned_name,
        &latest_alias,
    )
    .await?;

    let extract_pb = Ui::spinner("Extracting new binary...");
    let binary_bytes = match target_info.format {
        ArchiveFormat::TarGz => extract_binary_from_tar_gz(&archive_bytes, target_info.binary_name),
        ArchiveFormat::Zip => extract_binary_from_zip(&archive_bytes, target_info.binary_name),
    };
    drop(archive_bytes);
    let binary_bytes = match binary_bytes {
        Ok(b) => {
            Ui::finish_spinner(&extract_pb, "Extracted new executable.");
            b
        }
        Err(err) => {
            extract_pb.finish_and_clear();
            return Err(err);
        }
    };

    if let Ok(entries) = std::fs::read_dir(&temp_dir) {
        for entry in entries.flatten() {
            if let Some(name) = entry.file_name().to_str()
                && name.starts_with(".srz-old-")
                && name.ends_with(".tmp")
            {
                let _ = std::fs::remove_file(entry.path());
            }
        }
    }

    let temp_path = crate::system::fs_util::write_staged_temp_file(
        &temp_dir,
        ".srz-upgrade",
        &format!("-{}", target_info.binary_name),
        &binary_bytes,
        0o755,
    )
    .with_context(|| format!("Failed to stage temporary binary in {:?}", temp_dir))?;
    drop(binary_bytes);

    let ver_res: Result<String> = (|| {
        let out = Command::new(&temp_path)
            .arg("--version")
            .output()
            .context("Failed to execute staged binary for verification")?;
        anyhow::ensure!(
            out.status.success(),
            "Staged binary failed verification (`--version` exited with {})",
            out.status
        );
        let v_str = String::from_utf8_lossy(&out.stdout).trim().to_string();
        let parsed = v_str
            .split_whitespace()
            .last()
            .and_then(|tok| Version::parse(tok).ok());
        anyhow::ensure!(
            parsed.as_ref() == Some(&target_version),
            "Staged binary version mismatch (expected {}, got '{}')",
            target_tag,
            v_str
        );
        Ok(v_str)
    })();
    let verified_version = match ver_res {
        Ok(v) => v,
        Err(err) => {
            let _ = std::fs::remove_file(&temp_path);
            return Err(err);
        }
    };

    let swap_pb = Ui::spinner(format!("Installing to {}...", current_exe.display()));
    if let Err(err) = replace_binary(&temp_path, &current_exe) {
        let _ = std::fs::remove_file(&temp_path);
        swap_pb.finish_and_clear();
        bail!("Failed to replace binary at {:?}: {}", current_exe, err);
    }
    Ui::finish_spinner(&swap_pb, "Binary replaced successfully.");

    UpgradeResult::emit(
        UpgradeStatus::Upgraded,
        target_version.to_string(),
        target_info.target,
        format!("Successfully upgraded srz to {}!", verified_version),
        json,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn test_validate_upgrade_redirect_url() {
        for ok in [
            "https://github.com/NewGuy012/srz/releases/download/v1.0.0/srz.tar.gz",
            "https://api.github.com/repos/NewGuy012/srz/releases/latest",
            "https://objects.githubusercontent.com/release/srz.tar.gz",
            "https://release-assets.githubusercontent.com/release/srz.tar.gz",
        ] {
            let parsed = reqwest::Url::parse(ok).unwrap();
            assert!(validate_upgrade_redirect_url(&parsed).is_ok(), "{ok}");
        }
        for bad in [
            "http://github.com/NewGuy012/srz/releases/download/v1.0.0/srz.tar.gz",
            "https://raw.githubusercontent.com/NewGuy012/srz/master/srz.tar.gz",
            "https://gist.github.com/evil/srz.tar.gz",
            "https://evil.example.com/srz.tar.gz",
            "https://127.0.0.1/srz.tar.gz",
            "https://169.254.169.254/latest/meta-data",
        ] {
            let parsed = reqwest::Url::parse(bad).unwrap();
            assert!(validate_upgrade_redirect_url(&parsed).is_err(), "{bad}");
        }
    }

    fn build_ustar_header(name: &str, typeflag: u8, size_octal: &str) -> [u8; 512] {
        let mut header = [0u8; 512];
        let name_bytes = name.as_bytes();
        header[..name_bytes.len()].copy_from_slice(name_bytes);
        header[100..108].copy_from_slice(b"0000755\0");
        let size_bytes = size_octal.as_bytes();
        header[124..124 + size_bytes.len()].copy_from_slice(size_bytes);
        header[156] = typeflag;
        header[257..263].copy_from_slice(b"ustar\0");
        header[148..156].copy_from_slice(b"        ");
        let cksum: u32 = header.iter().map(|&b| b as u32).sum();
        header[148..156].copy_from_slice(format!("{:06o}\0 ", cksum).as_bytes());
        header
    }

    fn gzip_tar_entries(entries: &[([u8; 512], &[u8])], trailing_zeros: usize) -> Vec<u8> {
        let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        for (header, body) in entries {
            gz.write_all(header).unwrap();
            gz.write_all(body).unwrap();
            let pad = (512 - (body.len() % 512)) % 512;
            if pad > 0 {
                gz.write_all(&vec![0u8; pad]).unwrap();
            }
        }
        if trailing_zeros > 0 {
            gz.write_all(&vec![0u8; trailing_zeros]).unwrap();
        }
        gz.finish().unwrap()
    }

    #[test]
    fn test_target_origin_version_and_checksum() {
        assert_eq!(
            detect_target_from("windows", "x86_64").unwrap().binary_name,
            "srz.exe"
        );
        assert!(detect_target_from("macos", "x86_64").is_err());
        assert_eq!(
            detect_install_origin(Path::new("/opt/homebrew/Cellar/srz/0.1.0/bin/srz")),
            InstallOrigin::Homebrew
        );
        assert_eq!(
            detect_install_origin(Path::new("C:\\Users\\User\\.CARGO\\BIN\\srz.exe")),
            InstallOrigin::Cargo
        );
        assert_eq!(
            detect_install_origin(Path::new("/Users/alice/homebrew/srz")),
            InstallOrigin::Direct
        );

        let hash = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";
        let other = "0000000000000000000000000000000000000000000000000000000000000000";
        assert_eq!(
            parse_sha256_checksum(&format!("{hash}  srz.tar.gz\n"), "srz.tar.gz"),
            Some(hash)
        );
        assert_eq!(
            parse_sha256_checksum(
                &format!("{other}  other.tar.gz\n{hash}  srz.tar.gz\n"),
                "srz.tar.gz"
            ),
            Some(hash)
        );
        assert_eq!(parse_sha256_checksum(hash, "srz.tar.gz"), Some(hash));
        assert_eq!(
            parse_sha256_checksum(&format!("{hash}  srz.tar.gz  extra\n"), "srz.tar.gz"),
            None
        );
        assert_eq!(
            parse_sha256_checksum(&format!("{hash}  other.tar.gz\n"), "srz.tar.gz"),
            None
        );
        assert_eq!(
            parse_sha256_checksum("   \n<html>bad</html>", "srz.tar.gz"),
            None
        );

        assert!(
            Version::parse("v1.0.0-alpha.2").unwrap() < Version::parse("v1.0.0-alpha.10").unwrap()
        );
        assert!(Version::parse("1.0.0-rc.1").unwrap() < Version::parse("1.0.0").unwrap());
        for invalid in ["invalid", "../../../evil", "v0.7.1/payload", "; rm -rf /"] {
            assert!(Version::parse(invalid).is_err(), "{invalid}");
        }
    }

    #[test]
    fn test_extract_binary_from_tar_gz_and_zip() {
        let symlink_hdr = build_ustar_header("srz", b'2', "00000000000 ");
        let nested_hdr = build_ustar_header("completions/srz", b'0', &format!("{:011o} ", 4));
        let dir_hdr = build_ustar_header("srz", b'5', "00000000000 ");
        let payload = b"real-srz-binary";
        let reg_hdr = build_ustar_header("./srz", b'0', &format!("{:011o} ", payload.len()));
        let mixed_tar = gzip_tar_entries(
            &[
                (symlink_hdr, b""),
                (nested_hdr, b"fake"),
                (dir_hdr, b""),
                (reg_hdr, payload),
            ],
            1024,
        );
        assert_eq!(
            extract_binary_from_tar_gz(&mixed_tar, "srz").unwrap(),
            payload
        );

        let filler_hdr = build_ustar_header("filler.bin", b'0', &format!("{:011o} ", 20_000));
        let bomb_tar = gzip_tar_entries(&[(filler_hdr, &vec![0u8; 20_000])], 1024);
        assert!(extract_binary_from_tar_gz_limited(&bomb_tar, "srz", 8 * 1024).is_err());

        let bad_cksum_hdr = [b'x'; 512];
        let bad_cksum_tar = gzip_tar_entries(&[(bad_cksum_hdr, b"")], 512);
        assert!(extract_binary_from_tar_gz(&bad_cksum_tar, "srz").is_err());

        let zip_bytes = crate::system::zip::create_test_zip(&[("srz.exe", b"MZ-mock")]);
        assert_eq!(
            extract_binary_from_zip(&zip_bytes, "srz.exe").unwrap(),
            b"MZ-mock"
        );
        let nested_zip = crate::system::zip::create_test_zip(&[("sub/srz.exe", b"fake")]);
        assert!(extract_binary_from_zip(&nested_zip, "srz.exe").is_err());
        let empty_zip = crate::system::zip::create_test_zip(&[("srz.exe", b"")]);
        assert!(extract_binary_from_zip(&empty_zip, "srz.exe").is_err());
    }
}
