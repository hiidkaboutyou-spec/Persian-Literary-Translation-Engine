//! Publish a complete new artifact without replacing any existing path.
//! Rendering takes place inside the project on the destination filesystem.
use super::error::ApplicationError;
use super::models::{ExportContent, ExportCopyState, ExportRecord};
use sha2::{Digest, Sha256};
use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

static NEXT_STAGE: AtomicU64 = AtomicU64::new(0);

struct Stage(PathBuf);

impl Stage {
    fn create(parent: &Path) -> io::Result<Self> {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let process = std::process::id();
        let mut builder = fs::DirBuilder::new();
        builder.recursive(false);
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        for _ in 0..32 {
            let seq = NEXT_STAGE.fetch_add(1, Ordering::Relaxed);
            let dir = parent.join(format!(".edition-{stamp:x}-{process:x}-{seq:x}"));
            match builder.create(&dir) {
                Ok(()) => return Ok(Self(dir)),
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(error) => return Err(error),
            }
        }
        Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "could not reserve an export stage",
        ))
    }
}

impl Drop for Stage {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

pub(super) fn write_publication_file(
    export_dir: &Path,
    default_name: &'static str,
    render: impl FnOnce(&Path) -> Result<(), ApplicationError>,
) -> Result<(String, ExportContent), ApplicationError> {
    let (stem, ext) = default_name
        .split_once('.')
        .filter(|(stem, ext)| {
            matches!(*ext, "docx" | "epub")
                && !stem.is_empty()
                && stem.bytes().all(|c| c.is_ascii_lowercase() || c == b'-')
        })
        .ok_or_else(|| ApplicationError::Internal("invalid publication filename".into()))?;
    if !fs::symlink_metadata(export_dir)?.file_type().is_dir() {
        return Err(ApplicationError::ExportUnavailable(
            "The project exports folder is not a local directory.".into(),
        ));
    }
    let stage = Stage::create(export_dir)?;
    let candidate = stage.0.join(default_name);
    render(&candidate)?;
    let mut complete = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(&candidate)?;
    let size_bytes = complete.metadata()?.len();
    if size_bytes == 0 {
        return Err(ApplicationError::ExportUnavailable(
            "The rendered publication is empty.".into(),
        ));
    }
    complete.sync_all()?;
    let sha256 = content_digest(&mut complete, size_bytes)?;
    drop(complete);
    let content = ExportContent { size_bytes, sha256 };

    // Link a complete file into the live namespace. Unlike replacing rename,
    // a link has no check-then-truncate window, including for a dangling link.
    let publish = |name| fs::hard_link(&candidate, export_dir.join(name));
    match publish(default_name) {
        Ok(()) => return Ok((default_name.to_owned(), content)),
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
        Err(error) => return Err(error.into()),
    }
    let suffix = stage
        .0
        .file_name()
        .and_then(|part| part.to_str())
        .and_then(|part| part.strip_prefix(".edition-"))
        .ok_or_else(|| ApplicationError::Internal("invalid private export stage".into()))?;
    let name = format!("{stem}-{suffix}.{ext}");
    publish(&name)?;
    Ok((name, content))
}

fn content_digest(file: &mut fs::File, size_bytes: u64) -> io::Result<String> {
    let mut sha = Sha256::new();
    let mut reader = file.take(size_bytes.saturating_add(1));
    let mut total = 0;
    let mut buf = [0; 32 * 1024];
    loop {
        let n = reader.read(&mut buf)?;
        if n == 0 {
            break;
        }
        total += n as u64;
        sha.update(&buf[..n]);
    }
    if total != size_bytes {
        return Err(io::Error::other(
            "publication size changed during inspection",
        ));
    }
    Ok(format!("{:x}", sha.finalize()))
}

fn managed_name(record: &ExportRecord) -> bool {
    let name = record.relative_path.as_str();
    let default = record.default_path.as_deref().unwrap_or(name);
    if !matches!(
        (record.format.as_str(), default),
        ("docx", "manuscript.docx" | "manuscript-with-contents.docx")
            | ("epub", "manuscript.epub" | "manuscript-vazirmatn.epub")
    ) {
        return false;
    }
    if name == default {
        return true;
    }
    let Some((stem, ext)) = default.split_once('.') else {
        return false;
    };
    let Some(suffix) = name
        .strip_prefix(stem)
        .and_then(|n| n.strip_prefix('-'))
        .and_then(|n| n.strip_suffix(ext))
        .and_then(|n| n.strip_suffix('.'))
    else {
        return false;
    };
    let parts: Vec<_> = suffix.split('-').collect();
    parts.len() == 3
        && parts.iter().zip([32, 8, 16]).all(|(p, max)| {
            !p.is_empty()
                && p.len() <= max
                && p.bytes()
                    .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
        })
}

#[cfg(unix)]
fn same_copy(a: &fs::Metadata, b: &fs::Metadata) -> bool {
    use std::os::unix::fs::MetadataExt;
    a.dev() == b.dev() && a.ino() == b.ino()
}

#[cfg(not(unix))]
fn same_copy(a: &fs::Metadata, b: &fs::Metadata) -> bool {
    a.len() == b.len()
        && a.modified().ok() == b.modified().ok()
        && a.created().ok() == b.created().ok()
}

#[cfg(unix)]
fn open_local_copy(dir: &Path, name: &str) -> io::Result<fs::File> {
    use std::ffi::CString;
    use std::os::fd::{AsRawFd, FromRawFd};
    use std::os::unix::fs::OpenOptionsExt;
    let anchor = fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW)
        .open(dir)?;
    let name = CString::new(name).map_err(|_| io::ErrorKind::InvalidInput)?;
    // The fd and nul-terminated relative name live through the call. Open
    // this direct child without following a swapped symlink or blocking on
    // a substituted pipe; metadata on the handle must still be a plain file.
    let fd = unsafe {
        libc::openat(
            anchor.as_raw_fd(),
            name.as_ptr(),
            libc::O_RDONLY | libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_CLOEXEC,
        )
    };
    if fd < 0 {
        return Err(io::Error::last_os_error());
    }
    // A successful openat returns an owned descriptor.
    Ok(unsafe { fs::File::from_raw_fd(fd) })
}

#[cfg(windows)]
fn open_local_copy(dir: &Path, name: &str) -> io::Result<fs::File> {
    use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
    const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
    const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x00200000;
    let dir_metadata = fs::symlink_metadata(dir)?;
    if !dir_metadata.is_dir() || dir_metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
    {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let file = fs::OpenOptions::new()
        .read(true)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(dir.join(name))?;
    if file.metadata()?.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    Ok(file)
}

#[cfg(not(any(unix, windows)))]
fn open_local_copy(_dir: &Path, _name: &str) -> io::Result<fs::File> {
    Err(io::ErrorKind::Unsupported.into())
}

pub(super) fn inspect_copy(dir: &Path, record: &ExportRecord, exact: bool) -> ExportCopyState {
    use ExportCopyState::*;
    if !managed_name(record) {
        return Unavailable;
    }
    match fs::symlink_metadata(dir) {
        Ok(meta) if meta.is_dir() => {}
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Missing,
        _ => return Unavailable,
    }
    let path = dir.join(&record.relative_path);
    let meta = match fs::symlink_metadata(&path) {
        Ok(meta) if meta.is_file() => meta,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Missing,
        _ => return Unavailable,
    };
    let Some(expected) = &record.content else {
        return Unverified;
    };
    if meta.len() != expected.size_bytes {
        return ChangedOutsideProject;
    }
    if !exact {
        return Unverified;
    }
    // Bound a manual integrity check. Project snapshots never open artifacts
    // and a length mismatch can be reported without reading any file bytes.
    const MAX_CHECK_BYTES: u64 = 512 * 1024 * 1024;
    if expected.size_bytes > MAX_CHECK_BYTES
        || !crate::artifact_integrity::is_sha256_hex(&expected.sha256)
    {
        return Unavailable;
    }
    let mut file = match open_local_copy(dir, &record.relative_path) {
        Ok(file) => file,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Missing,
        Err(_) => return Unavailable,
    };
    let start = match file.metadata() {
        Ok(meta) if meta.is_file() => meta,
        _ => return Unavailable,
    };
    if !same_copy(&meta, &start) {
        return Unavailable;
    }
    if start.len() != expected.size_bytes {
        return ChangedOutsideProject;
    }
    let actual = match content_digest(&mut file, expected.size_bytes) {
        Ok(actual) => actual,
        Err(_) => return Unavailable,
    };
    let Ok(end) = file.metadata() else {
        return Unavailable;
    };
    let named = match fs::symlink_metadata(&path) {
        Ok(meta) if meta.is_file() => meta,
        _ => return Unavailable,
    };
    if !same_copy(&end, &named)
        || end.len() != start.len()
        || end.modified().ok() != start.modified().ok()
        || end.len() != named.len()
        || end.modified().ok() != named.modified().ok()
    {
        return Unavailable;
    }
    if actual == expected.sha256 {
        Verified
    } else {
        ChangedOutsideProject
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writer_error_leaves_existing_edition_and_no_visible_partial_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("manuscript.docx");
        fs::write(&path, "original copy").unwrap();
        let result = write_publication_file(dir.path(), "manuscript.docx", |out| {
            fs::write(out, "incomplete package")?;
            Err(ApplicationError::ExportUnavailable(
                "simulated render failure".into(),
            ))
        });
        assert!(result.is_err());
        assert_eq!(fs::read(&path).unwrap(), b"original copy");
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    #[cfg(unix)]
    #[test]
    fn symlink_occupant_is_never_followed_or_replaced() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("manuscript.docx");
        let later = dir.path().join("not-created.docx");
        std::os::unix::fs::symlink(&later, &path).unwrap();
        let (next, _) = write_publication_file(dir.path(), "manuscript.docx", |out| {
            Ok(fs::write(out, "complete candidate")?)
        })
        .unwrap();
        assert_ne!(next, "manuscript.docx");
        assert_eq!(fs::read_link(path).unwrap(), later);
        assert!(!later.exists());
        assert_eq!(
            fs::read(dir.path().join(next)).unwrap(),
            b"complete candidate"
        );
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 2);
    }
}
