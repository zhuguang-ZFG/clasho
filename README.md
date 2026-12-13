# Convia

Windows desktop workbench for AI gateways and local document reading, with network proxying retained as a paused product goal. This repository is a **development source snapshot**, not an installable release.

**English** · [简体中文](README_ZH.md) · [繁體中文](README_ZH-TW.md) · [日本語](README_JA.md) · [한국어](README_KO.md) · [Türkçe](README_TR.md) · [Русский](README_RU.md) · [Deutsch](README_DE.md) · [Changelog](CHANGELOG.md)

## Status

- **Verified:** an independent Windows x64 debug base starts, shows its tray entry, and installs/uninstalls under a temporary account; the document-reader browser module runs on standalone probes.
- **Phase 0:** all four verifier gates passed on 2026-12-09 against one input lock. The three plan-level P0-4 checks remain unverified: independent system-proxy-only takeover, a proxy hit from a non-AI client, and connectivity verified through that hit. They can be completed in an authorized isolated Windows VM on this computer. A second physical computer is not required.
- **Pi preview:** no real Pi traffic run is recorded; `PI-PREVIEW` remains unverified.
- **Not delivered:** a Windows candidate package, managed NewAPI runtime integration, the single-window reader, and any audited welfare check-in connector.
- **Suspended (2026-12-10):** network proxying and welfare check-in are out of the current scope; their navigation, status and settings entries were removed.
- Prototypes, screenshots and probe runs are demonstrations, never product acceptance. A missing gate report means `unverified`.

## Product

Convia keeps these surfaces in one Tauri window:

- a workbench for AI providers, tokens and usage;
- network proxying and routing goals (paused; out of current scope);
- managed NewAPI lifecycle and diagnostics;
- a document page for local PDF and Markdown reading.

The boundary is one installer, one main window and one tray entry; long-running services are driven by the app, not by a second UI. Deep reading (highlights, notes, excerpts) is suspended: the Zotero Reader transplant was closed on licence grounds, so the PDF page stays read-only and basic. Nothing here uploads documents to the network.

## Repository layout

- `src/` — React/TypeScript renderer: workbench, settings groups, browser document reader.
- `src-tauri/` — Tauri 2 host: windows, tray, commands and native file sessions.
- `modules/document-reader/` — reader package used by the browser build.
- `docs/superpowers/` — authoritative specifications and implementation plans (Chinese).
- `evidence/`, `validation/` — gate reports and run logs; absence of a report means unverified.

## Build from source

Requirements: Windows 10/11 with WebView2, Node 20+, pnpm 10.12.3 and Rust 1.95 (see `rust-toolchain.toml`).

```sh
pnpm install --frozen-lockfile
pnpm dev            # Tauri development window
pnpm dev:renderer   # renderer only, opened in a browser
pnpm typecheck
pnpm test:unit
```

## Provenance and licence

Convia is a derivative work built on [CC Switch](https://github.com/farion1231/cc-switch) (MIT, Copyright (c) 2025 Jason Young). The upstream name, badges, sponsor programme and release channels belong to their authors; this repository is not affiliated with them, carries no upstream version claim, and ships no binaries. Convia's own changes stay under the same MIT licence — see `LICENSE`.

## Documentation

- [Specification index](docs/superpowers/specs/README.md) and [delivery contract](docs/superpowers/specs/2026-12-06-clasho-delivery.md).
- [Workbench contract](docs/superpowers/specs/2026-12-06-clasho-workbench.md) and [native reader contract](docs/superpowers/specs/2026-12-06-clasho-native-reader.md).
- [Plans](docs/superpowers/plans/): phase 0, first Pi desktop preview, desktop reader, welfare check-in.
- Gate evidence lives in `evidence/`; a run without a report is `unverified`.
