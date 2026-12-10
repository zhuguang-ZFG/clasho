# Convia

Windows-Desktop-Arbeitsumgebung für KI-Gateways, Netzwerk-Proxy und lokales Lesen in einem Fenster — statt mehrerer zusammengeflickter Altclients. Dieses Repository ist ein **Quellcode-Schnappschuss der Entwicklung**, keine installierbare Version.

[English](README.md) · [简体中文](README_ZH.md) · [繁體中文](README_ZH-TW.md) · [日本語](README_JA.md) · [한국어](README_KO.md) · [Türkçe](README_TR.md) · [Русский](README_RU.md) · **Deutsch** · [Änderungsprotokoll](CHANGELOG.md)

## Stand

- **Belegt:** Eine eigenständige Windows-x64-Debugbasis startet, zeigt den Tray-Eintrag und lässt sich unter einem temporären Konto installieren/deinstallieren; das Browser-Modul des Dokumentenlesers läuft in eigenen Sonden.
- **Nicht geliefert:** ein Windows-Kandidatenpaket, die Laufzeitintegration des verwalteten NewAPI, ein Leser im selben Fenster sowie ein geprüfter Connector für tägliche Check-ins auf Gemeinwohl-Seiten.
- **Ausgesetzt (2026-12-10):** Netzwerk-Proxy und Check-ins auf Gemeinwohl-Seiten liegen außerhalb des aktuellen Umfangs; die Einträge in Navigation, Statusleiste und Einstellungen wurden entfernt.
- Prototypen, Screenshots und Sondenläufe sind Demonstrationen, keine Produktabnahme. Ein Lauf ohne Gate-Bericht gilt als `unverified`.

## Produkt

Convia hält diese Oberflächen in einem Tauri-Fenster:

- eine Werkbank für KI-Anbieter, Tokens und Verbrauch;
- Proxy-Zustand, Routing und Zuordnung von Anfragen (ausgesetzt);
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
