//! Cover images on disk, so that each is downloaded only once.

use std::{
    fs,
    path::{Path, PathBuf},
    time::Duration,
};

use anyhow::Result;

use crate::{
    files::{self, Digest},
    net,
};

/// Long enough to be useful, short enough that games once browsed do not pile up.
const KEEP: Duration = Duration::from_hours(30 * 24);

fn directory(data: &Path) -> PathBuf {
    data.join("cache").join("covers")
}

/// Where the image at `url` is kept. Steam changes the address whenever it changes the image.
pub fn file(data: &Path, url: &str) -> PathBuf {
    directory(data).join(format!("{}.jpg", Digest::of(url.as_bytes()).short()))
}

pub fn download(url: &str, file: &Path) -> Result<()> {
    files::write(file, &net::bytes(net::get(url))?)
}

/// Deletes covers downloaded more than [`KEEP`] ago.
pub fn prune(data: &Path) -> Result<()> {
    let directory = directory(data);
    if !directory.is_dir() {
        return Ok(());
    }
    for cover in fs::read_dir(directory)? {
        let cover = cover?;
        if cover.metadata()?.modified()?.elapsed().is_ok_and(|age| age > KEEP) {
            fs::remove_file(cover.path())?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::{fs::File, time::SystemTime};

    use super::*;

    #[test]
    fn a_changed_address_is_a_different_cover() {
        let data = Path::new("data");
        let [old, new] = ["https://x/header.jpg?t=1", "https://x/header.jpg?t=2"].map(|url| file(data, url));
        assert_ne!(old, new);
        assert_eq!(old, file(data, "https://x/header.jpg?t=1"));
    }

    #[test]
    fn only_old_covers_are_pruned() {
        let data = tempfile::tempdir().unwrap();
        prune(data.path()).unwrap();
        let [old, recent] = ["old", "recent"].map(|url| file(data.path(), url));
        for cover in [&old, &recent] {
            files::write(cover, b"image").unwrap();
        }
        let long_ago = SystemTime::now() - KEEP - Duration::from_mins(1);
        File::options().write(true).open(&old).unwrap().set_modified(long_ago).unwrap();
        prune(data.path()).unwrap();
        assert!(!old.exists() && recent.exists());
    }
}
