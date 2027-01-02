<div align="center">

<h1>
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/images/logo-dark.svg">
    <source media="(prefers-color-scheme: light)" srcset="docs/images/logo-light.svg">
    <img alt="CandyKit 로고" src="docs/images/logo-light.svg" width="80" height="80">
  </picture>
  <br>
  CandyKit
</h1>

<p><strong>단일 EXE로 실행되는 네이티브 Windows 데스크톱 유틸리티 및 전원 자동화 도구.</strong></p>

<p>작업 중 자동 절전 방지, 실제 입력 유휴 상태 후 전원 동작 실행,<br>Windows 주간/야간 테마 자동 전환, 자동 작업, 시작 프로그램·컨텍스트 메뉴·Hosts 관리,<br>GitHub·npm·Agent Skill 업데이트 추적, 키보드·마우스 화면 HUD를 하나로 제공합니다.</p>

<p>
  <a href="https://github.com/JeffioZ/CandyKit/releases/latest"><img alt="최신 릴리스" src="https://img.shields.io/github/v/release/JeffioZ/CandyKit?display_name=tag&amp;sort=semver&amp;style=flat&amp;color=2658D6"></a>
  <a href="https://github.com/JeffioZ/CandyKit/actions/workflows/ci.yml"><img alt="Lint 상태" src="https://img.shields.io/github/actions/workflow/status/JeffioZ/CandyKit/ci.yml?branch=master&amp;style=flat&amp;logo=github&amp;label=Lint"></a>
  <a href="LICENSE"><img alt="MIT 라이선스" src="https://img.shields.io/github/license/JeffioZ/CandyKit?style=flat&amp;color=7C3AED"></a>
  <a href="https://github.com/JeffioZ/CandyKit/releases"><img alt="누적 다운로드" src="https://img.shields.io/github/downloads/JeffioZ/CandyKit/total?style=flat&amp;label=downloads&amp;color=0F9D7A"></a>
</p>

<p>
  <a href="https://github.com/JeffioZ/CandyKit/releases/latest/download/CandyKit-x64.exe"><img alt="64비트 Windows용 x64 다운로드" src="https://img.shields.io/badge/Download-x64-2658D6?style=flat&amp;logo=windows11&amp;logoColor=white"></a>
</p>

<p><a href="README.md">English</a> · <a href="README.zh-CN.md">简体中文</a> · <a href="README.zh-TW.md">繁體中文</a> · <a href="README.ja.md">日本語</a> · <strong>한국어</strong></p>

</div>

> [!NOTE]
> **v4.0: 시작 프로그램, 프로젝트 업데이트 및 섹션형 설정 파일**
> - **새 페이지:** **시작 프로그램**에서 시작 앱, 예약된 작업, Windows 서비스를 관리하고, **프로젝트 업데이트**에서 로컬 앱·폴더·저장소의 GitHub 릴리스/커밋을 추적하고 바로 다운로드할 수 있습니다(이후 업데이트에서 **Hosts 관리**, 선택형 **AI 할당량**, npm/Agent Skill 추적이 추가되었습니다). 메인 창 크기는 `900 × 580`입니다.
> - **v3.x에서 업그레이드:** EXE를 교체하고 실행하면 됩니다. 기존 평면형 v3 `config.toml`은 최초 실행 시 v4 섹션 형식으로 자동 마이그레이션되며 원본은 `config.v3.bak`으로 보존됩니다.
> - **구 IdleTrigger:** v3.0부터 CandyKit으로 이름을 변경했습니다(모바일 앱 CandyTick과 아이콘 및 색상 언어를 공유). v4에서는 IdleTrigger 시절의 데이터 폴더를 더 이상 마이그레이션하지 않으므로, 설정을 유지하려면 v3.x를 한 번 실행한 뒤 업그레이드하세요.

## 🖥️ 화면 미리보기

<p align="center"><sub>개요, 주간/야간, 컨텍스트 메뉴, 화면 HUD 미리보기(GitHub 라이트/다크 테마에 맞춰 자동 전환됩니다).</sub></p>

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/images/showcase-ko-dark.png">
    <source media="(prefers-color-scheme: light)" srcset="docs/images/showcase-ko-light.png">
    <img alt="CandyKit 개요, 주간/야간, 컨텍스트 메뉴, 화면 HUD 미리보기" src="docs/images/showcase-ko-light.png" width="100%">
  </picture>
</p>

<details>
<summary>더 보기: 전원, 자동 작업, 시작 프로그램, 프로젝트 업데이트 및 설정 (라이트 / 다크)</summary>

<p align="center"><sub><strong>라이트 모드</strong> · 전원 / 자동 작업 / 시작 프로그램 / 프로젝트 업데이트 / 설정</sub></p>
<p align="center">
  <a href="docs/images/power-ko-light.png"><img src="docs/images/power-ko-light.png" alt="전원 페이지 — 라이트" width="32%"></a>
  <a href="docs/images/tasks-ko-light.png"><img src="docs/images/tasks-ko-light.png" alt="자동 작업 페이지 — 라이트" width="32%"></a>
  <a href="docs/images/startup-ko-light.png"><img src="docs/images/startup-ko-light.png" alt="시작 프로그램 페이지 — 라이트" width="32%"></a>
</p>
<p align="center">
  <a href="docs/images/monitor-ko-light.png"><img src="docs/images/monitor-ko-light.png" alt="프로젝트 업데이트 페이지 — 라이트" width="32%"></a>
  <a href="docs/images/settings-ko-light.png"><img src="docs/images/settings-ko-light.png" alt="설정 페이지 — 라이트" width="32%"></a>
</p>

<p align="center"><sub><strong>다크 모드</strong> · 전원 / 자동 작업 / 시작 프로그램 / 프로젝트 업데이트 / 설정</sub></p>
<p align="center">
  <a href="docs/images/power-ko-dark.png"><img src="docs/images/power-ko-dark.png" alt="전원 페이지 — 다크" width="32%"></a>
  <a href="docs/images/tasks-ko-dark.png"><img src="docs/images/tasks-ko-dark.png" alt="자동 작업 페이지 — 다크" width="32%"></a>
  <a href="docs/images/startup-ko-dark.png"><img src="docs/images/startup-ko-dark.png" alt="시작 프로그램 페이지 — 다크" width="32%"></a>
</p>
<p align="center">
  <a href="docs/images/monitor-ko-dark.png"><img src="docs/images/monitor-ko-dark.png" alt="프로젝트 업데이트 페이지 — 다크" width="32%"></a>
  <a href="docs/images/settings-ko-dark.png"><img src="docs/images/settings-ko-dark.png" alt="설정 페이지 — 다크" width="32%"></a>
</p>

<p align="center"><sub><a href="docs/screenshots.md#한국어">전체 라이트/다크 갤러리 열기 →</a></sub></p>

</details>

## ✨ 주요 기능

| 기능 | 설명 |
| --- | --- |
| ⚡&nbsp;**절전 방지** | 다운로드, 렌더링, 백업, 원격 세션 중 자동 절전을 방지합니다. 30분 / 1시간 / 2시간 타이머 프리셋은 만료 시 자동 해제됩니다. |
| ⏱️&nbsp;**유휴 모니터링** | 키보드·마우스 입력이 일정 시간 없을 때 잠금, 절전, 최대 절전, 종료, 다시 시작 또는 디스플레이 끄기를 자동 실행합니다. |
| 🌗&nbsp;**주간/야간** | 고정 시각 또는 일출/일몰에 맞춰 Windows 라이트/다크 모드를 전환합니다. 24시간 일조 타임라인, 배경화면·커서 연동, 스누즈, 전체 화면 일시 중지, Windows 11 테마 복구를 지원합니다. |
| 🔁&nbsp;**자동 작업** | 프로세스, 일정, 잠금/해제, 절전 해제, 배터리 잔량에 따라 전원 상태나 시스템 동작을 자동화합니다. 편집 가능한 템플릿과 인라인 프로세스 선택기를 제공합니다. |
| 📂&nbsp;**컨텍스트 메뉴** | Win11 모던/클래식/COM/확장자별 메뉴를 읽기 전용으로 스캔·관리하고, **새로 만들기** 및 **보내기** 탭(기본값 복원 포함), 내장 확장 11종(경로/내용 복사, 해시, 차단 해제, 폴더 트리, 터미널, 소유권 가져오기 등)과 사용자 규칙을 지원합니다([영문 가이드](docs/user-guide.md#explorer-context-menu)). |
| ⌨️&nbsp;**화면 HUD** | **키보드** 알림(잠금 키 배지 + 4가지 스타일, 9분할 배치, 암호 입력창 자동 음소거를 지원하는 키 입력 HUD)과 **마우스** 찾기(왼쪽 Ctrl 두 번 누르기/마우스 흔들기로 실행하는 다중 모니터 스포트라이트). |
| 🚀&nbsp;**시작 프로그램** | 시작 앱(레지스트리 Run 키, 시작 폴더, 스토어 앱), 예약된 작업, Windows 서비스를 관리합니다. 관리자 권한이 필요한 변경은 대기열에 모아 한 번의 UAC 승인으로 일괄 적용합니다([영문 가이드](docs/user-guide.md#startup-management)). |
| ✨&nbsp;**AI&nbsp;할당량** | 기본 꺼짐. 로컬 CLI 자격 증명(읽기 전용) 또는 DPAPI 암호화 API 키로 Antigravity(`agy` CLI / 데스크톱 앱), Claude, Codex, Copilot, OpenRouter, DeepSeek의 남은 할당량, 초기화 시간, 오늘의 로컬 사용량 및 API 잔액을 확인하며, 활성화 시 홈과 트레이 메뉴에도 표시됩니다([영문 가이드](docs/user-guide.md#ai-quota)). |
| 📦&nbsp;**프로젝트 업데이트** | GitHub 릴리스/커밋, 전역 npm/pnpm 패키지, Agent Skill(`.agents\.skill-lock.json`)을 함께 추적합니다. 로컬 스캔 일괄 가져오기, Windows 파일 직접 다운로드 또는 터미널 업데이트, 트레이 알림을 지원합니다([영문 가이드](docs/user-guide.md#project-updates)). |
| 🌐&nbsp;**Hosts&nbsp;관리** | 로컬 규칙, 원격 URL 구독, 공개 DoH 도메인 조회를 지원합니다. 환경 단일 선택 및 규칙 중복 적용, 실시간 병합 미리 보기, IPv4/IPv6 개별 중복 제거, 시스템 원본 백업 및 기록 스냅샷, 휴지통, 변경 사항 일괄 UAC 적용(선택적 단일 파일 직접 쓰기 권한 허용), 트레이 내 전환 및 자동 DNS 캐시 초기화를 제공합니다([영문 가이드](docs/user-guide.md#hosts-manager)). |
| 🔄&nbsp;**자동 업데이트** | 백그라운드 자동 확인과 수동 확인을 지원하며, 승인 후 다운로드·SHA-256 검증·재시작을 자동으로 처리합니다. HTTPS 미러를 통한 다운로드 가속도 선택할 수 있습니다. |

**가볍고 독립적인 단일 실행 파일:** CandyKit은 Rust와 [`cpui`](https://github.com/DEEIX-AI/cpui)로 만든 네이티브 Windows 단일 EXE입니다. 5개 UI 언어(`English`, `简体中文`, `繁體中文`, `日本語`, `한국어`)를 지원하고 시스템 글꼴만 사용하며, 설치 프로그램, 백그라운드 서비스, WebView, 입력 시뮬레이션 또는 별도 런타임이 필요 없습니다. 모든 설정은 `%LOCALAPPDATA%\CandyKit`(포터블 모드에서는 EXE 옆 `data` 폴더)의 읽기 쉬운 TOML 파일에 저장됩니다.

> **이 프로젝트에 대해:** CandyKit은 작성자 개인의 소소한 Windows 작업 습관을 채우기 위해 AI의 도움을 받아 개발한 유틸리티입니다. 절전 방지, 주간/야간 테마, 컨텍스트 메뉴 정리, 시작 프로그램 관리, GitHub 업데이트 추적 같은 자잘한 요구를 하나의 단일 EXE에 모았습니다. 기능 구성과 기본값은 개인 취향에 맞춰져 있지만, 비슷한 필요가 있는 분들도 그대로 쓰거나 고쳐 쓸 수 있도록 MIT 라이선스로 공개합니다.

> **시스템 요구 사항:** 64비트 Windows 10 1607 / Windows Server 2016 이상(x64).

## 🚀 시작하기

1. **CandyKit-x64.exe**를 다운로드합니다.
2. 쓰기 가능한 폴더에 두고(제자리 자동 업데이트에 필요) 바로 실행합니다.
3. 트레이 아이콘을 **왼쪽 클릭**해 메인 창을 열거나 닫고(항상 위 고정 지원), **오른쪽 클릭**으로 주요 스위치와 타이머 절전 방지를 빠르게 전환하세요.

## 📚 문서

| 문서 | 내용 |
| --- | --- |
| 📖&nbsp;[사용 가이드 (English)](docs/user-guide.md) / [简体中文](docs/user-guide.zh-CN.md) | 기능 설명, 자동 작업, 시작 프로그램, 컨텍스트 메뉴, 프로젝트 업데이트, Hosts 관리, AI 할당량, 화면 HUD, CLI |
| 📝&nbsp;[설정 레퍼런스](CandyKit.example.toml) | 모든 TOML 필드 설명(중국어 주석) |
| 🎨&nbsp;[디자인 명세](DESIGN.md) | Mineral Cobalt 토큰, 레이아웃 및 모션 규칙 |
| 🛠️&nbsp;[개발 가이드](docs/development.md) | 아키텍처, 빌드, 검증 및 진단 스위치 |
| 🔒&nbsp;[개인정보 처리](docs/privacy.md) | 모든 네트워크 동작과 로컬 저장 데이터 |
| 🗂️&nbsp;[문서 목록](docs/README.md) | 전체 문서, 스크린샷 및 릴리스 체크리스트 |

## 🤝 크레딧

CandyKit은 [cpui](https://github.com/DEEIX-AI/cpui), [windows-rs](https://crates.io/crates/windows), [candypack](https://github.com/JeffioZ/CandyPack) 등 오픈소스 라이브러리를 사용합니다(전체 라이선스 목록은 앱 내 **설정 → 오픈소스 라이선스**에서 확인할 수 있습니다). 절전 방지 기능은 [NoSleep](https://github.com/CHerSun/NoSleep)에서 영감을 받았고, Windows 11 테마 복구는 [Auto Dark Mode의 DWM 새로고침 전략](https://github.com/AutoDarkMode/Windows-Auto-Night-Mode/blob/master/AutoDarkModeSvc/Handlers/DwmRefreshHandler.cs)을 참고해 독립적으로 구현했습니다. Hosts 관리 역시 [SwitchHosts](https://github.com/oldj/SwitchHosts)의 설계를 참고해 독립적으로 구현했습니다.

## 📄 라이선스

[MIT](LICENSE)
