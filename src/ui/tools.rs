//! Installing and removing the programs `IceHub` builds on.

use std::iter;

use windows_reactor::{Button, ButtonStyle, StackPanel, View};

use super::{App, Message, Sender, ToolState, parts, primary};
use crate::{deploy::Status, job::Job, load::Load, tools::Tool};

impl App {
    pub(super) fn tools_page(&self, send: &Sender) -> View {
        let heading = parts::heading("工具").margin(parts::BELOW);
        let cards = self.tools.iter().map(|state| self.tool_card(state, send));
        StackPanel::new().spacing(8.0).children(iter::once(heading.into()).chain(cards).collect::<Vec<_>>()).into()
    }

    fn tool_card(&self, state: &ToolState, send: &Sender) -> View {
        let tool = state.tool;
        let [install, remove] = [Job::InstallTool(tool), Job::RemoveTool(tool)];
        let idle = !self.jobs.contains(&install) && !self.jobs.contains(&remove);
        let removable = matches!(state.status, Ok(Status::Installed(_) | Status::Modified(_)));
        let (glyph, purpose, consequence) = match tool {
            Tool::Ost => {
                ("\u{E7FC}", "讓入庫的遊戲出現在收藏庫，並能下載與啟動", "移除並還原安裝前的 DLL（已入庫的遊戲會保留）")
            }
            Tool::Cloud => (
                "\u{E753}",
                "把入庫遊戲的存檔存到你的 Steam 帳號，與截圖共用 20 GB 空間",
                "停用雲端存檔（本機與雲端已有的存檔都會保留）",
            ),
            Tool::Steamless => ("\u{E74C}", "替無法直接啟動的遊戲移除 SteamStub 保護", "移除 Steamless"),
        };
        let latest = match &state.latest {
            Load::Pending(_) => parts::caption("正在檢查最新版本…"),
            Load::Ready(release) => parts::caption(&format!("最新版本 {}", release.tag)),
            Load::Failed(error) => parts::warning(&format!("檢查更新失敗：{error}")),
        };
        let controls = parts::line(vec![
            parts::link("GitHub", &format!("https://github.com/{}", tool.repository())),
            Button::new()
                .style(ButtonStyle::Subtle)
                .content("檢查更新")
                .on_click(send.message(Message::CheckRelease(tool)))
                .into(),
            parts::confirmed(
                Button::new().content("移除").is_enabled(removable && idle),
                consequence,
                send,
                Message::Push(vec![remove]),
            ),
            primary("安裝 / 更新").is_enabled(idle).on_click(send.message(Message::Push(vec![install]))).into(),
        ]);
        let detail = StackPanel::new().children((parts::caption(purpose), parts::status(&state.status), latest));
        parts::row(parts::glyph(glyph), tool.name(), detail, controls).into()
    }
}
