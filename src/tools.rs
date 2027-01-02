//! The programs `IceHub` builds on: finding, downloading, installing, and removing them.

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
    cloud,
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
    Cloud,
}

type Archive = ZipArchive<Cursor<Vec<u8>>>;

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
    pub const ALL: [Self; 3] = [Self::Ost, Self::Cloud, Self::Steamless];

    pub const fn name(self) -> &'static str {
        match self {
            Self::Ost => "OpenSteamTool",
            Self::Steamless => "Steamless",
            Self::Cloud => "雲端存檔",
        }
    }

    pub const fn repository(self) -> &'static str {
        match self {
            // A maintained fork: upstream 1.4.8 stops current Steam clients from starting.
            Self::Ost => "iceorange-dev/OpenSteamTool",
            Self::Steamless => "atom0s/Steamless",
            // A maintained fork: the original repository was deleted.
            Self::Cloud => "huanyuejue/CloudRedirect",
        }
    }

    /// Whether a release asset of this name is the one to install.
    fn wants(self, asset: &str) -> bool {
        match self {
            Self::Ost | Self::Steamless => {
                !asset.contains("Debug") && Path::new(asset).extension() == Some(OsStr::new("zip"))
            }
            Self::Cloud => Product::Cloud.files().contains(&asset),
        }
    }

    pub fn latest(self) -> Result<Release> {
        let url = format!("https://api.github.com/repos/{}/releases/latest", self.repository());
        net::json(net::get(&url)).context("無法取得 GitHub release")
    }

    pub fn status(self, env: &Env) -> Result<Status> {
        match self {
            Self::Ost => in_steam(env, Product::Ost)?.status(),
            Self::Cloud => in_steam(env, Product::Cloud)?.status(),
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
        let bytes = release.download(self)?;
        match self {
            Self::Ost => install_ost(env, &release.tag, ZipArchive::new(Cursor::new(bytes))?)?,
            Self::Steamless => install_steamless(env, &release.tag, ZipArchive::new(Cursor::new(bytes))?)?,
            Self::Cloud => install_cloud(env, &release.tag, &bytes)?,
        }
        Ok(format!("已安裝 {}", release.tag))
    }

    pub fn uninstall(self, env: &Env) -> Result<String> {
        match self {
            Self::Ost => {
                ensure_steam_closed()?;
                in_steam(env, Product::Ost)?.uninstall()?;
            }
            Self::Cloud => {
                ensure_steam_closed()?;
                in_steam(env, Product::Cloud)?.uninstall()?;
                cloud::disable(&env.steam()?)?;
            }
            Self::Steamless => fs::remove_dir_all(steamless_dir(env))?,
        }
        Ok("已移除".into())
    }
}

impl Release {
    fn asset(&self, tool: Tool) -> Result<&Asset> {
        let asset = self.assets.iter().find(|asset| tool.wants(&asset.name));
        asset.with_context(|| format!("release {} 沒有需要的檔案", self.tag))
    }

    fn download(&self, tool: Tool) -> Result<Vec<u8>> {
        let asset = self.asset(tool)?;
        let bytes = net::bytes(net::get(&asset.browser_download_url)).context("下載失敗")?;
        asset.verify(&bytes)?;
        Ok(bytes)
    }
}

impl Asset {
    fn verify(&self, bytes: &[u8]) -> Result<()> {
        let expected = Digest::from_github(self.digest.as_deref().unwrap_or(STEAMLESS_3_1_0_5));
        ensure!(expected == Some(Digest::of(bytes)), "{} 的 SHA-256 不符", self.name);
        Ok(())
    }
}

fn in_steam(env: &Env, product: Product) -> Result<Deployment> {
    Ok(Deployment::new(&env.data, product, &env.steam()?))
}

fn install_cloud(env: &Env, tag: &str, dll: &[u8]) -> Result<()> {
    ensure_steam_closed()?;
    ensure!(Tool::Ost.status(env)? != Status::Absent, "請先安裝 OpenSteamTool，雲端存檔由它載入");
    let payload: Vec<_> = Product::Cloud.files().iter().map(|name| (*name, dll.to_vec())).collect();
    in_steam(env, Product::Cloud)?.install(tag, &payload)?;
    cloud::enable(&env.steam()?)
}

fn install_ost(env: &Env, tag: &str, mut archive: Archive) -> Result<()> {
    ensure_steam_closed()?;
    let mut payload = Vec::new();
    for &name in Product::Ost.files() {
        payload.push((name, extract(&mut archive, name)?));
    }
    in_steam(env, Product::Ost)?.install(tag, &payload)
}

/// Reads one file from an archive, wherever it is inside.
fn extract(archive: &mut Archive, name: &str) -> Result<Vec<u8>> {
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

fn install_steamless(env: &Env, tag: &str, mut archive: Archive) -> Result<()> {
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

    fn archive(files: &[&str]) -> Archive {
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
    fn each_tool_finds_its_own_asset() {
        let release =
            |names: &[&str]| Release { tag: "v1".into(), assets: names.iter().map(|name| asset(name, None)).collect() };
        let zips = release(&["Tool-1.4.8-Debug.zip", "notes.txt", "Tool-1.4.8-Release.zip"]);
        assert_eq!(zips.asset(Tool::Ost).unwrap().name, "Tool-1.4.8-Release.zip");
        assert!(zips.asset(Tool::Cloud).is_err());
        let dll = release(&["cloud_redirect.dll.sha256", "cloud_redirect.dll"]);
        assert_eq!(dll.asset(Tool::Cloud).unwrap().name, "cloud_redirect.dll");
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
