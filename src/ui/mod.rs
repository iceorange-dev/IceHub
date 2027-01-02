//! The window. [`App`] is the state, [`Message`] is every way it can change, and each page is a
//! function from state to view in its own file.

mod cover;
mod games;
mod home;
mod library;
mod log;
mod parts;
mod settings;
mod tools;

use std::{collections::HashMap, path::PathBuf, rc::Rc};

use anyhow::Result;
use windows_pickers::{FolderPicker, OpenFilePicker};
use windows_reactor::{
    Border, Button, ButtonStyle, Component, ComponentContext, DragDropAction, DragDropOperation, DragDropPolicy,
    DroppedData, EncodedImage, Grid, GridLength, Icon, InfoBar, InfoBarSeverity, KeyedView, LocalSender,
    NavigationView, NavigationViewBackButtonVisible, NavigationViewItem, NavigationViewPaneDisplayMode, ProgressRing,
    ScrollViewer, SystemBackdrop, Thickness, TitleBar, View, ViewContext, WindowConstraints, WindowVisuals, keyed,
};

use crate::{
    covers,
    deploy::Status,
    env::{Env, Settings},
    files,
    job::{Event, Job, Jobs, Line},
    krkrz::Target,
    load::Load,
    lua::{Entry, Library},
    sources::Source,
    steam::{self, AppId, Game},
    tools::{Release, Tool},
    unpack::{FLAGS, Output},
};

const TITLE: &str = concat!("IceHub v", env!("CARGO_PKG_VERSION"));
const ICON: &[u8] = include_bytes!("../../assets/icon.ico");

type Sender = LocalSender<Message>;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Page {
    Home,
    Library,
    Tools,
    Games,
    Log,
    Settings,
}

impl Page {
    const MENU: [Self; 4] = [Self::Home, Self::Library, Self::Tools, Self::Games];
    const FOOTER: [Self; 2] = [Self::Log, Self::Settings];

    const fn label(self) -> &'static str {
        match self {
            Self::Home => "首頁",
            Self::Library => "已入庫",
            Self::Tools => "工具",
            Self::Games => "脫殼與補丁",
            Self::Log => "作業紀錄",
            Self::Settings => "設定",
        }
    }

    /// A character of Windows' Segoe Fluent Icons font.
    const fn glyph(self) -> &'static str {
        match self {
            Self::Home => "\u{E80F}",
            Self::Library => "\u{E7FC}",
            Self::Tools => "\u{E90F}",
            Self::Games => "\u{E74C}",
            Self::Log => "\u{E81C}",
            Self::Settings => "\u{E713}",
        }
    }
}

#[derive(Clone)]
pub enum Message {
    Open(Page),
    ToggleSidebar,
    Refresh,
    Query(String),
    Search,
    Catalog(Result<Vec<Game>, String>),
    Names(Result<HashMap<AppId, Game>, String>),
    CheckRelease(Tool),
    Latest(Tool, Result<Release, String>),
    Push(Vec<Job>),
    Cancel,
    Job(Event),
    Dismiss,
    PickTargets,
    AddTargets(Vec<PathBuf>),
    RemoveTarget(PathBuf),
    Reveal(PathBuf),
    /// A Steamless switch, by its argument.
    Flag(&'static str, bool),
    Output(Output),
    Source(Source),
    PickSteam,
    SteamDir(String),
    RyuuKey(String),
    Save,
    Failed(String),
}

struct ToolState {
    tool: Tool,
    status: Result<Status>,
    latest: Load<Release>,
}

impl ToolState {
    fn new(tool: Tool, context: &ComponentContext<App>) -> Self {
        Self { tool, status: Ok(Status::Absent), latest: latest(tool, context) }
    }
}

pub struct App {
    /// Windows only takes a window's icon from a file.
    icon: Option<Rc<str>>,
    env: Env,
    page: Page,
    jobs: Jobs,
    query: String,
    catalog: Load<Vec<Game>>,
    library: Result<Vec<Entry>>,
    names: Load<HashMap<AppId, Game>>,
    tools: [ToolState; Tool::ALL.len()],
    targets: Vec<Target>,
    flags: [bool; FLAGS.len()],
    output: Output,
}

impl Component for App {
    /// The data directory.
    type Input = PathBuf;
    type Message = Message;

    fn create(data: &PathBuf, context: &ComponentContext<Self>) -> Self {
        let mut env = Env { data: data.clone(), settings: Settings::default() };
        let mut jobs = Jobs::default();
        if let Err(error) = env.load() {
            jobs.note(Line::Failed(format!("讀取設定：{error:#}")));
        }
        if let Err(error) = covers::prune(data) {
            jobs.note(Line::Failed(format!("清理封面快取：{error:#}")));
        }
        let icon = data.join("icon.ico");
        let mut app = Self {
            icon: files::write(&icon, ICON).ok().map(|()| icon.display().to_string().into()),
            env,
            page: Page::Home,
            jobs,
            query: String::new(),
            catalog: Load::start(context, Message::Catalog, steam::featured),
            library: Ok(Vec::new()),
            names: Load::Ready(HashMap::new()),
            tools: Tool::ALL.map(|tool| ToolState::new(tool, context)),
            targets: Vec::new(),
            flags: FLAGS.map(|flag| flag.1),
            output: Output::KeepBeside,
        };
        app.refresh(context);
        app
    }

    fn update(&mut self, message: Message, context: &ComponentContext<Self>) {
        match message {
            Message::Open(page) => self.page = page,
            Message::ToggleSidebar => self.toggle_sidebar(),
            Message::Refresh => self.refresh(context),
            Message::Query(query) => self.query = query,
            Message::Search => self.search(context),
            Message::Catalog(games) => self.catalog = games.into(),
            Message::Names(names) => self.names = names.into(),
            Message::CheckRelease(tool) => self.set_latest(tool, latest(tool, context)),
            Message::Latest(tool, release) => self.set_latest(tool, release.into()),
            Message::Push(jobs) => jobs.into_iter().for_each(|job| self.jobs.push(job)),
            Message::Cancel => self.jobs.cancel(),
            Message::Job(event) => self.receive(event, context),
            Message::Dismiss => self.jobs.dismiss(),
            Message::PickTargets => self.pick_targets(context),
            Message::AddTargets(paths) => self.add_targets(paths),
            Message::RemoveTarget(exe) => self.targets.retain(|target| target.exe != exe),
            Message::Reveal(exe) => self.reveal(&exe),
            Message::Flag(argument, enabled) => {
                let flags = FLAGS.iter().zip(&mut self.flags);
                flags.filter(|(flag, _)| flag.0 == argument).for_each(|(_, flag)| *flag = enabled);
            }
            Message::Output(output) => self.output = output,
            Message::Source(source) => self.set_source(source, context),
            Message::PickSteam => self.pick_steam(context),
            Message::SteamDir(directory) => self.env.settings.steam_dir = directory,
            Message::RyuuKey(key) => self.env.settings.ryuu_key = key,
            Message::Save => self.save_settings(context),
            Message::Failed(error) => self.jobs.note(Line::Failed(error)),
        }
        let events = context.completion();
        self.jobs.advance(&self.env, move |event| {
            // Delivery fails only once the window is gone, and then nobody is reading.
            let _delivered = events.clone().complete(Message::Job(event));
        });
    }

    fn view(&self, _: &PathBuf, context: &mut ViewContext<Self>) -> View {
        context.window_title(TITLE);
        let constraints =
            WindowConstraints { min_width: Some(860.0), min_height: Some(520.0), ..WindowConstraints::default() };
        let visuals =
            WindowVisuals::new().backdrop(SystemBackdrop::Mica).client_size(1180.0, 760.0).constraints(constraints);
        context.window_visuals(match &self.icon {
            Some(icon) => visuals.icon(Rc::clone(icon)),
            None => visuals,
        });
        let send = context.sender();
        let link = DragDropAction::new(DragDropOperation::Link).caption("加入脫殼與補丁");
        let title_bar = TitleBar::new()
            .title(TITLE)
            .icon(Icon::image_data(EncodedImage::from_static(ICON)))
            .is_pane_toggle_button_visible(true)
            .on_pane_toggle_requested(send.message(Message::ToggleSidebar));
        Border::new()
            .drop_policy(DragDropPolicy::new().storage_items(link))
            .on_drop(send.callback(dropped))
            .content(
                Grid::new()
                    .rows([GridLength::Auto, GridLength::STAR])
                    .children((title_bar, self.navigation(&send).grid_row(1))),
            )
            .into()
    }
}

impl App {
    /// Re-reads everything on disk that a job or a settings change may have altered.
    fn refresh(&mut self, context: &ComponentContext<Self>) {
        self.library = self.env.steam().and_then(|steam| Library::new(&steam).list(&self.env.data));
        let ids: Vec<_> = self.entries().iter().map(|entry| entry.app).collect();
        let known = matches!(&self.names, Load::Ready(names) if ids.iter().all(|id| names.contains_key(id)));
        if !known {
            self.names = Load::start(context, Message::Names, move || {
                Ok(steam::describe(&ids)?.into_iter().map(|game| (game.id, game)).collect())
            });
        }
        for state in &mut self.tools {
            state.status = state.tool.status(&self.env);
        }
        for target in &mut self.targets {
            *target = Target::inspect(&self.env, target.exe.clone());
        }
    }

    fn entries(&self) -> &[Entry] {
        self.library.as_deref().unwrap_or_default()
    }

    fn receive(&mut self, event: Event, context: &ComponentContext<Self>) {
        let finished = matches!(event, Event::Finished(_));
        self.jobs.receive(event);
        if finished {
            self.refresh(context);
        }
    }

    fn search(&mut self, context: &ComponentContext<Self>) {
        let query = self.query.trim().to_owned();
        self.catalog = Load::start(context, Message::Catalog, move || {
            if query.is_empty() { steam::featured() } else { steam::search(&query) }
        });
    }

    fn set_latest(&mut self, tool: Tool, latest: Load<Release>) {
        if let Some(state) = self.tools.iter_mut().find(|state| state.tool == tool) {
            state.latest = latest;
        }
    }

    /// Shrinks the sidebar to its icons or back; the choice is remembered.
    fn toggle_sidebar(&mut self) {
        self.env.settings.sidebar_collapsed = !self.env.settings.sidebar_collapsed;
        if let Err(error) = self.env.save() {
            self.jobs.note(Line::Failed(format!("儲存設定：{error:#}")));
        }
    }

    /// Switches where games are installed from; the choice is remembered.
    fn set_source(&mut self, source: Source, context: &ComponentContext<Self>) {
        if self.env.settings.source != source {
            self.env.settings.source = source;
            self.save_settings(context);
        }
    }

    fn save_settings(&mut self, context: &ComponentContext<Self>) {
        self.jobs.note(match self.env.save() {
            Ok(()) => Line::Done("設定已儲存".into()),
            Err(error) => Line::Failed(format!("儲存設定：{error:#}")),
        });
        self.refresh(context);
    }

    fn pick_targets(&mut self, context: &ComponentContext<Self>) {
        let picker = OpenFilePicker::new().filter_extensions("遊戲執行檔", ["exe"]);
        let shown = picker.request_multiple(context, |picked| match picked {
            Ok(paths) => Message::AddTargets(paths),
            Err(error) => Message::Failed(format!("選擇檔案：{error}")),
        });
        self.expect_dialog(shown);
    }

    fn pick_steam(&mut self, context: &ComponentContext<Self>) {
        let current = self.env.settings.steam_dir.clone();
        let shown = FolderPicker::new().request(context, |picked| match picked {
            Ok(directory) => Message::SteamDir(directory.map_or(current, |path| path.display().to_string())),
            Err(error) => Message::Failed(format!("選擇資料夾：{error}")),
        });
        self.expect_dialog(shown);
    }

    fn expect_dialog(&mut self, shown: bool) {
        if !shown {
            self.jobs.note(Line::Failed("另一個對話框還開著".into()));
        }
    }

    fn navigation(&self, send: &Sender) -> NavigationView {
        let current = self.page;
        let item = |page: Page| {
            let item = NavigationViewItem::new().tag(page.label()).content(page.label());
            KeyedView::new(page.label(), item.icon(Icon::font(page.glyph())).is_selected(page == current))
        };
        let selected = move |tag: Option<Rc<str>>| {
            let mut pages = Page::MENU.into_iter().chain(Page::FOOTER);
            Message::Open(pages.find(|page| Some(page.label()) == tag.as_deref()).unwrap_or(current))
        };
        let page = match current {
            Page::Home => self.home_page(send),
            Page::Library => self.library_page(send),
            Page::Tools => self.tools_page(send),
            Page::Games => self.games_page(send),
            Page::Log => self.log_page(),
            Page::Settings => self.settings_page(send),
        };
        let page = ScrollViewer::new().content(Border::new().padding(Thickness::xy(36.0, 24.0)).content(page));
        NavigationView::new()
            .pane_display_mode(NavigationViewPaneDisplayMode::Left)
            .open_pane_length(200.0)
            .is_pane_open(!self.env.settings.sidebar_collapsed)
            .is_back_button_visible(NavigationViewBackButtonVisible::Collapsed)
            .is_pane_toggle_button_visible(false)
            .is_settings_visible(false)
            .always_show_header(false)
            .keyed_menu_items(Page::MENU.map(item))
            .keyed_footer_menu_items(Page::FOOTER.map(item))
            .on_selected_tag_changed(send.callback(selected))
            .content(Grid::new().rows([GridLength::STAR, GridLength::Auto]).children((
                // Keyed, so that every page starts scrolled to its top.
                Grid::new().keyed_children([keyed(current.label(), page)]),
                Border::new().grid_row(1).padding(Thickness::xy(36.0, 0.0)).content(self.activity(send)),
            )))
    }

    /// The running job, or else what came of the last ones.
    fn activity(&self, send: &Sender) -> View {
        let margin = Thickness::new(0.0, 12.0, 0.0, 16.0);
        if let Some((title, waiting)) = self.jobs.progress() {
            let cancel = Button::new().content("取消").on_click(send.message(Message::Cancel));
            let ring = ProgressRing::new().is_active(true).width(20.0).height(20.0);
            return parts::row(ring, &title, parts::caption(&format!("另有 {waiting} 項等待")), cancel)
                .margin(margin)
                .into();
        }
        let failures: Vec<_> = self.jobs.unseen().iter().filter_map(Line::failure).collect();
        let done: Vec<_> = self.jobs.unseen().iter().filter_map(Line::success).collect();
        let bar = InfoBar::new().is_open(true).on_closed(send.message(Message::Dismiss)).margin(margin);
        match (failures.as_slice(), done.as_slice()) {
            ([], []) => Border::new().into(),
            ([], [only]) => bar.severity(InfoBarSeverity::Success).title("完成").message(only).into(),
            ([], [.., last]) => {
                bar.severity(InfoBarSeverity::Success).title(format!("完成 {} 項", done.len())).message(last).into()
            }
            ([only], _) => bar.severity(InfoBarSeverity::Error).title("失敗").message(only).into(),
            ([.., last], _) => {
                let title = format!("失敗 {} 項，詳見作業紀錄", failures.len());
                bar.severity(InfoBarSeverity::Error).title(title).message(last).into()
            }
        }
    }
}

fn latest(tool: Tool, context: &ComponentContext<App>) -> Load<Release> {
    Load::start(context, move |release| Message::Latest(tool, release), move || tool.latest())
}

fn dropped(data: DroppedData) -> Message {
    Message::AddTargets(match data {
        DroppedData::StorageItems(items) => items.into_iter().map(|item| item.path.into()).collect(),
        DroppedData::Text(_) | DroppedData::Unsupported => Vec::new(),
    })
}

/// The style of the one button on a page the user most likely wants.
fn primary(label: &str) -> Button {
    Button::new().style(ButtonStyle::Accent).content(label)
}
