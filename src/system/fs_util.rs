use std::env;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

fn non_empty_env_path(var: &str) -> Option<PathBuf> {
    env::var(var)
        .ok()
        .map(|v| v.trim().to_string())
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
}

pub(crate) fn home_dir() -> Option<PathBuf> {
    non_empty_env_path("HOME").or_else(|| non_empty_env_path("USERPROFILE"))
}

#[cfg(target_os = "windows")]
pub(crate) fn system_root_bin(rel: &str) -> PathBuf {
    let base = env::var_os("SystemRoot")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
    base.join("System32").join(rel)
}

fn resolve_app_path(
    overrides: &[&str],
    xdg_env: &str,
    xdg_sub: &[&str],
    #[cfg_attr(not(target_os = "windows"), allow(unused_variables))] win: (&str, &[&str]),
    home_sub: &[&str],
    temp_sub: &[&str],
) -> PathBuf {
    let join = |base: PathBuf, segs: &[&str]| segs.iter().fold(base, |p, s| p.join(s));
    if let Some(p) = overrides.iter().find_map(|k| non_empty_env_path(k)) {
        return p;
    }
    if let Some(xdg) = non_empty_env_path(xdg_env) {
        return join(xdg, xdg_sub);
    }
    #[cfg(target_os = "windows")]
    if let Some(w) = non_empty_env_path(win.0) {
        return join(w, win.1);
    }
    home_dir().map_or_else(
        || join(std::env::temp_dir(), temp_sub),
        |h| join(h, home_sub),
    )
}

/// Default persistent data directory.
pub(crate) fn default_data_dir() -> PathBuf {
    resolve_app_path(
        &["SRZ_DATA_DIR"],
        "XDG_DATA_HOME",
        &["srz"],
        ("LOCALAPPDATA", &["srz", "data"]),
        &[".local", "share", "srz"],
        &["srz-data"],
    )
}

/// Default cache directory.
pub(crate) fn default_cache_dir() -> PathBuf {
    resolve_app_path(
        &["SRZ_CACHE_DIR"],
        "XDG_CACHE_HOME",
        &["srz"],
        ("LOCALAPPDATA", &["srz", "cache"]),
        &[".cache", "srz"],
        &["srz-cache"],
    )
}

/// Default config file path.
pub(crate) fn default_config_path() -> PathBuf {
    resolve_app_path(
        &["SRZ_CONFIG", "SRZ_CONFIG_PATH"],
        "XDG_CONFIG_HOME",
        &["srz", "config.toml"],
        ("APPDATA", &["srz", "config.toml"]),
        &[".config", "srz", "config.toml"],
        &["srz", "config.toml"],
    )
}

pub(crate) fn create_temp_file_path(dir: &Path, prefix: &str, suffix: &str) -> PathBuf {
    static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let count = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    dir.join(format!(
        "{}-{}-{:x}-{}{}",
        prefix,
        std::process::id(),
        nonce,
        count,
        suffix
    ))
}

pub(crate) fn set_unix_mode(path: &Path, mode: u32) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(mode))
    }
    #[cfg(not(unix))]
    {
        let _ = (path, mode);
        Ok(())
    }
}

pub(crate) fn reject_symlink(path: &Path, action: &str) -> std::io::Result<()> {
    if fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_symlink()) {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            format!("Refusing to {action}: {}", path.display()),
        ));
    }
    Ok(())
}

/// Creates a directory (and parents) with owner-only `0700` on Unix if missing, rejecting symlinks.
pub(crate) fn create_private_dir_all(path: &Path) -> std::io::Result<()> {
    if path.as_os_str().is_empty() {
        return Ok(());
    }
    reject_symlink(path, "create directory at symlink path")?;
    if fs::symlink_metadata(path).is_ok_and(|m| m.is_dir()) {
        return Ok(());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(path)?;
    }
    #[cfg(not(unix))]
    fs::create_dir_all(path)?;
    reject_symlink(path, "create directory at symlink path")?;
    set_unix_mode(path, 0o700)
}

pub(crate) fn ensure_parent_dir(path: &Path) -> std::io::Result<()> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
        && !parent.exists()
    {
        create_private_dir_all(parent)?;
    }
    Ok(())
}

fn create_new_file(path: &Path, contents: &[u8], unix_mode: u32) -> std::io::Result<()> {
    let mut open_opts = fs::OpenOptions::new();
    open_opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        open_opts.mode(unix_mode);
    }
    #[cfg(not(unix))]
    let _ = unix_mode;

    let mut file = open_opts.open(path)?;
    let write_res = file
        .write_all(contents)
        .and_then(|_| file.flush())
        .and_then(|_| file.sync_all());
    #[cfg(unix)]
    let write_res = write_res.and_then(|_| {
        use std::os::unix::fs::PermissionsExt;
        file.set_permissions(fs::Permissions::from_mode(unix_mode))
    });

    if let Err(err) = write_res {
        drop(file);
        let _ = fs::remove_file(path);
        return Err(err);
    }
    Ok(())
}

pub(crate) fn write_staged_temp_file(
    dir: &Path,
    prefix: &str,
    suffix: &str,
    contents: &[u8],
    unix_mode: u32,
) -> std::io::Result<PathBuf> {
    let mut attempt = 0;
    loop {
        let candidate = create_temp_file_path(dir, prefix, suffix);
        match create_new_file(&candidate, contents, unix_mode) {
            Ok(()) => return Ok(candidate),
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists && attempt < 7 => {
                attempt += 1;
            }
            Err(err) => return Err(err),
        }
    }
}

/// Writes `contents` atomically with `0600` permissions on Unix, rejecting symlinks.
pub(crate) fn write_private_file(path: &Path, contents: impl AsRef<[u8]>) -> std::io::Result<()> {
    reject_symlink(path, "write to symlink")?;
    ensure_parent_dir(path)?;
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let temp_path = write_staged_temp_file(parent, ".srz-tmp", ".tmp", contents.as_ref(), 0o600)?;
    if let Err(err) = fs::rename(&temp_path, path) {
        let _ = fs::remove_file(&temp_path);
        return Err(err);
    }
    Ok(())
}

/// Creates a new file exclusively (`0600` on Unix) without overwriting an existing file or symlink.
pub(crate) fn write_private_file_exclusive(
    path: &Path,
    contents: impl AsRef<[u8]>,
) -> std::io::Result<bool> {
    ensure_parent_dir(path)?;
    match create_new_file(path, contents.as_ref(), 0o600) {
        Ok(()) => Ok(true),
        Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => Ok(false),
        Err(err) => Err(err),
    }
}

/// Reads at most `max_bytes` from a regular file, validating type before open and type/size via the opened handle.
pub(crate) fn read_file_bytes_limited(
    path: &Path,
    max_bytes: u64,
    reject_symlinks: bool,
    label: &str,
) -> std::io::Result<Vec<u8>> {
    use std::io::{Error, ErrorKind, Read};

    let ensure_regular_file = |meta: &fs::Metadata| {
        if !meta.is_file() {
            return Err(Error::new(
                ErrorKind::InvalidInput,
                format!("{label} path is not a regular file: {path:?}"),
            ));
        }
        Ok(())
    };
    let ensure_path_regular_if_present = || -> std::io::Result<()> {
        if let Ok(meta) = fs::metadata(path) {
            ensure_regular_file(&meta)?;
        }
        Ok(())
    };

    if reject_symlinks {
        reject_symlink(path, &format!("read {label} from symlink"))?;
    }
    // Validate via stat before open so directories on Windows (where File::open fails with
    // PermissionDenied) and blocking special files like FIFOs on Unix fail cleanly.
    ensure_path_regular_if_present()?;

    let file = match fs::File::open(path) {
        Ok(file) => file,
        Err(err) => {
            ensure_path_regular_if_present()?;
            return Err(Error::new(
                err.kind(),
                format!("Failed to open {label} file {path:?}: {err}"),
            ));
        }
    };

    let meta = file.metadata()?;
    ensure_regular_file(&meta)?;
    if meta.len() > max_bytes {
        return Err(Error::new(
            ErrorKind::InvalidData,
            format!("{label} file is too large (exceeds {max_bytes} bytes): {path:?}"),
        ));
    }

    let mut bytes = Vec::new();
    file.take(max_bytes.saturating_add(1))
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > max_bytes {
        return Err(Error::new(
            ErrorKind::InvalidData,
            format!("{label} file is too large (exceeds {max_bytes} bytes): {path:?}"),
        ));
    }
    Ok(bytes)
}

#[cfg(test)]
#[derive(Debug)]
pub(crate) struct TempDir {
    path: PathBuf,
}

#[cfg(test)]
impl TempDir {
    pub(crate) fn new() -> std::io::Result<Self> {
        let path = create_temp_file_path(&std::env::temp_dir(), "srz-test", "");
        create_private_dir_all(&path)?;
        Ok(Self { path })
    }

    pub(crate) fn path(&self) -> &Path {
        &self.path
    }
}

#[cfg(test)]
impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

#[cfg(test)]
pub(crate) fn tempdir() -> std::io::Result<TempDir> {
    TempDir::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_create_and_write_private_file() {
        create_private_dir_all(Path::new("")).unwrap();
        let tmp = tempdir().unwrap();
        let dir = tmp.path().join("subdir");
        create_private_dir_all(&dir).unwrap();
        assert!(dir.is_dir());

        let file_path = dir.join("test_write.txt");
        write_private_file(&file_path, b"test private content").unwrap();
        assert_eq!(fs::read(&file_path).unwrap(), b"test private content");

        let excl = dir.join("excl.txt");
        assert!(write_private_file_exclusive(&excl, b"first").unwrap());
        assert!(!write_private_file_exclusive(&excl, b"second").unwrap());
        assert_eq!(fs::read(&excl).unwrap(), b"first");

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                fs::metadata(&file_path).unwrap().permissions().mode() & 0o777,
                0o600
            );
            assert_eq!(
                fs::metadata(&excl).unwrap().permissions().mode() & 0o777,
                0o600
            );
            let existing = tmp.path().join("existing");
            fs::create_dir(&existing).unwrap();
            set_unix_mode(&existing, 0o755).unwrap();
            create_private_dir_all(&existing).unwrap();
            assert_eq!(
                fs::metadata(&existing).unwrap().permissions().mode() & 0o777,
                0o755
            );
        }
    }

    #[cfg(unix)]
    #[test]
    fn test_fs_util_rejects_symlinks() {
        use std::os::unix::fs::symlink;

        let tmp = tempdir().unwrap();
        let dir = tmp.path();

        let target = dir.join("real_target.txt");
        fs::write(&target, b"important data").unwrap();

        let link = dir.join("symlink_file.txt");
        symlink(&target, &link).unwrap();

        let atomic_res = write_private_file(&link, b"hijack attempt");
        assert!(atomic_res.is_err());
        assert_eq!(
            atomic_res.err().unwrap().kind(),
            std::io::ErrorKind::InvalidInput
        );

        let link_dir = dir.join("symlink_dir");
        symlink(&target, &link_dir).unwrap();
        let dir_res = create_private_dir_all(&link_dir);
        assert!(dir_res.is_err());
        assert_eq!(
            dir_res.err().unwrap().kind(),
            std::io::ErrorKind::InvalidInput
        );
    }

    #[test]
    fn test_read_file_bytes_limited_enforces_size_and_type() {
        let tmp = tempdir().unwrap();
        let file = tmp.path().join("sample.bin");
        fs::write(&file, b"0123456789").unwrap();

        assert_eq!(
            read_file_bytes_limited(&file, 10, false, "Test").unwrap(),
            b"0123456789"
        );
        assert!(
            read_file_bytes_limited(&file, 9, false, "Test")
                .unwrap_err()
                .to_string()
                .contains("too large")
        );
        for reject_symlinks in [false, true] {
            let err =
                read_file_bytes_limited(tmp.path(), 1024, reject_symlinks, "Test").unwrap_err();
            assert_eq!(err.kind(), std::io::ErrorKind::InvalidInput);
            assert!(err.to_string().contains("not a regular file"));
        }
        let missing_err =
            read_file_bytes_limited(&tmp.path().join("missing.bin"), 1024, false, "Test")
                .unwrap_err();
        assert_eq!(missing_err.kind(), std::io::ErrorKind::NotFound);
        assert!(missing_err.to_string().contains("Failed to open"));

        #[cfg(unix)]
        {
            let link = tmp.path().join("link.bin");
            std::os::unix::fs::symlink(&file, &link).unwrap();
            assert_eq!(
                read_file_bytes_limited(&link, 10, false, "Test").unwrap(),
                b"0123456789"
            );
            assert!(
                read_file_bytes_limited(&link, 10, true, "Test")
                    .unwrap_err()
                    .to_string()
                    .contains("symlink")
            );
        }
    }
}
