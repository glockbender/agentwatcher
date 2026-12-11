use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_DIRECTORY: AtomicU64 = AtomicU64::new(0);

pub struct TestDirectory(PathBuf);

impl TestDirectory {
    pub fn new(label: &str) -> Self {
        loop {
            let number = NEXT_DIRECTORY.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "mothership-{label}-{}-{number}",
                std::process::id()
            ));
            match std::fs::create_dir(&path) {
                Ok(()) => return Self(path),
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(error) => panic!("test directory: {error}"),
            }
        }
    }

    pub fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TestDirectory {
    /// A passed case deletes its folder; a failed one keeps it to be looked at, and so does every
    /// case with `MOTHERSHIP_KEEP_TEST_DIRS=1`. The folders went to the trash before, and on
    /// Windows, which has no `trash`, stayed: thousands of them filled the disk on both systems,
    /// and the owner allowed deleting them outright (2026-12-11).
    fn drop(&mut self) {
        if std::thread::panicking()
            || std::env::var_os("MOTHERSHIP_KEEP_TEST_DIRS").as_deref()
                == Some(std::ffi::OsStr::new("1"))
        {
            return;
        }
        // Only a folder this type made: a direct child of the temporary folder with its prefix.
        let ours = self.0.parent() == Some(std::env::temp_dir().as_path())
            && self
                .0
                .file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.starts_with("mothership-"));
        if !ours {
            return;
        }
        if std::fs::remove_dir_all(&self.0).is_err() {
            // Git writes its objects read-only, and Windows will not delete such a file.
            writable(&self.0);
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
}

/// Clears the read-only mark under `path`, without following links.
fn writable(path: &Path) {
    let Ok(metadata) = std::fs::symlink_metadata(path) else {
        return;
    };
    if metadata.is_dir() {
        for entry in std::fs::read_dir(path).into_iter().flatten().flatten() {
            writable(&entry.path());
        }
    }
    let mut permissions = metadata.permissions();
    if permissions.readonly() && !metadata.file_type().is_symlink() {
        #[expect(
            clippy::permissions_set_readonly_false,
            reason = "the folder is deleted right after, so nobody else can write the file"
        )]
        permissions.set_readonly(false);
        let _ = std::fs::set_permissions(path, permissions);
    }
}
