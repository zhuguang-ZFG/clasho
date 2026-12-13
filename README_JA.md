# Convia

AI ゲートウェイの管理とローカル文書の閲覧を行う Windows デスクトップ作業環境です。ネットワークプロキシは一時停止中の製品目標として保留しています。このリポジトリは**開発用ソースのスナップショット**であり、インストール可能なリリースではありません。

[English](README.md) · [简体中文](README_ZH.md) · [繁體中文](README_ZH-TW.md) · **日本語** · [한국어](README_KO.md) · [Türkçe](README_TR.md) · [Русский](README_RU.md) · [Deutsch](README_DE.md) · [変更履歴](CHANGELOG.md)

## 現状

- **確認済み**：独立した Windows x64 のデバッグ基盤が起動し、トレイ項目を表示し、一時アカウントでインストール／アンインストールできます。文書リーダーのブラウザーモジュールは単体の検証で動作します。
- **Phase 0**：2026-12-09、同一の input lock を使った 4 つの verifier ゲートがすべて合格しました。P0-4 の 3 項目（独立したシステムプロキシのみの引き継ぎ、非 AI クライアントによるプロキシ命中、命中したプロキシ経由の接続確認）は引き続き `unverified` です。追加確認はこの PC 上の承認済み隔離 Windows VM で行えます。別の物理 PC は不要です。
- **Pi プレビュー**：実際の Pi 通信を使った実行記録はありません。`PI-PREVIEW` は引き続き `unverified` です。
- **未提供**：Windows 候補パッケージ、マネージド NewAPI の実行時統合、同一ウィンドウのリーダー、審査済みの公益サイト・チェックイン接続子。
- **保留中（2026-12-10）：** ネットワークプロキシと公益サイト・チェックインは現行範囲外です。ナビゲーション、状態、設定の入口は削除しました。
- プロトタイプ、スクリーンショット、検証実行はデモであり、製品の受け入れを意味しません。ゲート報告がない実行は `unverified` です。

## 製品

Convia は次の画面を 1 つの Tauri ウィンドウにまとめます。

- AI プロバイダー、トークン、使用量を管理する作業台。
- ネットワークプロキシとルーティングの目標（保留中、現行範囲外）。
- マネージド NewAPI のライフサイクルと診断。
- ローカル PDF と Markdown を読む文書ページ。

境界は 1 つのインストーラー、1 つのメインウィンドウ、1 つのトレイ項目です。常駐サービスはアプリが操作し、別 UI を開きません。精読（ハイライト、注釈、ノート、抜粋）は保留中です。Zotero Reader の移植はライセンス上の理由で終了したため、PDF ページは基本的な読み取り専用にとどまります。ここから文書をネットワークへ送信することはありません。

## リポジトリ構成

- `src/` —— React/TypeScript の描画層：作業台、設定グループ、ブラウザー版文書リーダー。
- `src-tauri/` —— Tauri 2 ホスト：ウィンドウ、トレイ、コマンド、ネイティブのファイルセッション。
- `modules/document-reader/` —— ブラウザービルドが使うリーダーパッケージ。
- `docs/superpowers/` —— 権威ある仕様と実装計画（中国語）。
- `evidence/`、`validation/` —— ゲート報告と実行ログ。報告がなければ未検証です。

## ソースからビルド

要件：Windows 10/11（WebView2 を含む）、Node 20 以上、pnpm 10.12.3、Rust 1.95（`rust-toolchain.toml`）。

```sh
pnpm install --frozen-lockfile
pnpm dev            # Tauri の開発ウィンドウ
pnpm dev:renderer   # 描画層のみをブラウザーで開く
pnpm typecheck
pnpm test:unit
```

## 由来とライセンス

Convia は [CC Switch](https://github.com/farion1231/cc-switch)（MIT、Copyright (c) 2025 Jason Young）を土台にした派生作品です。上流の名称、バッジ、スポンサー制度、配布チャネルはその作者に帰属します。本リポジトリは上流と提携しておらず、上流のバージョンを名乗らず、バイナリも配布しません。Convia 自身の変更も同じ MIT ライセンスです——`LICENSE` を参照してください。

## ドキュメント

- [仕様索引](docs/superpowers/specs/README.md)と[提供・受け入れ契約](docs/superpowers/specs/2026-12-06-clasho-delivery.md)。
- [作業台の契約](docs/superpowers/specs/2026-12-06-clasho-workbench.md)と[ネイティブリーダーの契約](docs/superpowers/specs/2026-12-06-clasho-native-reader.md)。
- [実装計画](docs/superpowers/plans/)：フェーズ 0、最初の Pi デスクトッププレビュー、デスクトップリーダー、公益サイト・チェックイン。
- ゲートの証拠は `evidence/` にあります。報告のない実行は `unverified` です。
