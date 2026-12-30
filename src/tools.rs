//! `OpenSteamTool` and Steamless: finding, downloading, installing, and removing them.

use std::{
    ffi::OsStr,
    fs,
    io::{Cursor, Read},
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use sysinfo::{ProcessesToUpdate, System};
use zip::ZipArchive;

use crate::{
    deploy::{Deployment, Product, Status},
    env::Env,
    files::{self, Digest},
    net,
};

/// GitHub publishes no digest for assets this old. It was verified by hand, and any
/// other asset without a digest fails the comparison.
const STEAMLESS_3_1_0_5: &str = "sha256:e3e2d22e098ff3fb359b2876aa2bed9596f0501e6ff588cbffae90a76d2dc4f5";
const STEAMLESS_CLI: &str = "Steamless.CLI.exe";
/// Records the installed version; `IceHub` 1.x used the same file.
const STEAMLESS_RECORD: &str = ".icehub-ownership.json";

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Tool {
    Ost,
    Steamless,
}

#[derive(Clone, Deserialize)]
pub struct Release {
    #[serde(rename = "tag_name")]
    pub tag: String,
    assets: Vec<Asset>,
}

#[derive(Clone, Deserialize)]
struct Asset {
    name: String,
    browser_download_url: String,
    digest: Option<String>,
}

#[derive(Serialize, Deserialize)]
struct SteamlessRecord {
    version: String,
}

impl Tool {
    pub const ALL: [Self; 2] = [Self::Ost, Self::Steamless];

    pub const fn name(self) -> &'static str {
        match self {
            Self::Ost => "OpenSteamTool",
            Self::Steamless => "Steamless",
        }
    }

    pub const fn repository(self) -> &'static str {
        match self {
            // A maintained fork: upstream 1.4.8 stops current Steam clients from starting.
            Self::Ost => "iceorange-dev/OpenSteamTool",
            Self::Steamless => "atom0s/Steamless",
        }
    }

    pub fn latest(self) -> Result<Release> {
        let url = format!("https://api.github.com/repos/{}/releases/latest", self.repository());
        net::json(net::get(&url)).context("無法取得 GitHub release")
    }

    pub fn status(self, env: &Env) -> Result<Status> {
        match self {
            Self::Ost => ost(env)?.status(),
            Self::Steamless => {
                let record = files::read(&steamless_dir(env).join(STEAMLESS_RECORD))?;
                record.map_or(Ok(Status::Absent), |json| {
                    let record: SteamlessRecord = serde_json::from_slice(&json).context("Steamless 版本紀錄已損壞")?;
                    Ok(Status::Installed(record.version))
                })
            }
        }
    }

    pub fn install(self, env: &Env) -> Result<String> {
        let release = self.latest()?;
        let archive = release.download()?;
        match self {
            Self::Ost => install_ost(env, &release.tag, archive)?,
            Self::Steamless => install_steamless(env, &release.tag, archive)?,
        }
        Ok(format!("已安裝 {}", release.tag))
    }

    pub fn uninstall(self, env: &Env) -> Result<String> {
        match self {
            Self::Ost => {
                ensure_steam_closed()?;
                ost(env)?.uninstall()?;
            }
            Self::Steamless => fs::remove_dir_all(steamless_dir(env))?,
        }
        Ok("已移除".into())
    }
}

impl Release {
    fn asset(&self) -> Result<&Asset> {
        let wanted = |asset: &&Asset| {
            !asset.name.contains("Debug") && Path::new(&asset.name).extension() == Some(OsStr::new("zip"))
        };
        self.assets.iter().find(wanted).with_context(|| format!("release {} 沒有 zip", self.tag))
    }

    fn download(&self) -> Result<ZipArchive<Cursor<Vec<u8>>>> {
        let asset = self.asset()?;
        let bytes = net::bytes(net::get(&asset.browser_download_url)).context("下載失敗")?;
        asset.verify(&bytes)?;
        Ok(ZipArchive::new(Cursor::new(bytes))?)
    }
}

impl Asset {
    fn verify(&self, bytes: &[u8]) -> Result<()> {
        let expected = Digest::from_github(self.digest.as_deref().unwrap_or(STEAMLESS_3_1_0_5));
        ensure!(expected == Some(Digest::of(bytes)), "{} 的 SHA-256 不符", self.name);
        Ok(())
    }
}

fn ost(env: &Env) -> Result<Deployment> {
    Ok(Deployment::new(&env.data, Product::Ost, &env.steam()?))
}

fn install_ost(env: &Env, tag: &str, mut archive: ZipArchive<Cursor<Vec<u8>>>) -> Result<()> {
    ensure_steam_closed()?;
    let mut payload = Vec::new();
    for &name in Product::Ost.files() {
        payload.push((name, extract(&mut archive, name)?));
    }
    ost(env)?.install(tag, &payload)
}

/// Reads one file from an archive, wherever it is inside.
fn extract(archive: &mut ZipArchive<Cursor<Vec<u8>>>, name: &str) -> Result<Vec<u8>> {
    let index = (0..archive.len())
        .find(|&index| {
            let path = archive.by_index(index).ok().and_then(|file| file.enclosed_name());
            path.is_some_and(|path| path.file_name() == Some(OsStr::new(name)))
        })
        .with_context(|| format!("zip 中缺少 {name}"))?;
    let mut bytes = Vec::new();
    archive.by_index(index)?.read_to_end(&mut bytes)?;
    Ok(bytes)
}

fn steamless_dir(env: &Env) -> PathBuf {
    env.data.join("tools").join("steamless")
}

pub fn steamless_cli(env: &Env) -> Result<PathBuf> {
    let cli = steamless_dir(env).join(STEAMLESS_CLI);
    ensure!(cli.is_file(), "尚未安裝 Steamless，請先到「工具」頁安裝");
    Ok(cli)
}

fn install_steamless(env: &Env, tag: &str, mut archive: ZipArchive<Cursor<Vec<u8>>>) -> Result<()> {
    let target = steamless_dir(env);
    let tools = env.data.join("tools");
    fs::create_dir_all(&tools)?;
    let staging = tempfile::tempdir_in(&tools)?;
    archive.extract(staging.path())?;
    ensure!(staging.path().join(STEAMLESS_CLI).is_file(), "zip 中缺少 {STEAMLESS_CLI}");
    let record = SteamlessRecord { version: tag.to_owned() };
    files::write(&staging.path().join(STEAMLESS_RECORD), &serde_json::to_vec(&record)?)?;
    if target.exists() {
        fs::remove_dir_all(&target)?;
    }
    Ok(fs::rename(staging.keep(), target)?)
}

/// Steam keeps the DLLs loaded, so they can only be replaced while it is closed.
fn ensure_steam_closed() -> Result<()> {
    let mut system = System::new()?;
    system.refresh_processes(ProcessesToUpdate::All, true);
    let running = system.processes_by_exact_name(OsStr::new("steam.exe")).next().is_some();
    ensure!(!running, "Steam 正在執行，請先完全關閉");
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use zip::{ZipWriter, write::SimpleFileOptions};

    use super::*;

    fn asset(name: &str, digest: Option<&str>) -> Asset {
        Asset { name: name.into(), browser_download_url: String::new(), digest: digest.map(Into::into) }
    }

    fn archive(files: &[&str]) -> ZipArchive<Cursor<Vec<u8>>> {
        let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
        for name in files {
            writer.start_file(*name, SimpleFileOptions::default()).unwrap();
            writer.write_all(name.as_bytes()).unwrap();
        }
        ZipArchive::new(writer.finish().unwrap()).unwrap()
    }

    fn env(data: &Path) -> Env {
        Env { data: data.to_owned(), settings: crate::env::Settings::default() }
    }

    #[test]
    fn the_release_build_is_chosen_over_the_debug_build() {
        let assets = ["Tool-1.4.8-Debug.zip", "notes.txt", "Tool-1.4.8-Release.zip"].map(|name| asset(name, None));
        let release = Release { tag: "1.4.8".into(), assets: assets.into() };
        assert_eq!(release.asset().unwrap().name, "Tool-1.4.8-Release.zip");
    }

    #[test]
    fn a_download_must_match_its_digest() {
        let digest = "sha256:BA7816BF8F01CFEA414140DE5DAE2223B00361A396177A9CB410FF61F20015AD";
        assert!(asset("a.zip", Some(digest)).verify(b"abc").is_ok());
        assert!(asset("a.zip", Some(digest)).verify(b"abd").is_err());
        assert!(asset("a.zip", Some("md5:00")).verify(b"abc").is_err());
        assert!(asset("a.zip", None).verify(b"abc").is_err(), "no digest means only the pinned asset passes");
    }

    #[test]
    fn files_are_found_anywhere_but_must_exist() {
        let mut archive = archive(&["nested/dwmapi.dll"]);
        assert_eq!(extract(&mut archive, "dwmapi.dll").unwrap(), b"nested/dwmapi.dll");
        assert!(extract(&mut archive, "OpenSteamTool.dll").is_err());
    }

    #[test]
    fn steamless_is_replaced_as_a_whole() {
        let directory = tempfile::tempdir().unwrap();
        let env = env(directory.path());
        assert!(install_steamless(&env, "v0", archive(&["readme.txt"])).is_err());
        assert_eq!(Tool::Steamless.status(&env).unwrap(), Status::Absent);

        install_steamless(&env, "v1", archive(&[STEAMLESS_CLI, "Plugins/old.dll"])).unwrap();
        install_steamless(&env, "v2", archive(&[STEAMLESS_CLI, "Plugins/new.dll"])).unwrap();
        assert_eq!(Tool::Steamless.status(&env).unwrap(), Status::Installed("v2".into()));
        assert!(!steamless_dir(&env).join("Plugins/old.dll").exists());

        Tool::Steamless.uninstall(&env).unwrap();
        assert!(steamless_cli(&env).is_err());
    }
}
