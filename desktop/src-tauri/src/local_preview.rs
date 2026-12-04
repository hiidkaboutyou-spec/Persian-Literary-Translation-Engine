use std::fs::OpenOptions;
use std::io::{self, Write};
use std::path::Path;

/// Write only a new HTML file. Never follow or overwrite an existing destination.
pub(crate) fn write_new(path: &Path, html: &[u8]) -> io::Result<()> {
    if !path
        .extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("html"))
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Choose an .html filename.",
        ));
    }

    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(path)?;
    file.write_all(html)?;
    file.sync_all()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        fs,
        path::PathBuf,
        sync::atomic::{AtomicUsize, Ordering},
        time::SystemTime,
    };

    struct Scratch(PathBuf);

    impl Scratch {
        fn new() -> Self {
            let time = SystemTime::now()
                .duration_since(SystemTime::UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            Self::at(time)
        }

        fn at(time: u128) -> Self {
            static NEXT_SCRATCH: AtomicUsize = AtomicUsize::new(0);
            let root = std::env::temp_dir();
            for _ in 0..32 {
                // A coarse wall clock can return the same timestamp to parallel tests.
                let serial = NEXT_SCRATCH.fetch_add(1, Ordering::Relaxed);
                let path = root.join(format!(
                    "book-preview-save-{}-{time}-{serial}",
                    std::process::id()
                ));
                match fs::create_dir(&path) {
                    Ok(()) => return Self(path),
                    Err(err) if err.kind() == io::ErrorKind::AlreadyExists => continue,
                    Err(err) => panic!("could not create preview test directory: {err}"),
                }
            }
            panic!("could not reserve a unique preview test directory");
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn scratch_directories_are_independent_with_identical_timestamps() {
        let first = Scratch::at(0);
        let second = Scratch::at(0);
        assert_ne!(first.0, second.0);
        drop(first);
        assert!(second.0.is_dir());
    }

    #[test]
    fn exact_preview_bytes_go_into_a_new_local_html_file() {
        let scratch = Scratch::new();
        let path = scratch.0.join("book.html");
        let preview = "<!doctype html><p>می‌رود</p>".as_bytes();
        write_new(&path, preview).unwrap();
        assert_eq!(fs::read(&path).unwrap(), preview);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(fs::metadata(&path).unwrap().permissions().mode() & 0o077, 0);
        }
    }

    #[test]
    fn refuses_existing_files_and_other_extensions() {
        let scratch = Scratch::new();
        let existing = scratch.0.join("book.html");
        fs::write(&existing, b"keep this").unwrap();
        assert_eq!(
            write_new(&existing, b"preview").unwrap_err().kind(),
            io::ErrorKind::AlreadyExists
        );
        assert_eq!(fs::read(&existing).unwrap(), b"keep this");

        let wrong = scratch.0.join("book.json");
        assert_eq!(
            write_new(&wrong, b"preview").unwrap_err().kind(),
            io::ErrorKind::InvalidInput
        );
        assert!(!wrong.exists());
    }
}
