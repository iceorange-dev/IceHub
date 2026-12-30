//! Searching the store and adding games.

use eframe::egui::{Align, Frame, Key, Label, Layout, RichText, ScrollArea, TextEdit, Ui, Vec2};

use super::{App, cover, primary, status_text};
use crate::{
    job::Job,
    load::Load,
    steam::{self, AppId, Game},
};

const CARD_WIDTH: f32 = 280.0;
/// Steam's header images are 460×215.
const COVER: Vec2 = Vec2::new(CARD_WIDTH, CARD_WIDTH * 215.0 / 460.0);

impl App {
    pub(super) fn home_page(&mut self, ui: &mut Ui) {
        self.steam_summary(ui);
        ui.horizontal(|ui| {
            self.source_picker(ui);
            let hint = "輸入遊戲名稱或 AppID，留空顯示熱門遊戲";
            let input = ui
                .add(TextEdit::singleline(&mut self.query).hint_text(hint).desired_width(ui.available_width() - 80.0));
            let entered = input.lost_focus() && ui.input(|input| input.key_pressed(Key::Enter));
            if ui.button("搜尋").clicked() || entered {
                self.search(ui);
            }
        });
        ui.separator();
        match &self.catalog {
            Load::Pending(_) => {
                ui.spinner();
            }
            Load::Failed(error) => {
                ui.label(format!("載入失敗：{error}"));
            }
            Load::Ready(games) if games.is_empty() => {
                ui.label("找不到遊戲");
            }
            Load::Ready(_) => self.results(ui),
        }
    }

    fn results(&mut self, ui: &mut Ui) {
        let Load::Ready(games) = &self.catalog else { return };
        let mut added = None;
        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                for game in games.iter().filter(|game| card(ui, game, self.availability(game.id))) {
                    added = Some(game.id);
                }
            });
        });
        if let Some(app) = added {
            self.jobs.push(Job::AddGame(app));
        }
    }

    /// The label of the add button, or the reason it is disabled.
    fn availability(&self, app: AppId) -> Result<&'static str, &'static str> {
        if self.jobs.contains(&Job::AddGame(app)) {
            return Err("入庫中…");
        }
        let installed = self.library.iter().any(|entry| entry.app == app);
        if installed { Err("已入庫") } else { Ok("入庫") }
    }

    fn steam_summary(&self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            match self.env.steam() {
                Ok(steam) => ui.label(format!("Steam：{}", steam.display())),
                Err(error) => ui.label(format!("{error:#}")),
            };
            let [ost, _] = &self.tools;
            ui.label("OpenSteamTool：");
            ui.label(status_text(&ost.status));
        });
    }

    fn search(&mut self, ui: &Ui) {
        // Covers of the previous results would otherwise stay in memory forever.
        ui.ctx().forget_all_images();
        let query = self.query.trim().to_owned();
        self.catalog = Load::start(move || if query.is_empty() { steam::featured() } else { steam::search(&query) });
    }
}

/// Draws a game and returns whether its button was clicked.
fn card(ui: &mut Ui, game: &Game, action: Result<&str, &str>) -> bool {
    let contents = |ui: &mut Ui| {
        cover(ui, Some(game), COVER);
        ui.add(Label::new(RichText::new(&game.name).strong()).truncate());
        let label = action.unwrap_or_else(|reason| reason);
        let button = ui.horizontal(|ui| {
            ui.weak(game.id.to_string());
            primary(ui, action.is_ok(), label)
        });
        button.inner.clicked()
    };
    let frame = Frame::group(ui.style());
    let size = COVER + Vec2::new(0.0, 64.0) + frame.total_margin().sum();
    ui.allocate_ui_with_layout(size, Layout::top_down(Align::Min), |ui| frame.show(ui, contents).inner).inner
}
