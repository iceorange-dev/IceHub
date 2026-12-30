//! Games that are already installed.

use windows_reactor::{Button, ItemsRepeater, KeyedView, StackPanel, View};

use super::{App, Message, Sender, parts, primary};
use crate::{job::Job, load::Load, lua::Entry};

impl App {
    pub(super) fn library_page(&self, send: &Sender) -> View {
        let entries = self.entries();
        let update = entries.iter().map(|entry| Job::AddGame(entry.app)).collect();
        let managed: Vec<_> = entries.iter().filter(|entry| entry.managed).collect();
        let remove = managed.iter().map(|entry| Job::RemoveGame(entry.app)).collect();
        let actions = parts::line(vec![
            primary("全部更新").is_enabled(!entries.is_empty()).on_click(send.message(Message::Push(update))).into(),
            parts::confirmed(
                Button::new().content("刪除全部").is_enabled(!managed.is_empty()),
                &format!("刪除 IceHub 入庫的 {} 項遊戲（自行放入的 Lua 會保留）", managed.len()),
                send,
                Message::Push(remove),
            ),
            Button::new().content("重新整理").on_click(send.message(Message::Refresh)).into(),
            parts::source_picker(self.env.settings.source, send).into(),
        ]);
        let problem = match (&self.library, &self.names) {
            (Err(error), _) => Some(format!("{error:#}")),
            (Ok(_), Load::Failed(error)) => Some(format!("無法取得遊戲名稱：{error}")),
            (Ok(_), Load::Pending(_) | Load::Ready(_)) => None,
        };
        // Only the rows on screen are realized.
        let rows = ItemsRepeater::new().items(entries.iter().map(|entry| self.library_row(entry, send)));
        let mut page = vec![parts::heading(&format!("已入庫 {} 項", entries.len())).into(), actions.into()];
        page.extend(problem.map(|problem| parts::warning(&problem).into()));
        page.push(rows.into());
        StackPanel::new().spacing(16.0).children(page).into()
    }

    fn library_row(&self, entry: &Entry, send: &Sender) -> KeyedView {
        let app = entry.app;
        let game = if let Load::Ready(names) = &self.names { names.get(&app) } else { None };
        let name = game.map_or_else(|| format!("AppID {app}"), |game| game.name.clone());
        let [update, remove] = [Job::AddGame(app), Job::RemoveGame(app)];
        let idle = !self.jobs.contains(&update) && !self.jobs.contains(&remove);
        let controls = parts::line(vec![
            Button::new().content("更新").is_enabled(idle).on_click(send.message(Message::Push(vec![update]))).into(),
            parts::confirmed(
                Button::new().content("刪除").is_enabled(idle),
                &format!("從收藏庫刪除「{name}」"),
                send,
                Message::Push(vec![remove]),
            ),
        ]);
        let origin = if entry.managed { "" } else { " · 自行放入" };
        let detail = parts::caption(&format!("AppID {app}{origin}"));
        let row =
            parts::row(parts::cover(&self.env.data, game, 110.0, 51.0).corner_radius(4.0), &name, detail, controls);
        KeyedView::new(app.to_string(), row.padding(12.0).margin(parts::BELOW))
    }
}
