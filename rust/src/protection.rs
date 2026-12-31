// Copyright (c) 2016 Tony Kuzub, contributor and maintainer (i@like.audio). Licensed under the Apache License, Version 2.0 (http://www.apache.org/licenses/LICENSE-2.0). Ward-Beck Systems is a trademark (Ward-Beck.com - Ward-Beck.ca).
//! A finished recording is read-only on the disk (WardBeckSystems/WBSps.ca-Site-building-tools#138).
//!
//! - Only the permission bits of the file change: nobody may write to it. The folder keeps its permissions, so the user
//!   can still rename, move and delete the file. A person who wants to write to it can give the permission back.
//! - A disk without permission bits (an exFAT card, some network drives) refuses the change, or accepts it and does
//!   nothing. So the bits are read back. The caller reports the reason and goes on: a recording is never lost to this.
//! - The superuser can write to a read-only file. The checksum (identity.rs) finds such a change.

use std::fs::{File, Permissions};
use std::path::Path;

/// The first words of the message of a file that is not read-only. Why: the status keeps one such message, the newest.
/// It does not start with "could not": av_record.rs takes that for a recorder that stopped.
pub(super) const NOT_READ_ONLY: &str = "finished but not read-only:";

/// Makes the open file read-only. An error is the reason why it is not.
///
/// Why by the open file and not by its path: a file that was renamed while it was recorded is still the one changed.
pub(super) fn make_read_only(file: &File) -> Result<(), String> {
    make_read_only_with(file, |permissions| file.set_permissions(permissions))
}

/// Does the work of `make_read_only` with `set` to change the permissions. Why: a test gives a disk that ignores them.
fn make_read_only_with(file: &File, set: impl FnOnce(Permissions) -> std::io::Result<()>) -> Result<(), String> {
    let read = || file.metadata().map(|metadata| metadata.permissions()).map_err(|error| error.to_string());
    let mut permissions = read()?;
    permissions.set_readonly(true);
    set(permissions).map_err(|error| format!("the disk refuses the permission ({error})"))?;
    if read()?.readonly() { Ok(()) } else { Err("the disk does not keep file permissions".into()) }
}

/// Tells whether the file at `path` refuses writing by its permissions. None: it cannot be read.
pub(super) fn is_read_only(path: &Path) -> Option<bool> {
    std::fs::metadata(path).ok().map(|metadata| metadata.permissions().readonly())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::record_take;
    use crate::identity::tests::Folder;
    use std::fs::OpenOptions;

    #[test]
    fn a_finished_take_refuses_writing_and_can_be_moved_and_deleted() {
        let folder = Folder::new("read-only");
        let (wave, _, _) = record_take(&folder.0.join("bin"), 480);
        assert_eq!(is_read_only(&wave), Some(true));
        // The superuser writes to anything: then only the permission itself can be tested.
        let superuser = cfg!(unix) && OpenOptions::new().write(true).open(&wave).is_ok();
        if !superuser {
            assert_eq!(OpenOptions::new().append(true).open(&wave).unwrap_err().kind(), std::io::ErrorKind::PermissionDenied);
            assert!(File::create(&wave).is_err(), "it cannot be emptied");
            assert!(std::fs::write(&wave, "other").is_err());
        }
        let before = std::fs::read(&wave).unwrap();
        let moved = folder.0.join("moved.wav");
        std::fs::rename(&wave, &moved).unwrap();
        assert_eq!(std::fs::read(&moved).unwrap(), before);
        std::fs::remove_file(&moved).unwrap();
        assert!(!moved.exists());
    }

    #[test]
    fn a_disk_that_ignores_or_refuses_the_permission_is_told() {
        let folder = Folder::new("no-permissions");
        let path = folder.0.join("take.wav");
        let file = File::create(&path).unwrap();
        assert_eq!(make_read_only_with(&file, |_| Ok(())), Err("the disk does not keep file permissions".into()));
        let refused = make_read_only_with(&file, |_| Err(std::io::ErrorKind::PermissionDenied.into())).unwrap_err();
        assert!(refused.starts_with("the disk refuses the permission"), "{refused}");
        assert_eq!(is_read_only(&path), Some(false));
        assert_eq!(make_read_only(&file), Ok(()));
        assert_eq!(is_read_only(&path), Some(true));
    }

    /// A file of a real file system that has no changeable permissions: the process folder of Linux.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_real_file_system_that_refuses_the_permission_is_told() {
        let file = OpenOptions::new().write(true).open("/proc/self/comm").unwrap();
        assert!(make_read_only(&file).unwrap_err().starts_with("the disk refuses the permission"));
    }
}
