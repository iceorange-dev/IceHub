# IceHub

[![CI](https://github.com/iceorange-dev/IceHub/actions/workflows/ci.yml/badge.svg)](https://github.com/iceorange-dev/IceHub/actions/workflows/ci.yml)
[![License: GPL v3](https://img.shields.io/badge/License-GPLv3-blue.svg)](LICENSE)

Windows 桌面工具：管理 OpenSteamTool 與 Steam Lua 清單、為入庫遊戲提供雲端存檔、執行 Steamless、部署 KRKRZ 補丁。
以 Rust 與 WinUI 3 撰寫，單一執行檔。

> 請只對你有權處理的軟體與帳號使用這些功能。IceHub 與 Valve、Steam、OpenSteamTool、Steamless
> 及 KRKRZ 引擎作者沒有隸屬或背書關係。

## 下載

請只從 [GitHub Releases](https://github.com/iceorange-dev/IceHub/releases) 下載，並核對 SHA-256：

```powershell
Get-FileHash .\IceHub.exe
Get-Content .\SHA256SUMS.txt
```

執行檔沒有 Authenticode 簽章，SmartScreen 可能顯示警告。

### 系統需求

- Windows 11 x64
- [Windows App Runtime](https://learn.microsoft.com/windows/apps/windows-app-sdk/downloads) 2.6 以上（x64）。
  沒有安裝的話，IceHub 開啟時會詢問是否下載。

## 雲端存檔

Steam 不接受入庫遊戲上傳存檔。在「工具」頁安裝「雲端存檔」後，[CloudRedirect](https://github.com/huanyuejue/CloudRedirect)
會把這些存檔改存到你自己 Steam 帳號的截圖空間（20 GB），不需要其他帳號。

- 需要 OpenSteamTool。安裝與移除都要先完全關閉 Steam。
- 換電腦時，登入同一個 Steam 帳號並安裝 OpenSteamTool 與「雲端存檔」，存檔就會同步過去。
- 想改存到 Google Drive 等位置，可以依 CloudRedirect 的說明修改 `%APPDATA%\CloudRedirect\config.json`，
  IceHub 更新時會保留你選的位置。

## 開發

需要 Windows 11 x64 與 [Rust](https://rustup.rs) 1.99 以上：

```powershell
cargo run                                      # 開發
cargo test                                     # 測試，不碰網路與真實的 Steam
cargo clippy --all-targets -- -D warnings      # lint，規則在 Cargo.toml 與 clippy.toml
cargo build --release                          # 產生 target\release\IceHub.exe
```

開發時在 `target\debug\` 放一個空的 `portable.flag`，資料就會留在該目錄，不影響已安裝的 IceHub。

設計與模組說明見 [ARCHITECTURE.md](ARCHITECTURE.md)。推送與 `Cargo.toml` 版本相同的 `v*` tag 會自動發佈。

## 資料位置

`%LOCALAPPDATA%\IceHub\`；若執行檔旁有 `portable.flag`，則改用執行檔旁的 `data\`。

| 路徑 | 內容 |
| --- | --- |
| `config\config.json` | Steam 路徑、清單來源與側邊欄狀態 |
| `config\credentials.json` | Ryuu Auth Key，由 Windows DPAPI 加密 |
| `deployments\` | 每次部署的紀錄與被取代的原檔。**刪除後就無法還原原檔** |
| `tools\steamless\` | 下載的 Steamless |
| `cache\` | 可重新下載的快取，包含遊戲封面（保留 30 天） |

可以直接從 1.x 升級：設定、Auth Key、Steamless，以及已部署的 DLL 紀錄都會沿用。

## 授權

[GPL-3.0-only](LICENSE)。內嵌與下載的第三方元件見 [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md)，
安全問題請依 [SECURITY.md](SECURITY.md) 私下回報。
