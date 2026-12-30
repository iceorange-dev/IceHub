//! Filesystem primitives. Every file `IceHub` writes goes through this module.

use std::{fs, io::ErrorKind, io::Write, path::Path};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};
use tempfile::NamedTempFile;

/// A lowercase hexadecimal SHA-256.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Digest(String);

impl Digest {
    pub fn of(bytes: &[u8]) -> Self {
        Self(Sha256::digest(bytes).iter().fold(String::new(), |hex, byte| hex + &format!("{byte:02x}")))
    }

    /// Hashes a file, or returns `None` when it does not exist.
    pub fn of_file(path: &Path) -> Result<Option<Self>> {
        Ok(read(path)?.as_deref().map(Self::of))
    }

    /// Parses GitHub's `sha256:<hex>` notation.
    pub fn from_github(text: &str) -> Option<Self> {
        text.strip_prefix("sha256:").map(|hex| Self(hex.to_ascii_lowercase()))
    }

    /// The first 20 digits, used to name a directory after a path.
    pub fn short(&self) -> String {
        format!("{:.20}", self.0)
    }
}

/// Reads a file, or returns `None` when it does not exist.
pub fn read(path: &Path) -> Result<Option<Vec<u8>>> {
    match fs::read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error).with_context(|| format!("無法讀取 {}", path.display())),
    }
}

/// Writes `bytes` durably beside `target`, ready to be published by a rename.
pub fn stage(target: &Path, bytes: &[u8]) -> Result<NamedTempFile> {
    let write = || {
        let directory = target.parent().unwrap_or(target);
        fs::create_dir_all(directory)?;
        let mut file = NamedTempFile::new_in(directory)?;
        file.write_all(bytes)?;
        file.as_file().sync_all()?;
        std::io::Result::Ok(file)
    };
    write().with_context(|| format!("無法寫入 {}", target.display()))
}

/// Atomically replaces `target` with a staged file.
pub fn publish(staged: NamedTempFile, target: &Path) -> Result<()> {
    staged.persist(target).with_context(|| format!("無法取代 {}", target.display()))?;
    Ok(())
}

pub fn write(target: &Path, bytes: &[u8]) -> Result<()> {
    publish(stage(target, bytes)?, target)
}
