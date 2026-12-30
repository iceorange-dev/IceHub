//! The output of every job since the window opened, newest first.

use windows_reactor::{ItemsRepeater, KeyedView, StackPanel, TextBlock, TextWrapping, ThemeBrush, View};

use super::{App, parts};
use crate::job::Line;

impl App {
    pub(super) fn log_page(&self) -> View {
        let lines = self.jobs.log();
        let empty = if lines.is_empty() { "還沒有執行過作業" } else { "最新的在最上面" };
        let rows = lines.iter().enumerate().rev().map(|(index, line)| KeyedView::new(index.to_string(), text(line)));
        StackPanel::new()
            .spacing(16.0)
            .children((parts::heading("作業紀錄"), parts::caption(empty), ItemsRepeater::new().items(rows)))
            .into()
    }
}

fn text(line: &Line) -> TextBlock {
    let block = TextBlock::new().text_wrapping(TextWrapping::Wrap).margin(parts::BELOW);
    match line {
        Line::Output(text) => block.text(text).font_family("Consolas").font_size(12.0).opacity(0.65),
        Line::Done(text) => block.text(text),
        Line::Failed(text) => block.text(text).foreground(ThemeBrush::SystemCritical),
    }
}
