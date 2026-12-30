//! The Lua files `OpenSteamTool` reads from `<Steam>\config\lua`.
//!
//! Remote text is parsed into [`Line`]s and written back out from those values, so
//! nothing but the three commands below can reach the disk.

use std::{
    fmt::{self, Write},
    fs,
    path::{Path, PathBuf},
    str::FromStr,
    time::SystemTime,
};

use anyhow::{Context, Result, anyhow, bail, ensure};

use crate::{files, steam::AppId};

/// First line of every file `IceHub` writes; marks the file as ours.
const MARKER: &str = "-- IceHub";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DepotKey(String);

impl FromStr for DepotKey {
    type Err = anyhow::Error;

    fn from_str(text: &str) -> Result<Self> {
        ensure!(
            text.len() == 64 && text.bytes().all(|byte| byte.is_ascii_hexdigit()),
            "depot key 必須是 64 位十六進位"
        );
        Ok(Self(text.to_ascii_lowercase()))
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum Line {
    App(AppId),
    Key(AppId, DepotKey),
    Manifest(AppId, u64),
}

impl fmt::Display for Line {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::App(id) => write!(formatter, "addappid({id})"),
            Self::Key(depot, DepotKey(key)) => write!(formatter, "addappid({depot}, 1, \"{key}\")"),
            Self::Manifest(depot, gid) => write!(formatter, "setManifestid({depot}, \"{gid}\")"),
        }
    }
}

impl FromStr for Line {
    type Err = anyhow::Error;

    fn from_str(code: &str) -> Result<Self> {
        let call = code.strip_suffix(')').and_then(|call| call.split_once('('));
        let (function, arguments) = call.context("不是函式呼叫")?;
        let arguments: Vec<_> = arguments.split(',').map(str::trim).collect();
        Ok(match (function.trim(), arguments.as_slice()) {
            ("addappid", [id]) => Self::App(id.parse()?),
            // OpenSteamTool ignores the middle argument: Ryuu writes 0, others write 1.
            ("addappid", [depot, "0" | "1", key]) => Self::Key(depot.parse()?, unquote(key)?.parse()?),
            ("setManifestid", [depot, gid]) => Self::Manifest(depot.parse()?, unquote(gid)?.parse()?),
            _ => bail!("不允許的指令"),
        })
    }
}

fn unquote(text: &str) -> Result<&str> {
    text.strip_prefix('"').and_then(|text| text.strip_suffix('"')).context("必須是字串")
}

/// Parses remote Lua, rejecting it unless every line is known and `app` is registered.
pub fn parse(source: &str, app: AppId) -> Result<Vec<Line>> {
    let mut lines = Vec::new();
    for (number, line) in (1..).zip(source.lines()) {
        let code = line.split("--").next().unwrap_or_default().trim();
        if !code.is_empty() {
            lines.push(code.parse().map_err(|error| anyhow!("Lua 第 {number} 行無效（{code:.40}）：{error}"))?);
        }
    }
    let registers_app = |line: &Line| matches!(line, Line::App(id) | Line::Key(id, _) if *id == app);
    ensure!(lines.iter().any(registers_app), "Lua 沒有登記 AppID {app}");
    Ok(lines)
}

/// One game in the library.
pub struct Entry {
    pub app: AppId,
    /// Written by `IceHub`, as opposed to placed there by the user.
    pub managed: bool,
    modified: SystemTime,
}

pub struct Library(PathBuf);

impl Library {
    pub fn new(steam: &Path) -> Self {
        Self(steam.join("config").join("lua"))
    }

    fn file(&self, app: AppId) -> PathBuf {
        self.0.join(format!("{app}.lua"))
    }

    pub fn add(&self, app: AppId, lines: &[Line]) -> Result<()> {
        let mut text = format!("{MARKER}\n");
        for line in lines {
            writeln!(text, "{line}")?;
        }
        files::write(&self.file(app), text.as_bytes())
    }

    pub fn remove(&self, app: AppId) -> Result<()> {
        fs::remove_file(self.file(app)).with_context(|| format!("無法刪除 {app}.lua"))
    }

    /// Lists games, most recently changed first. `data` holds the `IceHub` 1.x records.
    pub fn list(&self, data: &Path) -> Result<Vec<Entry>> {
        if !self.0.is_dir() {
            return Ok(Vec::new());
        }
        let mut entries = Vec::new();
        for file in fs::read_dir(&self.0)? {
            let path = file?.path();
            if let Some(app) = app_of(&path) {
                let managed = fs::read(&path)?.starts_with(MARKER.as_bytes()) || self.managed_by_v1(data, app);
                entries.push(Entry { app, managed, modified: path.metadata()?.modified()? });
            }
        }
        entries.sort_by_key(|entry| std::cmp::Reverse(entry.modified));
        Ok(entries)
    }

    fn managed_by_v1(&self, data: &Path, app: AppId) -> bool {
        let record = format!("{}.json", crate::deploy::slot(&format!("lua-{app}"), &self.0));
        data.join("state").join("library").join("manifests").join(record).is_file()
    }
}

fn app_of(path: &Path) -> Option<AppId> {
    let is_lua = path.extension().is_some_and(|extension| extension.eq_ignore_ascii_case("lua"));
    path.file_stem()?.to_str()?.parse().ok().filter(|_| is_lua)
}

#[cfg(test)]
mod tests {
    use super::*;

    const APP: AppId = AppId(400);

    fn key() -> String {
        "Ab".repeat(32)
    }

    #[test]
    fn known_commands_survive_a_round_trip() {
        let source = format!(
            "-- header\r\naddappid( 400 ) -- game\n\taddappid(401,1,\"{}\")\nsetManifestid(401 , \"18446744073709551615\")\n",
            key()
        );
        let lines = parse(&source, APP).unwrap();
        let expected =
            [Line::App(APP), Line::Key(AppId(401), key().parse().unwrap()), Line::Manifest(AppId(401), u64::MAX)];
        assert_eq!(lines, expected);
        let rendered: Vec<_> = lines.iter().map(ToString::to_string).collect();
        assert_eq!(parse(&rendered.join("\n"), APP).unwrap(), expected);
    }

    #[test]
    fn ryuu_files_are_accepted() {
        // Ryuu's exact layout, including the disabled manifest and the missing final newline.
        let source = format!("addappid(400)\naddappid(401,0,\"{}\")\n-- setManifestid(401,\"9039\")", key());
        let expected = [Line::App(APP), Line::Key(AppId(401), key().parse().unwrap())];
        assert_eq!(parse(&source, APP).unwrap(), expected);
    }

    #[test]
    fn anything_else_is_rejected() {
        for line in [
            "os.execute('calc')",
            "addappid(400) os.execute('calc')",
            "addappid(400) addappid(401)",
            "addappid(-1)",
            "addappid(4294967296)",
            "addappid(401, 0, \"00\")",
            "addappid(401, 2, \"abababababababababababababababababababababababababababababababab\")",
            "addappid(401, 1, \"abc\")",
            "setManifestid(401, 5)",
            "setManifestid(401, \"18446744073709551616\")",
            "--[[ comment\n]] os.execute('calc')",
            "addappid\u{202e}(400)",
        ] {
            assert!(parse(&format!("addappid(400)\n{line}"), APP).is_err(), "{line}");
        }
    }

    #[test]
    fn the_requested_app_must_be_registered() {
        assert!(parse("addappid(401)\nsetManifestid(400, \"1\")", APP).is_err());
    }

    #[test]
    fn the_library_distinguishes_its_own_files() {
        let steam = tempfile::tempdir().unwrap();
        let library = Library::new(steam.path());
        assert!(library.list(steam.path()).unwrap().is_empty());

        library.add(APP, &[Line::App(APP)]).unwrap();
        files::write(&library.file(AppId(7)), b"addappid(7)").unwrap();
        files::write(&library.0.join("notes.lua"), b"").unwrap();
        let mut entries = library.list(steam.path()).unwrap();
        entries.sort_by_key(|entry| entry.app);
        let found: Vec<_> = entries.iter().map(|entry| (entry.app, entry.managed)).collect();
        assert_eq!(found, [(AppId(7), false), (APP, true)]);

        library.remove(APP).unwrap();
        assert!(library.remove(APP).is_err());
    }
}
