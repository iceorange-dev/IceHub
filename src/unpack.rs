//! Running Steamless on a game executable.

use std::{
    ffi::OsString,
    fs,
    io::{self, BufRead, BufReader, PipeReader},
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    thread,
    time::{Duration, Instant},
};

use anyhow::{Context, Result, bail, ensure};

use crate::{env::Env, job::Reporter, tools};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const TIMEOUT: Duration = Duration::from_mins(10);

/// A Steamless command line switch, whether it starts enabled, and what it does.
pub struct Flag(pub &'static str, pub bool, pub &'static str);

pub const FLAGS: [Flag; 8] = [
    Flag("--realign", true, "重新對齊 sections（建議）"),
    Flag("--recalcchecksum", true, "重新計算 PE checksum（建議）"),
    Flag("--keepbind", false, "保留 .bind section（DRM stub 所在）"),
    Flag("--keepstub", false, "保留 DOS stub"),
    Flag("--dumppayload", false, "輸出 stub payload 供分析"),
    Flag("--dumpdrmp", false, "輸出 SteamDRMP.dll 供分析"),
    Flag("--exp", false, "啟用實驗性 unpacker"),
    Flag("--quiet", false, "不輸出 debug log"),
];

/// What becomes of the unpacked executable.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Output {
    KeepBeside,
    ReplaceOriginal,
}

impl Output {
    pub const ALL: [Self; 2] = [Self::KeepBeside, Self::ReplaceOriginal];

    pub const fn label(self) -> &'static str {
        match self {
            Self::KeepBeside => "另存為 .unpacked.exe",
            Self::ReplaceOriginal => "覆蓋原檔（先備份成 .bak）",
        }
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct Request {
    pub exe: PathBuf,
    pub flags: Vec<&'static str>,
    pub output: Output,
}

pub fn unpack(env: &Env, Request { exe, flags, output }: &Request, reporter: &Reporter) -> Result<String> {
    let cli = tools::steamless_cli(env)?;
    let unpacked = with_suffix(exe, ".unpacked.exe");
    if unpacked.exists() {
        fs::rename(&unpacked, free_backup_path(&unpacked))?;
    }
    let mut command = Command::new(cli);
    command.args(flags).arg(exe);
    run(command, reporter)?;
    ensure!(unpacked.is_file(), "沒有產生輸出，可能沒有 SteamStub");
    match output {
        Output::KeepBeside => Ok(format!("已輸出 {}", unpacked.display())),
        Output::ReplaceOriginal => replace(exe, &unpacked),
    }
}

/// Swaps in the unpacked executable; the rename either fully happens or not at all.
fn replace(exe: &Path, unpacked: &Path) -> Result<String> {
    let backup = free_backup_path(exe);
    fs::copy(exe, &backup).context("無法備份原檔")?;
    fs::rename(unpacked, exe).context("無法覆蓋原檔")?;
    Ok(format!("已覆蓋原檔，備份於 {}", backup.display()))
}

fn run(mut command: Command, reporter: &Reporter) -> Result<()> {
    let (reader, writer) = io::pipe()?;
    let mut child = command
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(Stdio::null())
        .stdout(writer.try_clone()?)
        .stderr(writer)
        .spawn()
        .context("無法啟動 Steamless")?;
    // The command still owns the write end; the reader sees no end of file until it is gone.
    drop(command);
    thread::scope(|scope| {
        scope.spawn(|| forward(reader, reporter));
        wait(&mut child, reporter)
    })
}

fn forward(reader: PipeReader, reporter: &Reporter) {
    for line in BufReader::new(reader).split(b'\n').map_while(Result::ok) {
        reporter.log(String::from_utf8_lossy(&line).trim_end().to_owned());
    }
}

fn wait(child: &mut Child, reporter: &Reporter) -> Result<()> {
    let deadline = Instant::now() + TIMEOUT;
    loop {
        if let Some(status) = child.try_wait()? {
            ensure!(status.success(), "Steamless 失敗（{status}），可能沒有 SteamStub");
            return Ok(());
        }
        if reporter.cancelled() || Instant::now() > deadline {
            child.kill()?;
            child.wait()?;
            bail!("已取消或逾時");
        }
        thread::sleep(Duration::from_millis(50));
    }
}

fn with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut name = OsString::from(path);
    name.push(suffix);
    name.into()
}

/// The first unused name among `<path>.bak`, `<path>.bak.1`, `<path>.bak.2`, …
fn free_backup_path(path: &Path) -> PathBuf {
    let numbered = (1..).map(|number: u32| format!(".bak.{number}"));
    let mut candidates = [".bak".to_owned()].into_iter().chain(numbered).map(|suffix| with_suffix(path, &suffix));
    candidates.find(|candidate| !candidate.exists()).unwrap_or_else(|| with_suffix(path, ".bak"))
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;

    use super::*;
    use crate::{files, job::Event};

    #[test]
    fn replacing_never_reuses_a_backup_name() {
        let directory = tempfile::tempdir().unwrap();
        let exe = directory.path().join("game.exe");
        let unpacked = with_suffix(&exe, ".unpacked.exe");
        for (content, backup) in [("first", "game.exe.bak"), ("second", "game.exe.bak.1")] {
            files::write(&exe, content.as_bytes()).unwrap();
            files::write(&unpacked, b"unpacked").unwrap();
            replace(&exe, &unpacked).unwrap();
            assert_eq!(fs::read(&exe).unwrap(), b"unpacked");
            assert_eq!(fs::read(directory.path().join(backup)).unwrap(), content.as_bytes());
        }
    }

    #[test]
    fn a_failed_replacement_keeps_the_original() {
        let directory = tempfile::tempdir().unwrap();
        let exe = directory.path().join("game.exe");
        files::write(&exe, b"original").unwrap();
        assert!(replace(&exe, &directory.path().join("missing")).is_err());
        assert_eq!(fs::read(&exe).unwrap(), b"original");
    }

    #[test]
    fn output_is_forwarded_and_failure_reported() {
        let (sender, lines) = mpsc::channel();
        let reporter = Reporter::new(move |event| sender.send(event).unwrap());
        let shell = |script: &str| {
            let mut command = Command::new("cmd");
            command.args(["/c", script]);
            command
        };
        run(shell("echo out& echo err 1>&2"), &reporter).unwrap();
        assert!(run(shell("exit 3"), &reporter).is_err());
        let text = |event| if let Event::Output(line) = event { line.trim().to_owned() } else { String::new() };
        let mut lines: Vec<_> = lines.try_iter().map(text).collect();
        lines.sort();
        assert_eq!(lines, ["err", "out"]);
    }

    #[test]
    fn cancelling_kills_the_process() {
        let reporter = Reporter::new(drop);
        reporter.cancel();
        let mut command = Command::new("ping");
        command.args(["-n", "30", "127.0.0.1"]);
        let started = Instant::now();
        assert!(run(command, &reporter).is_err());
        assert!(started.elapsed() < Duration::from_secs(10));
    }
}
