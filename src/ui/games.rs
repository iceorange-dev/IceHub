//! Game executables to unpack with Steamless or patch for KRKRZ.

use std::{os::windows::process::CommandExt, path::Path, path::PathBuf, process::Command};

use eframe::egui::{Button, Checkbox, Label, ScrollArea, Ui};
use rfd::FileDialog;

use super::{App, Page, primary, status_text};
use crate::{
    job::{Job, Line},
    krkrz::Target,
    unpack::{FLAGS, Flag, Output, Request},
};

impl App {
    pub(super) fn accept_dropped_files(&mut self, ui: &Ui) {
        let dropped = ui.input(|input| input.raw.dropped_files.clone());
        let paths: Vec<_> = dropped.iter().map(|file| file.path().to_owned()).collect();
        if !paths.is_empty() {
            self.page = Page::Games;
            self.add_targets(paths);
        }
    }

    fn add_targets(&mut self, paths: Vec<PathBuf>) {
        for exe in paths {
            let is_exe = exe.extension().is_some_and(|extension| extension.eq_ignore_ascii_case("exe"));
            if is_exe && !self.targets.iter().any(|target| target.exe == exe) {
                self.targets.push(Target::inspect(&self.env, exe));
            }
        }
    }

    pub(super) fn games_page(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.heading("脫殼與補丁");
            if ui.button("新增 exe…").clicked() {
                let picked = FileDialog::new().add_filter("遊戲執行檔", &["exe"]).pick_files();
                self.add_targets(picked.unwrap_or_default());
            }
            ui.weak("也可以直接把 exe 拖進視窗");
        });
        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            self.target_list(ui);
            ui.separator();
            self.unpack_section(ui);
            ui.separator();
            self.patch_section(ui);
        });
    }

    fn target_list(&mut self, ui: &mut Ui) {
        let mut removed = None;
        for (index, target) in self.targets.iter().enumerate() {
            ui.horizontal(|ui| {
                if ui.button("移出清單").clicked() {
                    removed = Some(index);
                }
                if ui.button("開啟位置").clicked()
                    && let Err(error) = reveal(&target.exe)
                {
                    self.jobs.log.push(Line::Failed(format!("開啟位置：{error}")));
                }
                ui.label(status_text(&target.patch));
                ui.weak(if target.is_krkrz { "KRKRZ 引擎" } else { "不是 KRKRZ" });
                ui.add(Label::new(target.exe.display().to_string()).truncate());
            });
        }
        if let Some(index) = removed {
            self.targets.remove(index);
        }
    }

    fn unpack_section(&mut self, ui: &mut Ui) {
        ui.strong("Steamless 脫殼");
        for (Flag(argument, _, description), enabled) in FLAGS.iter().zip(&mut self.flags) {
            ui.add(Checkbox::new(enabled, *description)).on_hover_text(*argument);
        }
        ui.horizontal(|ui| {
            ui.selectable_value(&mut self.output, Output::KeepBeside, "另存為 .unpacked.exe");
            ui.selectable_value(&mut self.output, Output::ReplaceOriginal, "覆蓋原檔（先備份成 .bak）");
        });
        if primary(ui, !self.targets.is_empty(), "開始脫殼").clicked() {
            let chosen = FLAGS.iter().zip(self.flags).filter(|(_, enabled)| *enabled);
            let flags: Vec<_> = chosen.map(|(flag, _)| flag.0).collect();
            let output = self.output;
            self.push_for_targets(|exe| Job::Unpack(Request { exe, flags: flags.clone(), output }));
        }
    }

    fn patch_section(&mut self, ui: &mut Ui) {
        ui.strong("KRKRZ 補丁");
        ui.horizontal_wrapped(|ui| {
            ui.weak("在 exe 旁部署 Version.dll 以略過完整性檢查；既有的 Version.dll 會自動備份，移除時還原。");
            ui.hyperlink_to("原始專案", "https://github.com/1F1E33-float32/Fuck_Cxdec_Check");
        });
        ui.horizontal(|ui| {
            if primary(ui, !self.targets.is_empty(), "部署補丁").clicked() {
                self.push_for_targets(Job::Patch);
            }
            if ui.add_enabled(!self.targets.is_empty(), Button::new("移除補丁")).clicked() {
                self.push_for_targets(Job::Unpatch);
            }
        });
    }

    fn push_for_targets(&mut self, job: impl Fn(PathBuf) -> Job) {
        for target in &self.targets {
            self.jobs.push(job(target.exe.clone()));
        }
    }
}

/// Selects a file in Explorer, which insists on its own quoting.
fn reveal(path: &Path) -> std::io::Result<()> {
    Command::new("explorer").raw_arg(format!("/select,\"{}\"", path.display())).spawn().map(drop)
}
