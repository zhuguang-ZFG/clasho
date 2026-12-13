# Convia

Windows-Desktop-Arbeitsumgebung für KI-Gateways und lokales Lesen. Netzwerk-Proxy bleibt ein pausiertes Produktziel. Dieses Repository ist ein **Quellcode-Schnappschuss der Entwicklung**, keine installierbare Version.

[English](README.md) · [简体中文](README_ZH.md) · [繁體中文](README_ZH-TW.md) · [日本語](README_JA.md) · [한국어](README_KO.md) · [Türkçe](README_TR.md) · [Русский](README_RU.md) · **Deutsch** · [Änderungsprotokoll](CHANGELOG.md)

## Stand

- **Belegt:** Eine eigenständige Windows-x64-Debugbasis startet, zeigt den Tray-Eintrag und lässt sich unter einem temporären Konto installieren/deinstallieren; das Browser-Modul des Dokumentenlesers läuft in eigenen Sonden.
- **Phase 0:** Alle vier Verifier-Gates wurden am 2026-12-09 mit demselben Input-Lock bestanden. Die drei P0-4-Prüfungen für die unabhängige Übernahme nur des Systemproxys, einen Proxy-Treffer eines Nicht-KI-Clients und den über diesen Treffer verifizierten Verbindungsaufbau sind weiterhin `unverified`. Die Nachprüfungen können in einer genehmigten, isolierten Windows-VM auf diesem Computer erfolgen; ein zweiter physischer Rechner ist nicht erforderlich.
- **Pi-Vorschau:** Für realen Pi-Datenverkehr ist kein Lauf dokumentiert; `PI-PREVIEW` bleibt `unverified`.
- **Nicht geliefert:** ein Windows-Kandidatenpaket, die Laufzeitintegration des verwalteten NewAPI, ein Leser im selben Fenster sowie ein geprüfter Connector für tägliche Check-ins auf Gemeinwohl-Seiten.
- **Ausgesetzt (2026-12-10):** Netzwerk-Proxy und Check-ins auf Gemeinwohl-Seiten liegen außerhalb des aktuellen Umfangs; die Einträge in Navigation, Statusleiste und Einstellungen wurden entfernt.
- Prototypen, Screenshots und Sondenläufe sind Demonstrationen, keine Produktabnahme. Ein Lauf ohne Gate-Bericht gilt als `unverified`.

## Produkt

Convia hält diese Oberflächen in einem Tauri-Fenster:

- eine Werkbank für KI-Anbieter, Tokens und Verbrauch;
- Netzwerkproxy- und Routing-Ziele (pausiert, außerhalb des aktuellen Umfangs);
- Lebenszyklus und Diagnose des verwalteten NewAPI;
- eine Dokumentseite für lokales PDF- und Markdown-Lesen.

Die Grenze ist ein Installer, ein Hauptfenster und ein Tray-Eintrag; Dauerdienste steuert die App, eine zweite Oberfläche wird nicht geöffnet. Vertieftes Lesen (Markierungen, Kommentare, Notizen, Auszüge) ist ausgesetzt: Der Zotero-Reader-Port wurde aus Lizenzgründen beendet, daher bleibt die PDF-Seite schlicht und schreibgeschützt. Von hier wird kein Dokument ins Netz hochgeladen.

## Repository-Aufbau

- `src/` —— React/TypeScript-Renderer: Werkbank, Einstellungsgruppen, Browser-Dokumentenleser.
- `src-tauri/` —— Tauri-2-Host: Fenster, Tray, Befehle und native Dateisitzungen.
- `modules/document-reader/` —— Leserpaket für den Browser-Build.
- `docs/superpowers/` —— maßgebliche Spezifikationen und Umsetzungspläne (Chinesisch).
- `evidence/`, `validation/` —— Gate-Berichte und Laufprotokolle; ohne Bericht gilt ein Lauf als unbestätigt.

## Aus dem Quellcode bauen

Voraussetzungen: Windows 10/11 mit WebView2, Node 20+, pnpm 10.12.3 und Rust 1.95 (siehe `rust-toolchain.toml`).

```sh
pnpm install --frozen-lockfile
pnpm dev            # Tauri-Entwicklungsfenster
pnpm dev:renderer   # nur der Renderer, im Browser
pnpm typecheck
pnpm test:unit
```

## Herkunft und Lizenz

Convia ist ein abgeleitetes Werk auf Basis von [CC Switch](https://github.com/farion1231/cc-switch) (MIT, Copyright (c) 2025 Jason Young). Name, Badges, Sponsorenprogramm und Release-Kanäle des Upstream-Projekts gehören dessen Autoren; dieses Repository ist nicht mit ihnen verbunden, erhebt keinen Upstream-Versionsanspruch und liefert keine Binärdateien. Convias eigene Änderungen stehen unter derselben MIT-Lizenz —— siehe `LICENSE`.

## Dokumentation

- [Spezifikationsindex](docs/superpowers/specs/README.md) und [Liefervertrag](docs/superpowers/specs/2026-12-06-clasho-delivery.md).
- [Werkbank-Vertrag](docs/superpowers/specs/2026-12-06-clasho-workbench.md) und [Vertrag des nativen Lesers](docs/superpowers/specs/2026-12-06-clasho-native-reader.md).
- [Umsetzungspläne](docs/superpowers/plans/): Phase 0, erste Pi-Desktop-Vorschau, Desktop-Leser, Check-ins auf Gemeinwohl-Seiten.
- Gate-Belege liegen in `evidence/`; ein Lauf ohne Bericht ist `unverified`.
