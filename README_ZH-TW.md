# Convia

Windows 桌面工作台，用於管理 AI 閘道與閱讀本機文件。網路代理仍是暫停中的產品目標。本儲存庫是**開發原始碼快照**，不是可安裝版本。

[English](README.md) · [简体中文](README_ZH.md) · **繁體中文** · [日本語](README_JA.md) · [한국어](README_KO.md) · [Türkçe](README_TR.md) · [Русский](README_RU.md) · [Deutsch](README_DE.md) · [更新日誌](CHANGELOG.md)

## 目前狀態

- **已證實**：獨立的 Windows x64 除錯底座可啟動、顯示匣圖示，並能在臨時帳戶下安裝／解除安裝；文件閱讀器的瀏覽器模組可在獨立探測中執行。
- **階段 0**：四個 verifier 門檻已於 2026-12-09 使用同一輸入鎖通過。P0-4 三項計畫級檢查仍為 `unverified`：獨立接管僅系統代理、非 AI 用戶端實際命中代理，以及透過該代理進行連線驗證。補測可在這台電腦上的獲准隔離 Windows VM 中進行，不需要第二台實體電腦。
- **Pi 預覽**：尚無真實 Pi 流量的執行紀錄；`PI-PREVIEW` 仍為 `unverified`。
- **未交付**：Windows 候選安裝包、託管 NewAPI 執行階段整合、同視窗閱讀器，以及任何經審核的公益站簽到連接器。
- **暫停（2026-12-10）**：網路代理與公益站簽到移出目前範圍；導覽、狀態與設定入口已刪除。
- 原型、截圖與探測執行都是示範，不構成產品驗收；沒有門檻報告即視為 `unverified`。

## 產品

Convia 在同一個 Tauri 視窗內保留這些介面：

- 管理 AI 供應商、權杖與用量的工作台；
- 網路代理與路由目標（暫停，移出目前範圍）；
- 託管 NewAPI 的生命週期與診斷；
- 本機 PDF 與 Markdown 閱讀的文件頁。

邊界是一個安裝包、一個主視窗、一個匣圖示；常駐服務由應用程式驅動，不再開第二個介面。精讀（醒目標示、註解、筆記、摘錄）已暫停：Zotero Reader 移植因授權問題結束，PDF 頁維持基礎唯讀。這裡不向網路傳送任何文件。

## 儲存庫結構

- `src/` —— React/TypeScript 呈現層：工作台、設定分組、瀏覽器文件閱讀器。
- `src-tauri/` —— Tauri 2 宿主：視窗、匣圖示、命令與原生檔案工作階段。
- `modules/document-reader/` —— 瀏覽器建置使用的閱讀器套件。
- `docs/superpowers/` —— 權威規格與實作計畫（中文）。
- `evidence/`、`validation/` —— 門檻報告與執行日誌；沒有報告即未驗證。

## 從原始碼建置

需求：Windows 10/11（含 WebView2）、Node 20+、pnpm 10.12.3、Rust 1.95（見 `rust-toolchain.toml`）。

```sh
pnpm install --frozen-lockfile
pnpm dev            # Tauri 開發視窗
pnpm dev:renderer   # 只啟動呈現層，用瀏覽器開啟
pnpm typecheck
pnpm test:unit
```

## 來源與授權

Convia 是建構於 [CC Switch](https://github.com/farion1231/cc-switch)（MIT，Copyright (c) 2025 Jason Young）之上的衍生作品。上游名稱、徽章、贊助計畫與發行管道歸其作者所有；本儲存庫與上游無隸屬關係，不作上游版本宣告，也不散布任何二進位檔。Convia 自身變更沿用相同 MIT 授權——見 `LICENSE`。

## 文件

- [規格索引](docs/superpowers/specs/README.md)與[交付契約](docs/superpowers/specs/2026-12-06-clasho-delivery.md)。
- [工作台介面契約](docs/superpowers/specs/2026-12-06-clasho-workbench.md)與[原生閱讀器契約](docs/superpowers/specs/2026-12-06-clasho-native-reader.md)。
- [實作計畫](docs/superpowers/plans/)：階段 0、首條 Pi 桌面預覽、桌面閱讀器、公益站簽到。
- 門檻證據在 `evidence/`；沒有報告的執行一律 `unverified`。
