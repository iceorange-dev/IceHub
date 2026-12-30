//! Where a game's Lua comes from.

use std::{collections::BTreeMap, collections::HashMap, fs, path::Path, time::Duration};

use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize, de::IgnoredAny};

use crate::{
    env::Env,
    files,
    job::Reporter,
    lua::{self, Line},
    net,
    steam::AppId,
};

const DAY: Duration = Duration::from_hours(24);

#[derive(Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Source {
    #[default]
    Auto,
    Ryuu,
    Sudama,
}

impl Source {
    pub const ALL: [Self; 3] = [Self::Auto, Self::Ryuu, Self::Sudama];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Auto => "自動（Ryuu → Sudama）",
            Self::Ryuu => "僅 Ryuu",
            Self::Sudama => "僅 Sudama",
        }
    }

    pub fn fetch(self, app: AppId, env: &Env, reporter: &Reporter) -> Result<Vec<Line>> {
        match self {
            Self::Ryuu => ryuu(app, env).context("Ryuu"),
            Self::Sudama => sudama(app, env).context("Sudama"),
            Self::Auto => Self::Ryuu.fetch(app, env, reporter).or_else(|error| {
                reporter.log(format!("{error:#}，改用 Sudama"));
                Self::Sudama.fetch(app, env, reporter)
            }),
        }
    }
}

fn ryuu(app: AppId, env: &Env) -> Result<Vec<Line>> {
    let key = env.settings.ryuu_key.trim();
    ensure!(!key.is_empty(), "尚未設定 Auth Key");
    let request = net::get(&format!("https://generator.ryuu.lol/api/download/{app}"))
        .query("file_type", "lua")
        .header("X-Auth-Key", key);
    lua::parse(&String::from_utf8(net::bytes(request)?)?, app)
}

#[derive(Deserialize)]
struct AppInfo {
    data: HashMap<AppId, Depots>,
}

#[derive(Deserialize)]
struct Depots {
    #[serde(default)]
    depots: BTreeMap<String, Depot>,
}

/// `SteamCMD` mixes settings such as `baselanguages` in with the depots.
#[derive(Deserialize)]
#[serde(untagged)]
enum Depot {
    Public { manifests: Manifests },
    Other(IgnoredAny),
}

#[derive(Deserialize)]
struct Manifests {
    public: Manifest,
}

#[derive(Deserialize)]
struct Manifest {
    gid: String,
}

/// Combines public depot manifests from `SteamCMD` with Sudama's depot keys.
fn sudama(app: AppId, env: &Env) -> Result<Vec<Line>> {
    let info: AppInfo = net::json(net::get(&format!("https://api.steamcmd.net/v1/info/{app}")))?;
    let keys = depot_keys(&env.data.join("cache").join("sudama_cache.json"))?;
    assemble(app, &info, &keys)
}

fn assemble(app: AppId, info: &AppInfo, keys: &HashMap<String, String>) -> Result<Vec<Line>> {
    let mut lines = vec![Line::App(app)];
    let depots = info.data.get(&app).context("SteamCMD 沒有這個 AppID")?;
    for (name, depot) in &depots.depots {
        if let (Ok(id), Depot::Public { manifests }) = (name.parse(), depot) {
            let key = keys.get(name).and_then(|key| key.parse().ok());
            lines.push(key.map_or(Line::App(id), |key| Line::Key(id, key)));
            lines.push(Line::Manifest(id, manifests.public.gid.parse()?));
        }
    }
    ensure!(lines.iter().any(|line| matches!(line, Line::Key(..))), "沒有任何 depot 金鑰");
    Ok(lines)
}

/// The whole key database, downloaded at most once a day.
fn depot_keys(cache: &Path) -> Result<HashMap<String, String>> {
    let fresh = fs::metadata(cache)
        .and_then(|file| file.modified())
        .is_ok_and(|time| time.elapsed().is_ok_and(|age| age < DAY));
    let cached = files::read(cache)?.filter(|_| fresh).and_then(|json| serde_json::from_slice(&json).ok());
    if let Some(keys) = cached {
        return Ok(keys);
    }
    let json = net::bytes(net::get("https://api.993499094.xyz/depotkeys.json"))?;
    let keys = serde_json::from_slice(&json)?;
    files::write(cache, &json)?;
    Ok(keys)
}

#[cfg(test)]
mod tests {
    use super::*;

    const INFO: &str = r#"{"data":{"400":{"depots":{
        "401":{"manifests":{"public":{"gid":"11"}}},
        "402":{"manifests":{"public":{"gid":"22"}}},
        "403":{"manifests":{"beta":{"gid":"33"}}},
        "404":{"config":{}},
        "baselanguages":"english"}}}}"#;

    #[test]
    fn depots_are_joined_with_their_keys() {
        let info = serde_json::from_str(INFO).unwrap();
        let key = "ab".repeat(32);
        let keys = HashMap::from([("401".to_owned(), key.clone()), ("402".to_owned(), "broken".to_owned())]);
        let expected = [
            Line::App(AppId(400)),
            Line::Key(AppId(401), key.parse().unwrap()),
            Line::Manifest(AppId(401), 11),
            Line::App(AppId(402)),
            Line::Manifest(AppId(402), 22),
        ];
        assert_eq!(assemble(AppId(400), &info, &keys).unwrap(), expected);
        assert!(assemble(AppId(400), &info, &HashMap::new()).is_err(), "useless without a key");
        assert!(assemble(AppId(1), &info, &keys).is_err(), "unknown app");
    }

    #[test]
    fn a_fresh_cache_is_used_without_the_network() {
        let directory = tempfile::tempdir().unwrap();
        let cache = directory.path().join("keys.json");
        files::write(&cache, br#"{"401":"key"}"#).unwrap();
        assert_eq!(depot_keys(&cache).unwrap()["401"], "key");
    }
}
