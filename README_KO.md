# Convia

AI 게이트웨이, 네트워크 프록시, 로컬 열람을 하나의 창에 모은 Windows 데스크톱 작업 환경입니다. 여러 구형 클라이언트를 이어 붙이지 않고 하나의 앱으로 다룹니다. 이 저장소는 **개발용 소스 스냅샷**이며 설치 가능한 릴리스가 아닙니다.

[English](README.md) · [简体中文](README_ZH.md) · [繁體中文](README_ZH-TW.md) · [日本語](README_JA.md) · **한국어** · [Türkçe](README_TR.md) · [Русский](README_RU.md) · [Deutsch](README_DE.md) · [변경 기록](CHANGELOG.md)

## 현재 상태

- **확인됨**: 독립적인 Windows x64 디버그 기반이 시작되고 트레이 항목을 표시하며 임시 계정에서 설치·제거됩니다. 문서 리더의 브라우저 모듈은 단독 점검에서 실행됩니다.
- **미제공**: Windows 후보 패키지, 관리형 NewAPI 런타임 통합, 같은 창의 리더, 검토된 공익 사이트 체크인 커넥터.
- **보류(2026-12-10):** 네트워크 프록시와 공익 사이트 체크인은 현재 범위에서 제외됩니다. UI 진입점은 남기되 사용할 수 없음으로 표시합니다.
- 프로토타입, 스크린샷, 점검 실행은 시연이며 제품 수용이 아닙니다. 게이트 보고서가 없는 실행은 `unverified`입니다.

## 제품

Convia는 하나의 Tauri 창에 네 가지 화면을 유지합니다.

- AI 공급자, 토큰, 사용량을 관리하는 작업대.
- 프록시 상태, 라우팅, 요청 귀속(보류).
- 관리형 NewAPI의 수명 주기와 진단.
- 로컬 PDF와 Markdown을 읽는 문서 페이지.

경계는 설치 파일 하나, 메인 창 하나, 트레이 항목 하나입니다. 상주 서비스는 앱이 구동하며 두 번째 UI를 열지 않습니다. 정독(하이라이트, 주석, 노트, 발췌)은 보류 상태입니다. Zotero Reader 이식은 라이선스 문제로 종료되어 PDF 페이지는 기본 읽기 전용으로 남습니다. 이곳에서 문서를 네트워크로 전송하지 않습니다.

## 저장소 구조

- `src/` —— React/TypeScript 렌더러: 작업대, 설정 그룹, 브라우저 문서 리더.
- `src-tauri/` —— Tauri 2 호스트: 창, 트레이, 명령, 네이티브 파일 세션.
- `modules/document-reader/` —— 브라우저 빌드가 사용하는 리더 패키지.
- `docs/superpowers/` —— 권위 있는 사양과 구현 계획(중국어).
- `evidence/`, `validation/` —— 게이트 보고서와 실행 로그. 보고서가 없으면 미검증입니다.

## 소스에서 빌드

요구 사항: Windows 10/11(WebView2 포함), Node 20 이상, pnpm 10.12.3, Rust 1.95(`rust-toolchain.toml`).

```sh
pnpm install --frozen-lockfile
pnpm dev            # Tauri 개발 창
pnpm dev:renderer   # 렌더러만 브라우저에서 열기
pnpm typecheck
pnpm test:unit
```

## 출처와 라이선스

Convia는 [CC Switch](https://github.com/farion1231/cc-switch)(MIT, Copyright (c) 2025 Jason Young)를 기반으로 한 파생 저작물입니다. 상류의 이름, 배지, 후원 프로그램, 배포 채널은 그 저자에게 속합니다. 이 저장소는 상류와 제휴하지 않으며 상류 버전을 표방하지 않고 바이너리도 배포하지 않습니다. Convia 자체 변경도 같은 MIT 라이선스를 따릅니다——`LICENSE`를 보세요.

## 문서

- [사양 색인](docs/superpowers/specs/README.md)과 [전달 계약](docs/superpowers/specs/2026-12-06-clasho-delivery.md).
- [작업대 계약](docs/superpowers/specs/2026-12-06-clasho-workbench.md)과 [네이티브 리더 계약](docs/superpowers/specs/2026-12-06-clasho-native-reader.md).
- [구현 계획](docs/superpowers/plans/): 단계 0, 첫 Pi 데스크톱 미리보기, 데스크톱 리더, 공익 사이트 체크인.
- 게이트 증거는 `evidence/`에 있습니다. 보고서가 없는 실행은 `unverified`입니다.
