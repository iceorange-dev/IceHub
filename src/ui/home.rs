//! Searching the store and adding games.

use std::rc::Rc;

use windows_reactor::{
    Border, Button, ButtonStyle, CornerRadius, Grid, GridLength, InfoBar, InfoBarSeverity, KeyEventInfo, KeyedView,
    Orientation, ProgressRing, RoutedCallback, StackPanel, TextBox, Thickness, TooltipExt, VariableSizedWrapGrid,
    VerticalAlignment, View, VirtualKey,
};

use super::{App, Message, Sender, parts, primary};
use crate::{
    job::Job,
    load::Load,
    steam::{AppId, Game},
};

const CARD_WIDTH: f64 = 280.0;
/// Steam's header images are 460×215.
const COVER_HEIGHT: f64 = 131.0;
const CARD_HEIGHT: f64 = COVER_HEIGHT + 82.0;
const GAP: f64 = 12.0;

impl App {
    pub(super) fn home_page(&self, send: &Sender) -> View {
        let sender = send.clone();
        // The text box keeps Enter to itself, so it has to be caught on the way in.
        let enter = RoutedCallback::new(move |pressed: KeyEventInfo| {
            pressed.key == VirtualKey::ENTER && sender.send(Message::Search)
        });
        let hint = "輸入遊戲名稱或 AppID，留空顯示熱門遊戲";
        let columns = [GridLength::STAR, GridLength::Auto, GridLength::Auto];
        let results: View = match &self.catalog {
            Load::Pending(_) => ProgressRing::new().is_active(true).width(40.0).height(40.0).margin(60.0).into(),
            Load::Failed(error) => {
                let bar = InfoBar::new().is_open(true).is_closable(false).severity(InfoBarSeverity::Error);
                bar.title("載入失敗").message(error).into()
            }
            Load::Ready(games) if games.is_empty() => parts::caption("找不到遊戲").into(),
            Load::Ready(games) => VariableSizedWrapGrid::new()
                .orientation(Orientation::Horizontal)
                .item_width(CARD_WIDTH + GAP)
                .item_height(CARD_HEIGHT + GAP)
                .keyed_children(games.iter().map(|game| self.game_card(game, send)))
                .into(),
        };
        StackPanel::new()
            .spacing(16.0)
            .children((
                self.steam_summary(send),
                Grid::new().columns(columns).column_spacing(8.0).children((
                    Border::new().on_preview_key_down(enter).content(
                        TextBox::new()
                            .text(&self.query)
                            .placeholder_text(hint)
                            .on_text_changed(send.callback(|text: Rc<str>| Message::Query(text.to_string()))),
                    ),
                    parts::source_picker(self.env.settings.source, send).grid_column(1),
                    primary("搜尋").grid_column(2).on_click(send.message(Message::Search)),
                )),
                results,
            ))
            .into()
    }

    fn steam_summary(&self, send: &Sender) -> Border {
        let refresh =
            Button::new().style(ButtonStyle::Subtle).content("重新檢測").on_click(send.message(Message::Refresh));
        let [ost, ..] = &self.tools;
        match self.env.steam() {
            Ok(steam) => {
                let status =
                    parts::line(vec![parts::caption("OpenSteamTool").into(), parts::status(&ost.status).into()]);
                parts::row(parts::glyph("\u{E73E}"), &format!("Steam：{}", steam.display()), status, refresh)
            }
            Err(error) => {
                let detail = parts::warning(&format!("{error:#}"));
                parts::row(parts::glyph("\u{E7BA}"), "找不到 Steam", detail, refresh)
            }
        }
    }

    /// The label of the add button, or the reason it is disabled.
    fn availability(&self, app: AppId) -> Result<&'static str, &'static str> {
        if self.jobs.contains(&Job::AddGame(app)) {
            return Err("入庫中…");
        }
        let installed = self.entries().iter().any(|entry| entry.app == app);
        if installed { Err("已入庫") } else { Ok("入庫") }
    }

    fn game_card(&self, game: &Game, send: &Sender) -> KeyedView {
        let action = self.availability(game.id);
        let add = primary(action.unwrap_or_else(|reason| reason))
            .is_enabled(action.is_ok())
            .on_click(send.message(Message::Push(vec![Job::AddGame(game.id)])));
        let id = parts::caption(&format!("AppID {}", game.id)).vertical_alignment(VerticalAlignment::Center);
        let info = StackPanel::new().margin(Thickness::xy(12.0, 8.0)).spacing(4.0).children((
            parts::strong(&game.name).tooltip(&game.name),
            Grid::new().columns([GridLength::STAR, GridLength::Auto]).children((id, add.grid_column(1))),
        ));
        let cover = parts::cover(&self.env.data, Some(game), CARD_WIDTH, COVER_HEIGHT);
        let card =
            parts::card(StackPanel::new().children((cover.corner_radius(CornerRadius::new(8.0, 8.0, 0.0, 0.0)), info)));
        let gap = Thickness::new(0.0, 0.0, GAP, GAP);
        KeyedView::new(game.id.to_string(), card.width(CARD_WIDTH).height(CARD_HEIGHT).margin(gap))
    }
}
