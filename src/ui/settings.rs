//! Settings and about.

use eframe::egui::{Grid, TextEdit, Ui};
use rfd::FileDialog;

use super::{App, primary};

const FIELD: [f32; 2] = [420.0, 28.0];

impl App {
    pub(super) fn settings_page(&mut self, ui: &mut Ui) {
        ui.heading("設定");
        Grid::new("settings").num_columns(3).spacing([12.0, 12.0]).show(ui, |ui| {
            let settings = &mut self.env.settings;
            ui.label("Steam 路徑");
            ui.add_sized(FIELD, TextEdit::singleline(&mut settings.steam_dir).hint_text("留空自動偵測"));
            if ui.button("瀏覽…").clicked()
                && let Some(directory) = FileDialog::new().pick_folder()
            {
                settings.steam_dir = directory.display().to_string();
            }
            ui.end_row();

            ui.label("Ryuu Auth Key");
            ui.add_sized(FIELD, TextEdit::singleline(&mut settings.ryuu_key).password(true));
            ui.hyperlink_to("取得 Key", "https://generator.ryuu.lol/api");
            ui.end_row();
        });
        if primary(ui, true, "儲存設定").clicked() {
            self.save_settings();
        }

        ui.separator();
        ui.strong(concat!("IceHub v", env!("CARGO_PKG_VERSION")));
        ui.label("由 IceOrange 製作");
        ui.weak("本軟體為免費軟體，僅供個人學習與研究用途；禁止任何形式之販售、收費散布或商業利用。");
        ui.hyperlink_to("Inspired by FluentInstall", "https://github.com/zhouchentao666/Fluent-Install");
    }
}
