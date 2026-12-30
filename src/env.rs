//! Where `IceHub` keeps its data, what the user configured, and where Steam lives.
//!
//! File names and JSON fields match `IceHub` 1.x, so an upgrade keeps its settings.

use std::{
    collections::BTreeMap,
    path::{self, PathBuf},
};

use anyhow::{Context, Result, anyhow};
use base64::{Engine, prelude::BASE64_STANDARD};
use serde::{Deserialize, Serialize};
use windows_dpapi::{Scope, decrypt_data, encrypt_data};
use windows_registry::CURRENT_USER;

use crate::{files, sources::Source};

const RYUU_KEY: &str = "Ryuu_Auth_Key";

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    #[serde(rename = "Custom_Steam_Path")]
    pub steam_dir: String,
    #[serde(rename = "default_source")]
    pub source: Source,
    pub sidebar_collapsed: bool,
    /// Never written to `config.json`; see [`Vault`].
    #[serde(skip)]
    pub ryuu_key: String,
}

/// Secrets encrypted by Windows for the current user.
#[derive(Serialize, Deserialize)]
struct Vault {
    format: String,
    protection: String,
    credentials: BTreeMap<String, String>,
}

#[derive(Clone)]
pub struct Env {
    pub data: PathBuf,
    pub settings: Settings,
}

/// `data` beside the executable in portable mode, otherwise `%LOCALAPPDATA%\IceHub`.
pub fn data_dir() -> Result<PathBuf> {
    let exe = std::env::current_exe()?;
    let portable = exe.with_file_name("portable.flag").is_file();
    if portable {
        return Ok(exe.with_file_name("data"));
    }
    let local = std::env::var_os("LOCALAPPDATA").context("找不到 LOCALAPPDATA")?;
    Ok(PathBuf::from(local).join("IceHub"))
}

impl Env {
    fn config_file(&self) -> PathBuf {
        self.data.join("config").join("config.json")
    }

    fn credentials_file(&self) -> PathBuf {
        self.data.join("config").join("credentials.json")
    }

    /// Replaces the in-memory settings with the saved ones.
    pub fn load(&mut self) -> Result<()> {
        if let Some(json) = files::read(&self.config_file())? {
            self.settings = serde_json::from_slice(&json).context("config.json 已損壞")?;
        }
        if let Some(json) = files::read(&self.credentials_file())? {
            let vault: Vault = serde_json::from_slice(&json).context("credentials.json 已損壞")?;
            self.settings.ryuu_key = vault.credentials.get(RYUU_KEY).map_or(Ok(String::new()), |key| decrypt(key))?;
        }
        Ok(())
    }

    pub fn save(&self) -> Result<()> {
        let vault = Vault {
            format: "icehub-credentials-v1".into(),
            protection: "windows-dpapi".into(),
            credentials: BTreeMap::from([(RYUU_KEY.into(), encrypt(self.settings.ryuu_key.trim())?)]),
        };
        files::write(&self.credentials_file(), &serde_json::to_vec_pretty(&vault)?)?;
        files::write(&self.config_file(), &serde_json::to_vec_pretty(&self.settings)?)
    }

    /// The configured Steam directory, falling back to the one Steam registered.
    pub fn steam(&self) -> Result<PathBuf> {
        let registered = CURRENT_USER.open(r"Software\Valve\Steam").and_then(|key| key.get_string("SteamPath"));
        let found = [self.settings.steam_dir.trim().to_owned(), registered.unwrap_or_default()]
            .into_iter()
            .map(PathBuf::from)
            .find(|directory| directory.join("steam.exe").is_file())
            .context("找不到 Steam，請在「設定」指定安裝目錄")?;
        Ok(path::absolute(found)?)
    }
}

fn encrypt(secret: &str) -> Result<String> {
    let bytes =
        encrypt_data(secret.as_bytes(), Scope::User, None).map_err(|error| anyhow!("無法加密 Ryuu Key：{error}"))?;
    Ok(BASE64_STANDARD.encode(bytes))
}

fn decrypt(secret: &str) -> Result<String> {
    let bytes = BASE64_STANDARD.decode(secret).context("credentials.json 已損壞")?;
    let plain = decrypt_data(&bytes, Scope::User, None).map_err(|error| anyhow!("無法解密 Ryuu Key：{error}"))?;
    Ok(String::from_utf8(plain)?)
}
