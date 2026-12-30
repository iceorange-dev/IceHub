//! Installing and removing `OpenSteamTool` and Steamless.

use eframe::egui::{Button, Frame, Ui};

use super::{App, Confirm, ToolState, primary, status_text};
use crate::{deploy::Status, job::Job, load::Load, tools::Tool};

impl App {
    pub(super) fn tools_page(&mut self, ui: &mut Ui) {
        ui.heading("工具");
        let mut requested = None;
        for state in &mut self.tools {
            let busy =
                [Job::InstallTool(state.tool), Job::RemoveTool(state.tool)].iter().any(|job| self.jobs.contains(job));
            requested = card(ui, state, busy).or(requested);
        }
        match requested {
            Some(Job::RemoveTool(tool)) => self.confirm = Some(removal(tool)),
            Some(job) => self.jobs.push(job),
            None => {}
        }
    }
}

fn removal(tool: Tool) -> Confirm {
    let question = match tool {
        Tool::Ost => "移除 OpenSteamTool，並還原安裝前的 DLL？\n已入庫的遊戲會保留，可到「已入庫」頁刪除。",
        Tool::Steamless => "移除 Steamless？",
    };
    Confirm { question: question.into(), jobs: vec![Job::RemoveTool(tool)] }
}

fn card(ui: &mut Ui, state: &mut ToolState, busy: bool) -> Option<Job> {
    let mut requested = None;
    let tool = state.tool;
    Frame::group(ui.style()).inner_margin(14).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            ui.strong(tool.name());
            ui.label(status_text(&state.status));
            ui.hyperlink_to("GitHub", format!("https://github.com/{}", tool.repository()));
        });
        match &state.latest {
            Load::Pending(_) => ui.weak("正在檢查最新版本…"),
            Load::Ready(release) => ui.label(format!("最新版本 {}", release.tag)),
            Load::Failed(error) => ui.label(format!("檢查更新失敗：{error}")),
        };
        ui.horizontal(|ui| {
            if primary(ui, !busy, "安裝 / 更新").clicked() {
                requested = Some(Job::InstallTool(tool));
            }
            let removable = matches!(state.status, Ok(Status::Installed(_) | Status::Modified(_)));
            if ui.add_enabled(removable && !busy, Button::new("移除")).clicked() {
                requested = Some(Job::RemoveTool(tool));
            }
            if ui.button("檢查更新").clicked() {
                state.latest = Load::start(move || tool.latest());
            }
        });
    });
    requested
}
