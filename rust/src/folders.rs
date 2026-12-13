// Copyright (c) 2016 Tony Kuzub, contributor and maintainer (i@like.audio). Licensed under the Apache License, Version 2.0 (http://www.apache.org/licenses/LICENSE-2.0). Ward-Beck Systems is a trademark (Ward-Beck.com - Ward-Beck.ca).
//! Where the bin of SPROCKETS goes: the default folder, the recent folders and a folder on each mounted drive.
//!
//! Why a separate file: the folder choices are one job with their own tests. lib.rs (status, POST) and store.rs
//! (RECENT) use it.

use super::Sprockets;
use std::path::PathBuf;

/// Gives the default folder: ~/Recordings/WBS Sprockets.
pub(super) fn default_folder() -> String {
    let home = std::env::var("HOME").or_else(|_| std::env::var("USERPROFILE")).unwrap_or_else(|_| ".".into());
    PathBuf::from(home).join("Recordings").join("WBS Sprockets").to_string_lossy().into_owned()
}

/// The number of recent folders kept.
pub(super) const RECENT: usize = 6;

/// Gives a WBS Sprockets folder on each mounted drive (removable disks, network mounts, the volumes of a Mac).
pub(super) fn drive_folders() -> Vec<String> {
    let user = std::env::var("USER").unwrap_or_default();
    let roots = [format!("/media/{user}"), format!("/run/media/{user}"), "/mnt".into(), "/Volumes".into()];
    let mut out = Vec::new();
    for r in roots {
        let Ok(rd) = std::fs::read_dir(&r) else { continue };
        let mut ds: Vec<PathBuf> = rd.flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect();
        ds.sort();
        out.extend(ds.into_iter().map(|p| p.join("WBS Sprockets").to_string_lossy().into_owned()));
    }
    out
}

/// Gives where the bin can go: the folder now, the default, the recent ones, then the folder of each drive. No folder is given two times.
pub(super) fn folder_choices(now: &str, recent: &[String], drives: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for f in std::iter::once(now.to_string()).chain(std::iter::once(default_folder())).chain(recent.iter().cloned()).chain(drives.iter().cloned()) {
        if !f.is_empty() && !out.contains(&f) {
            out.push(f);
        }
    }
    out
}

/// Sets a new folder for the bin ("": the default). The old folder goes to the top of the recent ones.
pub(super) fn set_folder(g: &mut Sprockets, s: &str) {
    let new = if s.is_empty() { default_folder() } else { s.to_string() };
    if new != g.folder {
        let old = std::mem::replace(&mut g.folder, new.clone());
        g.recent.retain(|f| *f != old && *f != new);
        g.recent.insert(0, old);
        g.recent.truncate(RECENT);
    }
    g.dirty = true;
}
