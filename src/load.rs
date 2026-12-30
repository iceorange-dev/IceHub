//! A value being computed on a background thread.

use std::panic::{self, AssertUnwindSafe};

use anyhow::{Result, anyhow};
use windows_reactor::{Component, ComponentContext, ComponentTask};

pub enum Load<T> {
    Pending(#[expect(dead_code, reason = "held so that replacing the load cancels it")] Task),
    Ready(T),
    Failed(String),
}

/// Dropping it cancels the task, so a stale result has nowhere to arrive.
pub struct Task(ComponentTask);

impl Drop for Task {
    fn drop(&mut self) {
        self.0.cancel();
    }
}

impl<T: Send + 'static> Load<T> {
    /// Runs `work` and hands its result to the component as the message `arrived` makes of it.
    pub fn start<C: Component<Message: Send>>(
        context: &ComponentContext<C>,
        arrived: impl FnOnce(Result<T, String>) -> C::Message + Send + 'static,
        work: impl FnOnce() -> Result<T> + Send + 'static,
    ) -> Self {
        Self::Pending(Task(context.spawn_background(move |_| arrived(settle(work)))))
    }
}

impl<T> From<Result<T, String>> for Load<T> {
    fn from(result: Result<T, String>) -> Self {
        result.map_or_else(Self::Failed, Self::Ready)
    }
}

/// Runs work that has nobody to unwind to, turning errors and panics into text for the user.
pub fn settle<T>(work: impl FnOnce() -> Result<T>) -> Result<T, String> {
    panic::catch_unwind(AssertUnwindSafe(work))
        .unwrap_or_else(|_| Err(anyhow!("背景工作異常終止，詳見 logs\\panic.log")))
        .map_err(|error| format!("{error:#}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_panic_becomes_an_ordinary_failure() {
        assert_eq!(settle(|| Ok(1)), Ok(1));
        assert_eq!(settle(|| Err::<(), _>(anyhow!("inner").context("outer"))), Err("outer: inner".into()));
        assert!(settle::<()>(|| panic!("boom")).is_err());
    }
}
