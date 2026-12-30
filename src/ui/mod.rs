//! The window. State lives in [`App`]; each page is one `impl App` block in its own file.

mod games;
mod home;
mod library;
mod settings;
mod tools;

use std::{collections::HashMap, path::PathBuf, sync::Arc, time::Duration};

use anyhow::Result;
use eframe::{
    Frame, egui,
    egui::{
        Button, Color32, Context, FontData, FontFamily, Id, Image, Modal, Panel, Response, RichText, ScrollArea, Sense,
        Ui, Vec2,
    },
    epaint::text::{FontInsert, FontPriority, InsertFontFamily},
};

use crate::{
    deploy::Status,
    env::{Env, Settings},
    job::{Job, Jobs, Line},
    krkrz::Target,
    load::Load,
    lua::{Entry, Library},
    net,
    sources::Source,
    steam::{self, AppId, Game},
    tools::{Release, Tool},
    unpack::{FLAGS, Output},
};

const ACCENT: Color32 = Color32::from_rgb(0xff, 0x8c, 0x00);
const GREEN: Color32 = Color32::from_rgb(0x3f, 0xa3, 0x4d);
const RED: Color32 = Color32::from_rgb(0xd9, 0x4b, 0x4b);

#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    Home,
    Library,
    Tools,
    Games,
    Settings,
}

impl Page {
    const ALL: [(Self, &'static str); 5] = [
        (Self::Home, "首頁"),
        (Self::Library, "已入庫"),
        (Self::Tools, "工具"),
        (Self::Games, "脫殼與補丁"),
        (Self::Settings, "設定"),
    ];
}

struct ToolState {
    tool: Tool,
    status: Result<Status>,
    latest: Load<Release>,
}

/// Destructive jobs waiting for the user to agree.
struct Confirm {
    question: String,
    jobs: Vec<Job>,
}

pub struct App {
    env: Env,
    page: Page,
    jobs: Jobs,
    confirm: Option<Confirm>,
    query: String,
    catalog: Load<Vec<Game>>,
    library: Vec<Entry>,
    names: Load<HashMap<AppId, Game>>,
    tools: [ToolState; 2],
    targets: Vec<Target>,
    flags: [bool; FLAGS.len()],
    output: Output,
}

impl App {
    pub fn new(context: &Context, data: PathBuf) -> Self {
        egui_extras::install_image_loaders(context);
        context.add_bytes_loader(Arc::new(net::Images::default()));
        prefer_traditional_chinese_glyphs(context);
        context.all_styles_mut(|style| {
            style.spacing.item_spacing = Vec2::splat(8.0);
            style.spacing.button_padding = Vec2::new(12.0, 6.0);
            style.visuals.selection.bg_fill = ACCENT;
            style.visuals.selection.stroke.color = Color32::BLACK;
            style.visuals.hyperlink_color = ACCENT;
        });

        let mut env = Env { data, settings: Settings::default() };
        let mut jobs = Jobs::default();
        if let Err(error) = env.load() {
            jobs.log.push(Line::Failed(format!("讀取設定：{error:#}")));
        }
        let tools = Tool::ALL.map(|tool| ToolState {
            tool,
            status: Ok(Status::Absent),
            latest: Load::start(move || tool.latest()),
        });
        let mut app = Self {
            env,
            page: Page::Home,
            jobs,
            confirm: None,
            query: String::new(),
            catalog: Load::start(steam::featured),
            library: Vec::new(),
            names: Load::Ready(HashMap::new()),
            tools,
            targets: Vec::new(),
            flags: FLAGS.map(|flag| flag.1),
            output: Output::KeepBeside,
        };
        app.refresh();
        app
    }

    /// Re-reads everything on disk that a job or a settings change may have altered.
    fn refresh(&mut self) {
        let library = self.env.steam().and_then(|steam| Library::new(&steam).list(&self.env.data));
        self.library = library.unwrap_or_else(|error| {
            self.jobs.log.push(Line::Failed(format!("讀取已入庫遊戲：{error:#}")));
            Vec::new()
        });
        let ids: Vec<_> = self.library.iter().map(|entry| entry.app).collect();
        let known = matches!(&self.names, Load::Ready(names) if ids.iter().all(|id| names.contains_key(id)));
        if !known {
            self.names =
                Load::start(move || Ok(steam::describe(&ids)?.into_iter().map(|game| (game.id, game)).collect()));
        }
        for state in &mut self.tools {
            state.status = state.tool.status(&self.env);
        }
        for target in &mut self.targets {
            *target = Target::inspect(&self.env, target.exe.clone());
        }
    }

    fn save_settings(&mut self) {
        self.jobs.log.push(match self.env.save() {
            Ok(()) => Line::Done("設定已儲存".into()),
            Err(error) => Line::Failed(format!("儲存設定：{error:#}")),
        });
        self.refresh();
    }

    /// Collects finished background work. Returns whether any is still running.
    fn poll(&mut self) -> bool {
        if self.jobs.poll(&self.env) {
            self.refresh();
        }
        let loading = [self.catalog.poll(), self.names.poll()].contains(&true);
        let checking = self.tools.each_mut().map(|state| state.latest.poll()).contains(&true);
        loading || checking || !self.jobs.is_idle()
    }

    fn navigation(&mut self, ui: &mut Ui) {
        ui.add_space(12.0);
        ui.vertical_centered_justified(|ui| {
            ui.heading("IceHub");
            ui.add_space(12.0);
            for (page, label) in Page::ALL {
                ui.selectable_value(&mut self.page, page, label);
            }
        });
    }

    /// The running job and the output of every job so far.
    fn activity(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| match self.jobs.progress() {
            Some((title, waiting)) => {
                ui.spinner();
                ui.strong(title);
                ui.weak(format!("另有 {waiting} 項等待"));
                if ui.button("取消").clicked() {
                    self.jobs.cancel();
                }
            }
            None => {
                ui.weak("沒有進行中的作業");
            }
        });
        ScrollArea::vertical().auto_shrink(false).stick_to_bottom(true).show(ui, |ui| {
            for line in &self.jobs.log {
                match line {
                    Line::Output(text) => ui.monospace(text),
                    Line::Done(text) => ui.colored_label(GREEN, text),
                    Line::Failed(text) => ui.colored_label(RED, text),
                };
            }
        });
    }

    fn confirmation(&mut self, context: &Context) {
        let Some(confirm) = self.confirm.take() else { return };
        let mut answer = None;
        let modal = Modal::new(Id::unique("confirm")).show(context, |ui| {
            ui.set_max_width(420.0);
            ui.label(&confirm.question);
            ui.horizontal(|ui| {
                answer = ui.button("確定").clicked().then_some(true);
                answer = ui.button("取消").clicked().then_some(false).or(answer);
            });
        });
        match answer {
            Some(true) => confirm.jobs.into_iter().for_each(|job| self.jobs.push(job)),
            None if !modal.should_close() => self.confirm = Some(confirm),
            Some(false) | None => {}
        }
    }

    /// Switches where games are installed from; the choice is remembered.
    fn source_picker(&mut self, ui: &mut Ui) {
        let before = self.env.settings.source;
        egui::ComboBox::from_id_salt("source").selected_text(before.label()).width(190.0).show_ui(ui, |ui| {
            for source in Source::ALL {
                ui.selectable_value(&mut self.env.settings.source, source, source.label());
            }
        });
        if self.env.settings.source != before {
            self.save_settings();
        }
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut Ui, _: &mut Frame) {
        self.accept_dropped_files(ui);
        if self.poll() {
            ui.ctx().request_repaint_after(Duration::from_millis(50));
        }
        Panel::left("navigation").exact_size(150.0).resizable(false).show(ui, |ui| self.navigation(ui));
        Panel::bottom("activity").default_size(130.0).resizable(true).show(ui, |ui| self.activity(ui));
        egui::CentralPanel::default().show(ui, |ui| match self.page {
            Page::Home => self.home_page(ui),
            Page::Library => self.library_page(ui),
            Page::Tools => self.tools_page(ui),
            Page::Games => self.games_page(ui),
            Page::Settings => self.settings_page(ui),
        });
        self.confirmation(ui.ctx());
    }

    fn on_exit(&mut self, _: Option<&eframe::glow::Context>) {
        self.jobs.shut_down();
    }
}

/// Left to itself, font fallback mixes Japanese and Simplified shapes into the text.
fn prefer_traditional_chinese_glyphs(context: &Context) {
    let families = [(FontFamily::Proportional, FontPriority::Highest), (FontFamily::Monospace, FontPriority::Lowest)];
    if let Ok(jhenghei) = std::fs::read(r"C:\Windows\Fonts\msjh.ttc") {
        let families = families.map(|(family, priority)| InsertFontFamily { family, priority });
        context.add_font(FontInsert::new("Microsoft JhengHei", FontData::from_owned(jhenghei), families.into()));
    }
}

/// The one button on a page the user most likely wants.
fn primary(ui: &mut Ui, enabled: bool, label: &str) -> Response {
    let button = Button::new(RichText::new(label).color(Color32::BLACK)).fill(ACCENT);
    ui.add_enabled(enabled, button)
}

fn cover(ui: &mut Ui, game: Option<&Game>, size: Vec2) {
    if let Some(url) = game.and_then(|game| game.cover.as_deref()) {
        ui.add(Image::from_uri(url).maintain_aspect_ratio(false).fit_to_exact_size(size).corner_radius(6));
    } else {
        let (area, _) = ui.allocate_exact_size(size, Sense::hover());
        ui.painter().rect_filled(area, 6, ui.visuals().faint_bg_color);
    }
}

/// Describes what is on disk, coloured by whether it needs attention.
fn status_text(status: &Result<Status>) -> RichText {
    match status {
        Ok(Status::Absent) => RichText::new("未安裝").weak(),
        Ok(Status::Foreign) => RichText::new("已存在（不是由 IceHub 安裝）"),
        Ok(Status::Installed(version)) => RichText::new(format!("已安裝 {version}")).color(GREEN),
        Ok(Status::Modified(files)) => RichText::new(format!("檔案已變更：{}", files.join("、"))).color(RED),
        Err(error) => RichText::new(format!("{error:#}")).color(RED),
    }
}
