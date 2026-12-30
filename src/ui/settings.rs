//! Settings and about.

use std::rc::Rc;

use windows_reactor::{Button, PasswordBox, StackPanel, TextBox, View};

use super::{App, Message, Sender, TITLE, parts, primary};

const FIELD: f64 = 320.0;

impl App {
    pub(super) fn settings_page(&self, send: &Sender) -> View {
        let settings = &self.env.settings;
        let directory = TextBox::new()
            .width(FIELD)
            .text(&settings.steam_dir)
            .placeholder_text("留空自動偵測")
            .on_text_changed(send.callback(|text: Rc<str>| Message::SteamDir(text.to_string())));
        let browse = Button::new().content("瀏覽…").on_click(send.message(Message::PickSteam));
        let key = PasswordBox::new()
            .width(FIELD)
            .password(&settings.ryuu_key)
            .on_password_changed(send.callback(|text: Rc<str>| Message::RyuuKey(text.to_string())));
        let get_key = parts::link("取得 Key", "https://generator.ryuu.lol/api");
        let terms =
            "由 IceOrange 製作。本軟體為免費軟體，僅供個人學習與研究用途；禁止任何形式之販售、收費散布或商業利用。";
        let inspiration = parts::link("Inspired by FluentInstall", "https://github.com/zhouchentao666/Fluent-Install");
        StackPanel::new()
            .spacing(8.0)
            .children((
                parts::heading("設定").margin(parts::BELOW),
                parts::row(
                    parts::glyph("\u{E8B7}"),
                    "Steam 路徑",
                    parts::caption("steam.exe 所在的資料夾"),
                    parts::line(vec![directory.into(), browse.into()]),
                ),
                parts::row(
                    parts::glyph("\u{E8D7}"),
                    "Ryuu Auth Key",
                    parts::caption("由 Windows 加密後儲存"),
                    parts::line(vec![get_key, key.into()]),
                ),
                primary("儲存設定").margin(parts::BELOW).on_click(send.message(Message::Save)),
                parts::row(parts::glyph("\u{E946}"), TITLE, parts::caption(terms), inspiration),
            ))
            .into()
    }
}
