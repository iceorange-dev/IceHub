# 架構

```text
ui ──push──▶ job::Jobs ──一次一個──▶ lua / tools / unpack / krkrz ──▶ deploy ──▶ files
 │ └────────── load::Load（唯讀的背景查詢）──▶ steam / tools ───────▶ net
 └◀── Message（使用者操作、作業輸出、查詢結果）
```

| 模組 | 責任 |
| --- | --- |
| `ui/` | 狀態 `App`、所有變化 `Message`，以及每頁一個從狀態到畫面的函式 |
| `job` | `Job` 列舉所有會改變電腦的操作，並依序執行 |
| `load` | 一個在背景計算的值：`Pending`、`Ready` 或 `Failed` |
| `steam`、`covers` | 商店搜尋、熱門遊戲與名稱；封面的磁碟快取 |
| `sources`、`lua` | 取得清單；解析、寫入與列出 Lua |
| `tools`、`cloud`、`unpack`、`crc`、`krkrz` | OpenSteamTool、雲端存檔與 Steamless 的安裝；雲端存檔的兩個設定檔；執行 Steamless 並讓輸出保有原檔的 CRC-32；KRKRZ 補丁 |
| `deploy` | 把 DLL 放進別人的目錄，並保證能還原 |
| `env` | 資料目錄、設定、Steam 位置 |
| `files`、`net` | 唯一的寫檔方式、唯一的 HTTP client |

## 設計決定

**畫面是狀態的函式。** 介面用微軟的 `windows-reactor`，它把宣告式的 `view` 對應到真正的 WinUI 3 控制項。
所有變化都是一個 `Message`，只在 `App::update` 處理；背景工作也是送 `Message` 回來，所以沒有輪詢。

**一條佇列取代所有鎖。** 所有修改都是一個 `Job`，同時只有一個在跑，整個程式也只允許一個實例，因此底下的
模組不需要任何鎖。批次操作就是推入多個 `Job`；「先脫殼再上補丁」就是依序推入兩個。

**丟棄即取消。** 重新搜尋會以新的 `Load` 取代舊的，舊結果隨之取消，不需要世代編號。關閉視窗會丟棄 `Jobs`，
它會先等執行中的作業停下來。

**確認用選單，不用對話框。** 破壞性按鈕會展開一個寫明後果的選單，點了才執行，因此不需要「等待確認」的狀態。
另外，`windows-reactor` 0.101 的 `ContentDialog` 會讓有自訂標題列的視窗在關閉時當掉（microsoft/windows-rs#5440）。

**解析，而不是驗證。** 遠端 Lua 會被解析成只有三種指令的 `Line`，再由這些值重新產生檔案。原始文字從不落地，
所以不必列舉有哪些危險語法。

**先寫紀錄，再改檔案。** `deploy` 在動任何目標之前，先存下每個檔案的原貌與 IceHub 部署過的所有版本。
任何時間點中斷，留下的檔案都認得出來，重做一次即可完成，所以不需要 journal 或 rollback。兩者都不符的檔案
代表被別人改過，一律不碰。

**雜湊是下載的信任邊界。** 來源 repo 是常數；下載內容必須符合 GitHub 公佈的 SHA-256。沒有公佈雜湊的舊檔案，
只接受程式中釘選的那一個。

## Lint

規則的目的是讓慣例變成編譯失敗，而不是文件裡的一段話，這對由 agent 撰寫的程式碼特別重要。
等級在 `Cargo.toml`，門檻與模組邊界在 `clippy.toml`。

| 目的 | 規則 |
| --- | --- |
| 新增 variant 時，每個 `match` 都必須處理 | `wildcard_enum_match_arm` |
| 失敗是值，不是 panic | `unwrap_used`、`expect_used`、`panic`、`indexing_slicing`、`string_slice` |
| 不吞掉錯誤 | `let_underscore_must_use`、`unused_result_ok`、`map_err_ignore` |
| 函式短、巢狀淺、不用一堆布林值 | `too_many_lines`、`cognitive_complexity`、`excessive_nesting`、`*_excessive_bools` |
| 模組邊界 | `disallowed_methods`，訊息會直接說明該改用什麼 |
| 不能默默關掉規則 | `allow_attributes`、`allow_attributes_without_reason` |
