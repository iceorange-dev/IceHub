//! Cloud saves for installed games: the settings of `CloudRedirect` and of its host.
//!
//! Steam refuses to store the saves of a game the account does not own. `OpenSteamTool` can load
//! a DLL that answers those requests instead and keeps the files in the account's own space for
//! screenshots (app 760), which holds 20 GB and needs no extra account.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use serde_json::{Map, Value};
use toml_edit::{DocumentMut, table, value};

use crate::files;

/// Chooses where saves go, then has `OpenSteamTool` load the DLL.
pub fn enable(steam: &Path) -> Result<()> {
    configure(steam, &config_file()?)?;
    switch(steam, true)
}

pub fn disable(steam: &Path) -> Result<()> {
    switch(steam, false)
}

fn config_file() -> Result<PathBuf> {
    let roaming = std::env::var_os("APPDATA").context("找不到 APPDATA")?;
    Ok(PathBuf::from(roaming).join("CloudRedirect").join("config.json"))
}

/// Keeps a storage provider the user chose earlier. The DLL's own updater is switched off, since
/// it would replace what `IceHub` verified and recorded.
fn configure(steam: &Path, config: &Path) -> Result<()> {
    let saved = files::read(config)?.map(|json| serde_json::from_slice(&json)).transpose();
    let mut settings: Map<String, Value> = saved.context("CloudRedirect 的 config.json 已損壞")?.unwrap_or_default();
    settings.entry("provider").or_insert_with(|| "steam760".into());
    settings.insert("steam_path".into(), steam.to_string_lossy().into());
    settings.insert("auto_update_dll".into(), false.into());
    files::write(config, &serde_json::to_vec_pretty(&settings)?)
}

/// Changes one line of a file that also holds the user's own settings and comments.
fn switch(steam: &Path, enabled: bool) -> Result<()> {
    let file = steam.join("opensteamtool.toml");
    let text = String::from_utf8(files::read(&file)?.unwrap_or_default())?;
    let mut document: DocumentMut = text.parse().context("opensteamtool.toml 已損壞")?;
    let cloud = document.entry("cloud").or_insert_with(table).as_table_like_mut();
    cloud.context("opensteamtool.toml 的 cloud 不是區段")?.insert("enabled", value(enabled));
    files::write(&file, document.to_string().as_bytes())
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn read(file: &Path) -> String {
        String::from_utf8(files::read(file).unwrap().unwrap()).unwrap()
    }

    #[test]
    fn switching_changes_nothing_else_in_the_file() {
        let steam = tempfile::tempdir().unwrap();
        let file = steam.path().join("opensteamtool.toml");
        let own = "# mine\n[manifest]\nurl = \"wudrm\" # faster\n";
        files::write(&file, own.as_bytes()).unwrap();
        switch(steam.path(), true).unwrap();
        assert_eq!(read(&file), format!("{own}\n[cloud]\nenabled = true\n"));
        switch(steam.path(), false).unwrap();
        assert_eq!(read(&file), format!("{own}\n[cloud]\nenabled = false\n"));
    }

    #[test]
    fn switching_works_without_a_file() {
        let steam = tempfile::tempdir().unwrap();
        switch(steam.path(), true).unwrap();
        assert_eq!(read(&steam.path().join("opensteamtool.toml")), "[cloud]\nenabled = true\n");
    }

    #[test]
    fn an_unreadable_file_is_left_alone() {
        let steam = tempfile::tempdir().unwrap();
        let file = steam.path().join("opensteamtool.toml");
        for broken in ["[cloud", "cloud = 1\n"] {
            files::write(&file, broken.as_bytes()).unwrap();
            assert!(switch(steam.path(), true).is_err());
            assert_eq!(read(&file), broken);
        }
    }

    #[test]
    fn a_provider_chosen_earlier_is_kept() {
        let directory = tempfile::tempdir().unwrap();
        let config = directory.path().join("config.json");
        let settings = || serde_json::from_str::<Value>(&read(&config)).unwrap();
        configure(Path::new(r"C:\Steam"), &config).unwrap();
        let fresh = json!({ "provider": "steam760", "steam_path": r"C:\Steam", "auto_update_dll": false });
        assert_eq!(settings(), fresh);

        files::write(&config, br#"{"provider":"gdrive","token_path":"t","auto_update_dll":true}"#).unwrap();
        configure(Path::new(r"D:\Steam"), &config).unwrap();
        let kept = json!({
            "provider": "gdrive", "token_path": "t", "steam_path": r"D:\Steam", "auto_update_dll": false,
        });
        assert_eq!(settings(), kept);

        files::write(&config, b"{").unwrap();
        assert!(configure(Path::new(r"C:\Steam"), &config).is_err());
        assert_eq!(read(&config), "{");
    }
}
