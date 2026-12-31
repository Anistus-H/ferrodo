//! Helpers for the files `fdo` writes besides its database.

use std::path::{Path, PathBuf};

/// Where the chain of symlinks at `file` ends (`file` itself when it isn't a
/// link), even if that file doesn't exist yet. Stops after 40 links, as the
/// kernel does, so a loop can't hang.
pub(crate) fn through_links(file: &Path) -> PathBuf {
    let mut path = file.to_path_buf();
    for _ in 0..40 {
        let Ok(target) = std::fs::read_link(&path) else {
            break;
        };
        path = match path.parent() {
            Some(dir) => dir.join(target),
            None => target,
        };
    }
    path
}
