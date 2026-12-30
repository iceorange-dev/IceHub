//! Everything that changes the user's machine, one job at a time.
//!
//! A single queue makes jobs mutually exclusive by construction, so nothing below
//! this module needs a lock.

use std::{
    collections::VecDeque,
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, Sender},
    },
    thread::{self, JoinHandle},
};

use anyhow::Result;

use crate::{
    env::Env,
    krkrz,
    load::join,
    lua::Library,
    steam::AppId,
    tools::Tool,
    unpack::{self, Request},
};

#[derive(Clone, PartialEq, Eq)]
pub enum Job {
    AddGame(AppId),
    RemoveGame(AppId),
    InstallTool(Tool),
    RemoveTool(Tool),
    Unpack(Request),
    Patch(PathBuf),
    Unpatch(PathBuf),
}

impl Job {
    fn title(&self) -> String {
        match self {
            Self::AddGame(app) => format!("入庫 {app}"),
            Self::RemoveGame(app) => format!("刪除 {app}"),
            Self::InstallTool(tool) => format!("安裝 {}", tool.name()),
            Self::RemoveTool(tool) => format!("移除 {}", tool.name()),
            Self::Unpack(Request { exe, .. }) => format!("脫殼 {}", exe.display()),
            Self::Patch(exe) => format!("部署補丁 {}", exe.display()),
            Self::Unpatch(exe) => format!("移除補丁 {}", exe.display()),
        }
    }

    fn run(&self, env: &Env, reporter: &Reporter) -> Result<String> {
        match self {
            Self::AddGame(app) => {
                let steam = env.steam()?;
                let lines = env.settings.source.fetch(*app, env, reporter)?;
                Library::new(&steam).add(*app, &lines)?;
                Ok("完成；若是更新既有遊戲，重啟 Steam 後生效".into())
            }
            Self::RemoveGame(app) => {
                Library::new(&env.steam()?).remove(*app)?;
                Ok("完成；重啟 Steam 後從收藏庫消失".into())
            }
            Self::InstallTool(tool) => tool.install(env),
            Self::RemoveTool(tool) => tool.uninstall(env),
            Self::Unpack(request) => unpack::unpack(env, request, reporter),
            Self::Patch(exe) => krkrz::deploy(env, exe),
            Self::Unpatch(exe) => krkrz::restore(env, exe),
        }
    }
}

/// How a running job talks to the outside world.
pub struct Reporter {
    lines: Sender<String>,
    cancelled: Arc<AtomicBool>,
}

impl Reporter {
    pub fn new() -> (Self, Receiver<String>) {
        let (lines, receiver) = mpsc::channel();
        (Self { lines, cancelled: Arc::default() }, receiver)
    }

    pub fn log(&self, line: String) {
        // Sending fails only once the window is gone, and then nobody is reading.
        drop(self.lines.send(line));
    }

    pub fn cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Relaxed)
    }

    #[cfg(test)]
    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }
}

pub enum Line {
    Output(String),
    Done(String),
    Failed(String),
}

struct Running {
    job: Job,
    lines: Receiver<String>,
    cancelled: Arc<AtomicBool>,
    thread: JoinHandle<Result<String>>,
}

impl Running {
    fn start(job: Job, env: Env) -> Self {
        let (reporter, lines) = Reporter::new();
        let cancelled = Arc::clone(&reporter.cancelled);
        let work = job.clone();
        let thread = thread::spawn(move || work.run(&env, &reporter));
        Self { job, lines, cancelled, thread }
    }
}

#[derive(Default)]
pub struct Jobs {
    queue: VecDeque<Job>,
    running: Option<Running>,
    pub log: Vec<Line>,
}

impl Jobs {
    pub fn push(&mut self, job: Job) {
        if !self.contains(&job) {
            self.queue.push_back(job);
        }
    }

    pub fn contains(&self, job: &Job) -> bool {
        self.queue.contains(job) || self.running.as_ref().is_some_and(|running| running.job == *job)
    }

    pub fn is_idle(&self) -> bool {
        self.running.is_none() && self.queue.is_empty()
    }

    /// The running job and how many are waiting behind it.
    pub fn progress(&self) -> Option<(String, usize)> {
        self.running.as_ref().map(|running| (running.job.title(), self.queue.len()))
    }

    /// Empties the queue and asks the running job to stop.
    pub fn cancel(&mut self) {
        self.queue.clear();
        if let Some(running) = &self.running {
            running.cancelled.store(true, Ordering::Relaxed);
        }
    }

    /// Cancels and waits, so that no child process outlives the window.
    pub fn shut_down(&mut self) {
        self.cancel();
        if let Some(running) = self.running.take() {
            drop(join(running.thread));
        }
    }

    /// Advances the queue. Returns whether a job finished, meaning the disk changed.
    pub fn poll(&mut self, env: &Env) -> bool {
        let finished = self.running.take_if(|running| running.thread.is_finished());
        if let Some(running) = self.running.as_ref().or(finished.as_ref()) {
            self.log.extend(running.lines.try_iter().map(Line::Output));
        }
        if self.running.is_none() {
            self.running = self.queue.pop_front().map(|job| Running::start(job, env.clone()));
        }
        let Some(Running { job, thread, .. }) = finished else { return false };
        self.log.push(match join(thread) {
            Ok(message) => Line::Done(format!("{}：{message}", job.title())),
            Err(error) => Line::Failed(format!("{}：{error:#}", job.title())),
        });
        true
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use crate::env::Settings;

    #[test]
    fn jobs_run_in_order_and_a_failure_does_not_stop_the_queue() {
        let directory = tempfile::tempdir().unwrap();
        let env = Env { data: directory.path().to_owned(), settings: Settings::default() };
        let exe = directory.path().join("game.exe");
        let mut jobs = Jobs::default();
        // Unpatching first fails because nothing is installed yet.
        for job in [Job::Unpatch(exe.clone()), Job::Patch(exe.clone()), Job::Patch(exe.clone())] {
            jobs.push(job);
        }
        assert_eq!(jobs.queue.len(), 2, "a queued job is not queued twice");
        while !jobs.is_idle() {
            jobs.poll(&env);
            thread::sleep(Duration::from_millis(1));
        }
        assert!(matches!(jobs.log.as_slice(), [Line::Failed(_), Line::Done(_)]));
        assert!(directory.path().join("Version.dll").is_file());
    }
}
