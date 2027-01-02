//! Placing DLLs in someone else's directory, and undoing it later.
//!
//! A [`Receipt`] is saved before any target changes. It records what each file was
//! and every version `IceHub` ever put there, so whatever state a crash leaves behind
//! is recognisable, and simply repeating the operation completes it. That replaces
//! journals and rollback. A file matching neither record was changed by someone else
//! and is never touched.

use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};

use crate::files::{self, Digest};

#[derive(Clone, Copy)]
pub enum Product {
    Ost,
    Cloud,
    Krkrz,
}

impl Product {
    const fn id(self) -> &'static str {
        match self {
            Self::Ost => "ost",
            Self::Cloud => "cloud",
            Self::Krkrz => "krkrz",
        }
    }

    pub const fn files(self) -> &'static [&'static str] {
        match self {
            Self::Ost => &["OpenSteamTool.dll", "dwmapi.dll", "xinput1_4.dll"],
            Self::Cloud => &["cloud_redirect.dll"],
            Self::Krkrz => &["Version.dll"],
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum Status {
    Absent,
    /// The files exist, but `IceHub` did not put them there.
    Foreign,
    Installed(String),
    /// Installed by `IceHub`, but these files have since changed or disappeared.
    Modified(Vec<String>),
}

#[derive(Default, Serialize, Deserialize)]
struct Receipt {
    version: String,
    files: BTreeMap<String, Record>,
}

#[derive(Serialize, Deserialize)]
struct Record {
    original: Original,
    /// Every version deployed so far, newest last.
    deployed: Vec<Digest>,
}

#[derive(PartialEq, Eq, Serialize, Deserialize)]
enum Original {
    Absent,
    /// Kept beside the receipt under the same file name.
    Saved(Digest),
}

impl Record {
    fn recognises(&self, current: &Digest) -> bool {
        self.deployed.contains(current) || matches!(&self.original, Original::Saved(digest) if digest == current)
    }
}

pub struct Deployment {
    product: Product,
    root: PathBuf,
    /// Holds the receipt and the saved originals.
    store: PathBuf,
    v1_manifest: PathBuf,
}

/// Names the record of `product` in `root`. `IceHub` 1.x computed the same name.
pub fn slot(product: &str, root: &Path) -> String {
    let root = root.to_string_lossy().to_lowercase().replace('/', r"\");
    format!("{product}-{}", Digest::of(root.as_bytes()).short())
}

impl Deployment {
    pub fn new(data: &Path, product: Product, root: &Path) -> Self {
        let slot = slot(product.id(), root);
        Self {
            product,
            root: root.to_owned(),
            store: data.join("deployments").join(&slot),
            v1_manifest: data.join("state").join("manifests").join(format!("{slot}.json")),
        }
    }

    pub fn status(&self) -> Result<Status> {
        let Some(receipt) = self.receipt()? else {
            let foreign = self.product.files().iter().all(|name| self.root.join(name).exists());
            return Ok(if foreign { Status::Foreign } else { Status::Absent });
        };
        let mut modified = Vec::new();
        for (name, record) in receipt.files {
            if Digest::of_file(&self.root.join(&name))?.as_ref() != record.deployed.last() {
                modified.push(name);
            }
        }
        Ok(if modified.is_empty() { Status::Installed(receipt.version) } else { Status::Modified(modified) })
    }

    pub fn install(&self, version: &str, payload: &[(&str, Vec<u8>)]) -> Result<()> {
        let mut receipt = self.receipt()?.unwrap_or_default();
        version.clone_into(&mut receipt.version);
        for (name, bytes) in payload {
            let new = Digest::of(bytes);
            let record = match receipt.files.remove(*name) {
                Some(record) => self.verified(name, record)?,
                None => Record { original: self.save_original(name, &new)?, deployed: Vec::new() },
            };
            let deployed = record.deployed.into_iter().filter(|digest| *digest != new).chain([new.clone()]).collect();
            receipt.files.insert((*name).to_owned(), Record { deployed, ..record });
        }
        self.save_receipt(&receipt)?;
        self.publish(payload.iter().map(|(name, bytes)| (*name, bytes.as_slice())))
    }

    pub fn uninstall(&self) -> Result<()> {
        let receipt = self.receipt()?.context("不是由 IceHub 安裝，請手動移除")?;
        let mut originals = Vec::new();
        let mut created = Vec::new();
        for (name, record) in receipt.files {
            match self.verified(&name, record)?.original {
                Original::Absent => created.push(name),
                Original::Saved(digest) => {
                    let bytes = files::read(&self.store.join(&name))?.filter(|bytes| Digest::of(bytes) == digest);
                    originals.push((bytes.with_context(|| format!("{name} 的原檔備份遺失或損毀"))?, name));
                }
            }
        }
        self.publish(originals.iter().map(|(bytes, name)| (name.as_str(), bytes.as_slice())))?;
        for target in created.iter().map(|name| self.root.join(name)).filter(|target| target.exists()) {
            fs::remove_file(&target).with_context(|| format!("無法刪除 {}", target.display()))?;
        }
        // The receipt goes first: without it, leftover backups mean nothing.
        fs::remove_file(self.receipt_file())?;
        Ok(fs::remove_dir_all(&self.store)?)
    }

    fn receipt_file(&self) -> PathBuf {
        self.store.join("receipt.json")
    }

    /// Passes a record through unless its file was changed by someone else.
    fn verified(&self, name: &str, record: Record) -> Result<Record> {
        let current = Digest::of_file(&self.root.join(name))?;
        ensure!(current.is_none_or(|digest| record.recognises(&digest)), "{name} 已被其他程式修改，為避免破壞而停止");
        Ok(record)
    }

    /// Backs up the file about to be replaced. An identical file is not worth restoring.
    fn save_original(&self, name: &str, new: &Digest) -> Result<Original> {
        let Some(bytes) = files::read(&self.root.join(name))? else { return Ok(Original::Absent) };
        let digest = Digest::of(&bytes);
        if digest == *new {
            return Ok(Original::Absent);
        }
        files::write(&self.store.join(name), &bytes)?;
        Ok(Original::Saved(digest))
    }

    /// Stages every file before replacing the first, so a full disk changes nothing.
    fn publish<'a>(&self, payload: impl Iterator<Item = (&'a str, &'a [u8])>) -> Result<()> {
        let mut staged = Vec::new();
        for (name, bytes) in payload {
            let target = self.root.join(name);
            staged.push((files::stage(&target, bytes)?, target));
        }
        staged.into_iter().try_for_each(|(file, target)| files::publish(file, &target))
    }

    fn receipt(&self) -> Result<Option<Receipt>> {
        match files::read(&self.receipt_file())? {
            Some(json) => Ok(serde_json::from_slice(&json).context("安裝紀錄已損壞")?),
            None => self.import_v1(),
        }
    }

    fn save_receipt(&self, receipt: &Receipt) -> Result<()> {
        files::write(&self.receipt_file(), &serde_json::to_vec_pretty(receipt)?)
    }

    /// Converts the ownership manifest of an `IceHub` 1.x installation.
    fn import_v1(&self) -> Result<Option<Receipt>> {
        let Some(json) = files::read(&self.v1_manifest)? else { return Ok(None) };
        let manifest: ManifestV1 = serde_json::from_slice(&json).context("IceHub 1.x 安裝紀錄已損壞")?;
        let mut receipt = Receipt { version: manifest.version, files: BTreeMap::new() };
        for (name, file) in manifest.files {
            let original = if file.original_existed {
                let backup = files::read(&file.original_backup)?.with_context(|| format!("{name} 的原檔備份遺失"))?;
                files::write(&self.store.join(&name), &backup)?;
                Original::Saved(file.original_sha256)
            } else {
                Original::Absent
            };
            receipt.files.insert(name, Record { original, deployed: vec![file.deployed_sha256] });
        }
        self.save_receipt(&receipt)?;
        fs::remove_file(&self.v1_manifest)?;
        Ok(Some(receipt))
    }
}

#[derive(Deserialize)]
struct ManifestV1 {
    #[serde(default)]
    version: String,
    files: BTreeMap<String, FileV1>,
}

#[derive(Deserialize)]
struct FileV1 {
    original_existed: bool,
    original_backup: PathBuf,
    original_sha256: Digest,
    deployed_sha256: Digest,
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use tempfile::TempDir;

    use super::*;

    const DLL: &str = "Version.dll";

    struct Fixture {
        directory: TempDir,
        deployment: Deployment,
    }

    impl Fixture {
        fn new() -> Self {
            let directory = tempfile::tempdir().unwrap();
            let root = directory.path().join("game");
            fs::create_dir(&root).unwrap();
            let deployment = Deployment::new(directory.path(), Product::Krkrz, &root);
            Self { directory, deployment }
        }

        fn put(&self, bytes: &[u8]) {
            files::write(&self.deployment.root.join(DLL), bytes).unwrap();
        }

        fn target(&self) -> Option<Vec<u8>> {
            files::read(&self.deployment.root.join(DLL)).unwrap()
        }

        fn install(&self, version: &str) -> Result<()> {
            self.deployment.install(version, &[(DLL, version.as_bytes().to_vec())])
        }

        fn status(&self) -> Status {
            self.deployment.status().unwrap()
        }
    }

    #[test]
    fn uninstall_restores_the_first_original_after_updates() {
        let fixture = Fixture::new();
        fixture.put(b"original");
        assert_eq!(fixture.status(), Status::Foreign);
        fixture.install("v1").unwrap();
        fixture.install("v2").unwrap();
        assert_eq!(fixture.status(), Status::Installed("v2".into()));
        fixture.deployment.uninstall().unwrap();
        assert_eq!(fixture.target().unwrap(), b"original");
        assert!(fixture.deployment.uninstall().is_err(), "nothing left to uninstall");
    }

    #[test]
    fn uninstall_removes_files_that_did_not_exist_before() {
        let fixture = Fixture::new();
        fixture.install("v1").unwrap();
        fixture.deployment.uninstall().unwrap();
        assert_eq!((fixture.target(), fixture.status()), (None, Status::Absent));
    }

    #[test]
    fn a_file_changed_by_someone_else_is_never_touched() {
        let fixture = Fixture::new();
        fixture.install("v1").unwrap();
        fixture.put(b"foreign");
        assert_eq!(fixture.status(), Status::Modified(vec![DLL.into()]));
        assert!(fixture.install("v2").is_err());
        assert!(fixture.deployment.uninstall().is_err());
        assert_eq!(fixture.target().unwrap(), b"foreign");
    }

    #[test]
    fn repeating_an_interrupted_operation_completes_it() {
        let fixture = Fixture::new();
        fixture.put(b"original");
        fixture.install("v1").unwrap();
        // A crash after the receipt was saved leaves any earlier content in place.
        for leftover in [b"original".as_slice(), b"v1"] {
            fixture.install("v2").unwrap();
            fixture.put(leftover);
            assert_eq!(fixture.status(), Status::Modified(vec![DLL.into()]));
            fixture.install("v2").unwrap();
            assert_eq!(fixture.status(), Status::Installed("v2".into()));
        }
        fixture.put(b"original");
        fixture.deployment.uninstall().unwrap();
        assert_eq!(fixture.target().unwrap(), b"original");
    }

    #[test]
    fn a_damaged_backup_blocks_uninstall() {
        let fixture = Fixture::new();
        fixture.put(b"original");
        fixture.install("v1").unwrap();
        files::write(&fixture.deployment.store.join(DLL), b"damaged").unwrap();
        assert!(fixture.deployment.uninstall().is_err());
        assert_eq!(fixture.target().unwrap(), b"v1");
    }

    #[test]
    fn a_v1_installation_can_still_be_undone() {
        let fixture = Fixture::new();
        let backup = fixture.directory.path().join("v1-backup.dll");
        files::write(&backup, b"original").unwrap();
        fixture.put(b"patched");
        let manifest = json!({
            "schema": 1, "product": "krkrz", "version": "abc", "target_root": "ignored",
            "files": { DLL: {
                "original_existed": true,
                "original_backup": backup,
                "original_sha256": Digest::of(b"original"),
                "deployed_sha256": Digest::of(b"patched"),
            }},
        });
        files::write(&fixture.deployment.v1_manifest, manifest.to_string().as_bytes()).unwrap();
        assert_eq!(fixture.status(), Status::Installed("abc".into()));
        fixture.deployment.uninstall().unwrap();
        assert_eq!((fixture.target().unwrap(), fixture.status()), (b"original".to_vec(), Status::Foreign));
    }

    #[test]
    fn slots_match_the_names_v1_used() {
        assert_eq!(slot("ost", Path::new("C:/Program Files (x86)/Steam")), "ost-19fe7c9329ec04515acd");
    }
}
