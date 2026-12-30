//! The few building blocks every page is made of.

use std::path::Path;

use anyhow::Result;
use windows_reactor::{
    Border, Button, ComboBox, FontIcon, FontWeight, Grid, GridLength, HyperlinkButton, Key, Menu, MenuExt, MenuItem,
    Orientation, StackPanel, TextBlock, TextTrimming, TextWrapping, ThemeBrush, Thickness, VerticalAlignment, View,
};

use super::{
    Message, Sender,
    cover::{self, Cover},
};
use crate::{covers, deploy::Status, sources::Source, steam::Game};

pub fn heading(text: &str) -> TextBlock {
    TextBlock::new().text(text).font_size(28.0).font_weight(FontWeight::SEMI_BOLD)
}

pub fn strong(text: &str) -> TextBlock {
    TextBlock::new().text(text).font_weight(FontWeight::SEMI_BOLD).text_trimming(TextTrimming::CharacterEllipsis)
}

/// Small, muted text.
pub fn caption(text: &str) -> TextBlock {
    TextBlock::new().text(text).font_size(12.0).opacity(0.65).text_wrapping(TextWrapping::Wrap)
}

/// Small text about something that needs attention.
pub fn warning(text: &str) -> TextBlock {
    caption(text).opacity(1.0).foreground(ThemeBrush::SystemCritical)
}

pub fn glyph(code: &str) -> FontIcon {
    FontIcon::new().glyph(code).font_size(20.0)
}

pub fn card(content: impl Into<View>) -> Border {
    Border::new()
        .background(ThemeBrush::CardBackground)
        .border_brush(ThemeBrush::CardStroke)
        .border_thickness(1.0)
        .corner_radius(8.0)
        .content(content)
}

/// Controls side by side.
pub fn line(controls: Vec<View>) -> StackPanel {
    StackPanel::new().orientation(Orientation::Horizontal).spacing(8.0).children(controls)
}

/// A card laid out like Windows' own settings: icon, title over detail, controls on the right.
pub fn row(icon: impl Into<View>, title: &str, detail: impl Into<View>, controls: impl Into<View>) -> Border {
    let center = VerticalAlignment::Center;
    let text = StackPanel::new().children((strong(title), detail.into()));
    let columns = [GridLength::Auto, GridLength::STAR, GridLength::Auto];
    card(Grid::new().columns(columns).column_spacing(16.0).children((
        Border::new().vertical_alignment(center).content(icon),
        text.grid_column(1).vertical_alignment(center),
        Border::new().grid_column(2).vertical_alignment(center).content(controls),
    )))
    .padding(16.0)
}

/// A game's store image, or an empty frame while there is none.
pub fn cover(data: &Path, game: Option<&Game>, width: f64, height: f64) -> Border {
    let frame = Border::new().background(ThemeBrush::CardStroke).width(width).height(height);
    let Some(url) = game.and_then(|game| game.cover.clone()) else { return frame };
    let file = covers::file(data, &url);
    frame.content(View::component::<Cover>(cover::Source { url, file }))
}

pub fn link(label: &str, url: &str) -> View {
    let button = HyperlinkButton::new().content(label).navigate_uri(url);
    // Only a malformed address is refused, and then the label is still worth showing.
    button.map_or_else(|_| caption(label).into(), View::from)
}

/// A button that acts only once its consequence, shown in a menu, is clicked as well.
pub fn confirmed(button: Button, consequence: &str, send: &Sender, message: Message) -> View {
    let items = [MenuItem::item("confirm", consequence)];
    button.menu(Menu::new(items, send.callback(move |_: Key| message.clone())))
}

pub fn source_picker(current: Source, send: &Sender) -> ComboBox {
    let index = Source::ALL.iter().position(|source| *source == current);
    ComboBox::new()
        .width(210.0)
        .items_source(Source::ALL.map(Source::label))
        .selected_index(index)
        .on_selection_changed(send.callback(move |index| Message::Source(pick(Source::ALL, index, current))))
}

/// The option at `index`, or `current` when a control reports no selection.
pub fn pick<T: Copy, const N: usize>(options: [T; N], index: Option<usize>, current: T) -> T {
    index.and_then(|index| options.get(index).copied()).unwrap_or(current)
}

/// Describes what is on disk, coloured by whether it needs attention.
pub fn status(status: &Result<Status>) -> TextBlock {
    match status {
        Ok(Status::Absent) => caption("未安裝"),
        Ok(Status::Foreign) => caption("已存在（不是由 IceHub 安裝）"),
        Ok(Status::Installed(version)) => caption(&format!("已安裝 {version}")),
        Ok(Status::Modified(files)) => warning(&format!("檔案已變更：{}", files.join("、"))),
        Err(error) => warning(&format!("{error:#}")),
    }
}

pub const BELOW: Thickness = Thickness::new(0.0, 0.0, 0.0, 8.0);
