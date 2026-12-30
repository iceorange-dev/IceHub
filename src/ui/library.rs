//! Games that are already installed.

use eframe::egui::{Label, RichText, ScrollArea, Ui, Vec2};

use super::{App, Confirm, cover, primary};
use crate::{job::Job, load::Load};

const COVER: Vec2 = Vec2::new(110.0, 51.0);

impl App {
    pub(super) fn library_page(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.heading(format!("已入庫 {} 項", self.library.len()));
            self.source_picker(ui);
            if primary(ui, !self.library.is_empty(), "全部更新").clicked() {
                self.library.iter().for_each(|entry| self.jobs.push(Job::AddGame(entry.app)));
            }
            if ui.button("刪除全部").clicked() {
                let managed = self.library.iter().filter(|entry| entry.managed);
                let jobs: Vec<_> = managed.map(|entry| Job::RemoveGame(entry.app)).collect();
                let question = format!("刪除 IceHub 入庫的 {} 項遊戲？\n自行放入的 Lua 會保留。", jobs.len());
                self.confirm = Some(Confirm { question, jobs });
            }
            if ui.button("重新整理").clicked() {
                self.refresh();
            }
        });
        if let Load::Failed(error) = &self.names {
            ui.weak(format!("無法取得遊戲名稱：{error}"));
        }
        ui.separator();
        ScrollArea::vertical().auto_shrink(false).show_rows(ui, COVER.y, self.library.len(), |ui, visible| {
            for index in visible {
                self.library_row(ui, index);
            }
        });
    }

    fn library_row(&mut self, ui: &mut Ui, index: usize) {
        let Some(entry) = self.library.get(index) else { return };
        let app = entry.app;
        let game = if let Load::Ready(names) = &self.names { names.get(&app) } else { None };
        let name = game.map_or_else(|| format!("AppID {app}"), |game| game.name.clone());
        let busy = [Job::AddGame(app), Job::RemoveGame(app)].iter().any(|job| self.jobs.contains(job));
        ui.horizontal(|ui| {
            cover(ui, game, COVER);
            ui.add_enabled_ui(!busy, |ui| {
                if ui.button("更新").clicked() {
                    self.jobs.push(Job::AddGame(app));
                }
                if ui.button("刪除").clicked() {
                    let question = format!("從收藏庫刪除「{name}」？");
                    self.confirm = Some(Confirm { question, jobs: vec![Job::RemoveGame(app)] });
                }
            });
            ui.weak(app.to_string());
            ui.add(Label::new(RichText::new(name).strong()).truncate());
        });
    }
}
