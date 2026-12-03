// The directory of the archive (section 6.1): mode 0700, files 0600, no
// symbolic links, one process (the lock), no network filesystem, and the
// write of section 6.6 (a new temporary file, every byte, fsync, rename,
// fsync of the directory). The bytes themselves come from the writer of
// wfss-core, which seals them with K_arch.
//
// Copyright (c) 2026 Marco Morosi
// SPDX-License-Identifier: EUPL-1.2

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

use wfss_core::archive::TMP_PREFIX;

/// Why the archive cannot be used.
#[derive(Debug)]
pub enum StoreError {
    /// Another instance of the application holds the lock.
    Locked,
    /// The directory is on NFS, SMB/CIFS or FUSE.
    Remote,
    /// A symbolic link where the directory or a file should be.
    Link,
    /// Any other error of the system.
    Io(io::Error),
}

impl From<io::Error> for StoreError {
    fn from(e: io::Error) -> Self {
        Self::Io(e)
    }
}

/// The open directory, with its lock held for the life of the process.
pub struct Store {
    dir: PathBuf,
    _lock: File,
}

fn open_options() -> OpenOptions {
    let mut o = OpenOptions::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        o.mode(0o600).custom_flags(crate::sys::O_NOFOLLOW);
    }
    o
}

fn no_link(p: &Path) -> Result<(), StoreError> {
    match fs::symlink_metadata(p) {
        Ok(m) if m.file_type().is_symlink() => Err(StoreError::Link),
        _ => Ok(()),
    }
}

impl Store {
    /// Open (or create) the directory, take the lock, refuse a network
    /// filesystem, remove leftover temporary files.
    pub fn open(dir: &Path) -> Result<Self, StoreError> {
        no_link(dir)?;
        if !dir.exists() {
            let mut b = fs::DirBuilder::new();
            b.recursive(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::DirBuilderExt;
                b.mode(0o700);
            }
            b.create(dir)?;
        }
        no_link(dir)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(dir, fs::Permissions::from_mode(0o700))?;
        }
        if crate::sys::remote_filesystem(dir) {
            return Err(StoreError::Remote);
        }
        let lock_path = dir.join("archive.lock");
        no_link(&lock_path)?;
        let lock = open_options()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(&lock_path)?;
        match lock.try_lock() {
            Ok(()) => {}
            Err(fs::TryLockError::WouldBlock) => return Err(StoreError::Locked),
            Err(fs::TryLockError::Error(e)) => return Err(StoreError::Io(e)),
        }
        let s = Self {
            dir: dir.to_path_buf(),
            _lock: lock,
        };
        s.clean();
        Ok(s)
    }

    fn clean(&self) {
        let Ok(rd) = fs::read_dir(&self.dir) else {
            return;
        };
        let prefix = String::from_utf8_lossy(TMP_PREFIX).into_owned();
        for e in rd.flatten() {
            let name = e.file_name();
            if name.to_string_lossy().starts_with(&prefix) {
                let _ = fs::remove_file(e.path());
            }
        }
    }

    /// The directory.
    #[must_use]
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// The bytes of `archive`, or `None` when there is none (first start).
    pub fn read(&self) -> Result<Option<Vec<u8>>, StoreError> {
        let p = self.dir.join("archive");
        no_link(&p)?;
        let mut f = match open_options().read(true).open(&p) {
            Ok(f) => f,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e.into()),
        };
        let mut v = Vec::new();
        // The largest file: header, the image of 64 pairs, the tag.
        Read::by_ref(&mut f).take(80_000).read_to_end(&mut v)?;
        Ok(Some(v))
    }

    /// The real path of the directory is inside a folder that a known
    /// synchronisation client synchronises (section 38.3).
    #[must_use]
    pub fn in_sync_folder(&self, home: Option<&Path>) -> bool {
        let Some(home) = home else {
            return false;
        };
        let Ok(real) = fs::canonicalize(&self.dir) else {
            return false;
        };
        ["Dropbox", "Nextcloud", "ownCloud", "Sync", "OneDrive"]
            .iter()
            .any(|f| real.starts_with(home.join(f)))
    }
}

/// One write of section 6.6 in `dir`. A failure of any step removes the
/// temporary file and is the failed write; fsync is never called again on
/// it.
pub fn write_in(dir: &Path, tmp: &[u8], file: &[u8]) -> io::Result<()> {
    let name = std::str::from_utf8(tmp).map_err(|_| io::Error::other("tmp name"))?;
    let tmp_path = dir.join(name);
    let r = write_steps(dir, &tmp_path, file);
    if r.is_err() {
        let _ = fs::remove_file(&tmp_path);
    }
    r
}

fn write_steps(dir: &Path, tmp_path: &Path, file: &[u8]) -> io::Result<()> {
    let mut f = open_options().write(true).create_new(true).open(tmp_path)?;
    f.write_all(file)?;
    f.sync_all()?;
    drop(f);
    fs::rename(tmp_path, dir.join("archive"))?;
    #[cfg(unix)]
    {
        File::open(dir)?.sync_all()?;
    }
    Ok(())
}
