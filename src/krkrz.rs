//! The KRKRZ integrity-check patch: one embedded DLL beside the game executable.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};

use crate::{
    deploy::{Deployment, Product, Status},
    env::Env,
};

const PATCH: &[u8] = include_bytes!("../assets/krkrz/Version.dll");

/// A game executable the user picked, and what its directory looks like.
pub struct Target {
    pub exe: PathBuf,
    pub is_krkrz: bool,
    pub patch: Result<Status>,
}

impl Target {
    pub fn inspect(env: &Env, exe: PathBuf) -> Self {
        Self { is_krkrz: is_krkrz(&exe), patch: deployment(env, &exe).and_then(|patch| patch.status()), exe }
    }
}

pub fn deploy(env: &Env, exe: &Path) -> Result<String> {
    let payload: Vec<_> = Product::Krkrz.files().iter().map(|name| (*name, PATCH.to_vec())).collect();
    deployment(env, exe)?.install(env!("CARGO_PKG_VERSION"), &payload)?;
    Ok("已部署 Version.dll".into())
}

pub fn restore(env: &Env, exe: &Path) -> Result<String> {
    deployment(env, exe)?.uninstall()?;
    Ok("已移除 Version.dll 並還原原檔".into())
}

fn deployment(env: &Env, exe: &Path) -> Result<Deployment> {
    let directory = exe.parent().context("執行檔沒有上層目錄")?;
    Ok(Deployment::new(&env.data, Product::Krkrz, directory))
}

fn is_krkrz(exe: &Path) -> bool {
    let files = exe.parent().and_then(|directory| directory.read_dir().ok());
    files.into_iter().flatten().flatten().any(|file| {
        let name = file.file_name().to_string_lossy().to_lowercase();
        name == "startup.tjs" || Path::new(&name).extension().is_some_and(|extension| extension == "xp3")
    })
}
