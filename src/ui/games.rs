//! Game executables to unpack with Steamless or patch for KRKRZ.

use std::{
    iter,
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::Command,
};

use windows_reactor::{
    Button, ButtonStyle, CheckBox, Grid, GridLength, KeyedView, RadioButtons, StackPanel, TooltipExt, View,
};

use super::{App, Message, Page, Sender, parts, primary};
use crate::{
    job::{Job, Line},
    krkrz::Target,
    unpack::{FLAGS, Flag, Output, Request},
};

impl App {
    pub(super) fn add_targets(&mut self, paths: Vec<PathBuf>) {
        if !paths.is_empty() {
            self.page = Page::Games;
        }
        for exe in paths {
            let is_exe = exe.extension().is_some_and(|extension| extension.eq_ignore_ascii_case("exe"));
            if is_exe && !self.targets.iter().any(|target| target.exe == exe) {
                self.targets.push(Target::inspect(&self.env, exe));
            }
        }
    }

    /// Selects a file in Explorer, which insists on its own quoting.
    pub(super) fn reveal(&mut self, exe: &Path) {
        let argument = format!("/select,\"{}\"", exe.display());
        if let Err(error) = Command::new("explorer").raw_arg(argument).spawn() {
            self.jobs.note(Line::Failed(format!("開啟位置：{error}")));
        }
    }

    pub(super) fn games_page(&self, send: &Sender) -> View {
        let add = primary("新增 exe…").on_click(send.message(Message::PickTargets));
        let hint = parts::caption("也可以直接把 exe 拖進視窗");
        let add = parts::row(parts::glyph("\u{E8E5}"), "遊戲執行檔", hint, add).margin(parts::BELOW);
        let targets = self.targets.iter().map(|target| target_row(target, send));
        StackPanel::new()
            .spacing(16.0)
            .children((
                parts::heading("脫殼與補丁"),
                StackPanel::new().keyed_children(iter::once(KeyedView::new("add", add)).chain(targets)),
                self.unpack_card(send),
                self.patch_card(send),
            ))
            .into()
    }

    fn unpack_card(&self, send: &Sender) -> View {
        let switches = (0..).zip(FLAGS.iter().zip(self.flags)).map(|(index, (flag, enabled))| {
            let Flag(argument, _, description) = flag;
            let changed = move |checked: Option<bool>| Message::Flag(flag.0, checked.unwrap_or(enabled));
            CheckBox::new()
                .grid_row(index / 2)
                .grid_column(index % 2)
                .content(*description)
                .is_checked(enabled)
                .on_is_checked_changed(send.callback(changed))
                .tooltip(argument)
        });
        let switches = Grid::new()
            .rows([GridLength::Auto; FLAGS.len().div_ceil(2)])
            .columns([GridLength::STAR; 2])
            .children(switches.collect::<Vec<_>>());
        let current = self.output;
        let output = RadioButtons::new()
            .max_columns(2)
            .items_source(Output::ALL.map(Output::label))
            .selected_index(Output::ALL.iter().position(|output| *output == current))
            .on_selection_changed(
                send.callback(move |index| Message::Output(parts::pick(Output::ALL, index, current))),
            );
        let chosen = FLAGS.iter().zip(self.flags).filter(|(_, enabled)| *enabled);
        let flags: Vec<_> = chosen.map(|(flag, _)| flag.0).collect();
        let start = self.for_targets("開始脫殼", send, |exe| {
            Job::Unpack(Request { exe, flags: flags.clone(), output: current })
        });
        let content = (parts::strong("Steamless 脫殼"), switches, output, start.style(ButtonStyle::Accent));
        parts::card(StackPanel::new().spacing(12.0).children(content)).padding(16.0).into()
    }

    fn patch_card(&self, send: &Sender) -> View {
        let about = "在 exe 旁部署 Version.dll 以略過完整性檢查；既有的 Version.dll 會自動備份，移除時還原。";
        let controls = parts::line(vec![
            self.for_targets("部署補丁", send, Job::Patch).style(ButtonStyle::Accent).into(),
            self.for_targets("移除補丁", send, Job::Unpatch).into(),
            parts::link("原始專案", "https://github.com/1F1E33-float32/Fuck_Cxdec_Check"),
        ]);
        let content = (parts::strong("KRKRZ 補丁"), parts::caption(about), controls);
        parts::card(StackPanel::new().spacing(12.0).children(content)).padding(16.0).into()
    }

    /// A button that queues one job for every listed executable.
    fn for_targets(&self, label: &str, send: &Sender, job: impl Fn(PathBuf) -> Job) -> Button {
        let jobs = self.targets.iter().map(|target| job(target.exe.clone())).collect();
        Button::new().content(label).is_enabled(!self.targets.is_empty()).on_click(send.message(Message::Push(jobs)))
    }
}

fn target_row(target: &Target, send: &Sender) -> KeyedView {
    let exe = &target.exe;
    let name = exe.file_name().unwrap_or_default().to_string_lossy();
    let engine = if target.is_krkrz { "KRKRZ 引擎 · 補丁" } else { "不是 KRKRZ · 補丁" };
    let status = parts::line(vec![parts::caption(engine).into(), parts::status(&target.patch).into()]);
    let detail = StackPanel::new().children((parts::caption(&exe.display().to_string()), status));
    let controls = parts::line(vec![
        Button::new().content("開啟位置").on_click(send.message(Message::Reveal(exe.clone()))).into(),
        Button::new().content("移出清單").on_click(send.message(Message::RemoveTarget(exe.clone()))).into(),
    ]);
    let row = parts::row(parts::glyph("\u{E7C3}"), &name, detail, controls);
    KeyedView::new(exe.display().to_string(), row.margin(parts::BELOW))
}
