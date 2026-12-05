//! Publish a complete new artifact without replacing any existing path.
//! Rendering takes place inside the project on the destination filesystem.
use super::error::ApplicationError;
use std::fs;
use std::io;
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
) -> Result<String, ApplicationError> {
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
    let complete = fs::OpenOptions::new().write(true).open(&candidate)?;
    if complete.metadata()?.len() == 0 {
        return Err(ApplicationError::ExportUnavailable(
            "The rendered publication is empty.".into(),
        ));
    }
    complete.sync_all()?;
    drop(complete);

    // Link a complete file into the live namespace. Unlike replacing rename,
    // a link has no check-then-truncate window, including for a dangling link.
    let publish = |name| fs::hard_link(&candidate, export_dir.join(name));
    match publish(default_name) {
        Ok(()) => return Ok(default_name.to_owned()),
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
    Ok(name)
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
        let next = write_publication_file(dir.path(), "manuscript.docx", |out| {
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
