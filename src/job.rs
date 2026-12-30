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
    },
    thread::{self, JoinHandle},
};

use anyhow::Result;

use crate::{
    env::Env,
    krkrz,
    load::settle,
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

/// What a running job tells the window.
#[derive(Clone)]
pub enum Event {
    Output(String),
    Finished(Result<String, String>),
}

/// How a running job talks to the outside world.
pub struct Reporter {
    send: Box<dyn Fn(Event) + Send + Sync>,
    cancelled: Arc<AtomicBool>,
}

impl Reporter {
    pub fn new(send: impl Fn(Event) + Send + Sync + 'static) -> Self {
        Self { send: Box::new(send), cancelled: Arc::default() }
    }

    pub fn log(&self, line: String) {
        (self.send)(Event::Output(line));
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

impl Line {
    pub fn success(&self) -> Option<&str> {
        if let Self::Done(text) = self { Some(text) } else { None }
    }

    pub fn failure(&self) -> Option<&str> {
        if let Self::Failed(text) = self { Some(text) } else { None }
    }
}

struct Running {
    job: Job,
    cancelled: Arc<AtomicBool>,
    thread: JoinHandle<()>,
}

impl Running {
    fn start(job: Job, env: Env, reporter: Reporter) -> Self {
        let cancelled = Arc::clone(&reporter.cancelled);
        let work = job.clone();
        let thread = thread::spawn(move || {
            let result = settle(|| work.run(&env, &reporter));
            (reporter.send)(Event::Finished(result));
        });
        Self { job, cancelled, thread }
    }
}

#[derive(Default)]
pub struct Jobs {
    queue: VecDeque<Job>,
    running: Option<Running>,
    log: Vec<Line>,
    /// Where in `log` the results the user has not dismissed begin.
    unseen: usize,
}

impl Jobs {
    pub fn push(&mut self, job: Job) {
        if self.is_idle() {
            self.dismiss();
        }
        if !self.contains(&job) {
            self.queue.push_back(job);
        }
    }

    /// Starts the next job unless one is running.
    pub fn advance(&mut self, env: &Env, send: impl Fn(Event) + Send + Sync + 'static) {
        if self.running.is_none() {
            let next = self.queue.pop_front();
            self.running = next.map(|job| Running::start(job, env.clone(), Reporter::new(send)));
        }
    }

    pub fn receive(&mut self, event: Event) {
        let line = match event {
            Event::Output(text) => Line::Output(text),
            Event::Finished(result) => {
                let title = self.running.take().map_or_else(String::new, |running| running.job.title());
                match result {
                    Ok(message) => Line::Done(format!("{title}：{message}")),
                    Err(error) => Line::Failed(format!("{title}：{error}")),
                }
            }
        };
        self.log.push(line);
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

    pub fn log(&self) -> &[Line] {
        &self.log
    }

    /// Adds a result that did not come from a job.
    pub fn note(&mut self, line: Line) {
        if self.is_idle() {
            self.dismiss();
        }
        self.log.push(line);
    }

    /// Everything logged since the queue was last idle or the user dismissed it.
    pub fn unseen(&self) -> &[Line] {
        self.log.get(self.unseen..).unwrap_or_default()
    }

    pub fn dismiss(&mut self) {
        self.unseen = self.log.len();
    }

    /// Empties the queue and asks the running job to stop.
    pub fn cancel(&mut self) {
        self.queue.clear();
        if let Some(running) = &self.running {
            running.cancelled.store(true, Ordering::Relaxed);
        }
    }
}

/// Cancels and waits, so that no child process outlives the window.
impl Drop for Jobs {
    fn drop(&mut self) {
        self.cancel();
        if let Some(running) = self.running.take() {
            // A panicking job was already caught and reported by `settle`.
            drop(running.thread.join());
        }
    }
}

#[cfg(test)]
mod tests {
    use std::{sync::mpsc, time::Duration};

    use super::*;
    use crate::env::Settings;

    #[test]
    fn jobs_run_in_order_and_a_failure_does_not_stop_the_queue() {
        let directory = tempfile::tempdir().unwrap();
        let env = Env { data: directory.path().to_owned(), settings: Settings::default() };
        let exe = directory.path().join("game.exe");
        let mut jobs = Jobs::default();
        jobs.note(Line::Done("before".into()));
        // Unpatching first fails because nothing is installed yet.
        for job in [Job::Unpatch(exe.clone()), Job::Patch(exe.clone()), Job::Patch(exe.clone())] {
            jobs.push(job);
        }
        assert_eq!(jobs.queue.len(), 2, "a queued job is not queued twice");
        let (sender, events) = mpsc::channel();
        while !jobs.is_idle() {
            let sender = sender.clone();
            jobs.advance(&env, move |event| sender.send(event).unwrap());
            jobs.receive(events.recv_timeout(Duration::from_secs(10)).unwrap());
        }
        assert!(matches!(jobs.unseen(), [Line::Failed(_), Line::Done(_)]), "only this batch is unseen");
        assert_eq!(jobs.log().len(), 3);
        assert!(directory.path().join("Version.dll").is_file());
    }

    #[test]
    fn dropping_the_queue_waits_for_the_running_job() {
        let directory = tempfile::tempdir().unwrap();
        let env = Env { data: directory.path().to_owned(), settings: Settings::default() };
        let (sender, events) = mpsc::channel();
        let mut jobs = Jobs::default();
        jobs.push(Job::Patch(directory.path().join("game.exe")));
        jobs.advance(&env, move |event| sender.send(event).unwrap());
        drop(jobs);
        assert!(matches!(events.try_recv(), Ok(Event::Finished(Ok(_)))));
    }
}
