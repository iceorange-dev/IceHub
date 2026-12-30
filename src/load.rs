//! A value being computed on a background thread.

use std::{
    mem,
    thread::{self, JoinHandle},
};

use anyhow::{Result, anyhow};

/// Replacing a pending load drops its handle, so a stale result has nowhere to arrive.
pub enum Load<T> {
    Pending(JoinHandle<Result<T>>),
    Ready(T),
    Failed(String),
}

impl<T: Send + 'static> Load<T> {
    pub fn start(work: impl FnOnce() -> Result<T> + Send + 'static) -> Self {
        Self::Pending(thread::spawn(work))
    }

    /// Collects the result if it has arrived. Returns whether it is still pending.
    pub fn poll(&mut self) -> bool {
        *self = match mem::replace(self, Self::Failed(String::new())) {
            Self::Pending(thread) if thread.is_finished() => match join(thread) {
                Ok(value) => Self::Ready(value),
                Err(error) => Self::Failed(format!("{error:#}")),
            },
            unchanged @ (Self::Pending(_) | Self::Ready(_) | Self::Failed(_)) => unchanged,
        };
        matches!(self, Self::Pending(_))
    }
}

/// Joins a worker, turning a panic into an ordinary error.
pub fn join<T>(thread: JoinHandle<Result<T>>) -> Result<T> {
    thread.join().unwrap_or_else(|_| Err(anyhow!("背景工作異常終止，詳見 logs\\panic.log")))
}
