<p align="center">
  <img src="../src/assets/icons/clasho-mark.svg" alt="合枢 Clasho 标志" width="88" height="88" />
</p>
<h1 align="center">合枢 Clasho</h1>
<p align="center"><strong>一个 Windows 窗口，管理 Agent、模型渠道、网络与本地文档。</strong></p>
<p align="center">Windows 优先 · 开发中 · <a href="../LICENSE">MIT</a></p>

[项目规格](../docs/superpowers/specs/README.md) · [快速开始](#快速开始) · [路线图](#路线图) · [提交反馈](https://github.com/zhuguang-ZFG/clasho/issues)

> [!NOTE]
> 当前提供开发源码，不是可安装的公开发行版。下列桌面功能在 Windows 调试构建上可用，尚未完成正式发行验收。

## 为什么做 Clasho

切换模型、检查渠道和排查代理出站时，不必在几个客户端间找同一条请求。Clasho 计划以 **Agent 工作台**为默认入口，沿着「Agent → 模型 → 渠道 → 出站」查看配置和实际请求证据。Agent 网关和网络代理状态分开显示；本地阅读不依赖两者。

## 当前状态

| 能力 | 进度 |
| --- | --- |
| Windows 桌面底座 | x64 调试构建已在临时账户实测启动、托盘运行及 MSI 安装和卸载。 |
| 本地文档 | Windows 同窗和[独立浏览器阅读器](../modules/document-reader/README.md)支持只读 PDF 与 Markdown、混合标签、目录、查找及同版位置恢复。仍待正式离线安装包验收。 |
| 原创工作台 | Agent、文档、设置三个主导航、Pi／OMP 默认提供商只读检查及「设置 → 工具与扩展」。Windows 支持本机会话、独立或共用工作目录、分屏、定向广播和进程清理。网络功能暂停；AgentGateway 与 Pi 本机接管继续开发和验证。 |

桌面开发版保留 Gemini CLI 额度查询，但不替 Gemini CLI 刷新登录；凭据到期后请先在 Gemini CLI 续期，再查询。

[查看界面原型源码](../docs/superpowers/prototypes/clasho-agent-diagnostics.html)（下载后在浏览器打开；所有状态和请求均为演示数据）。

## 快速开始

先克隆仓库：

```sh
git clone https://github.com/zhuguang-ZFG/clasho.git
cd clasho
```

### 运行浏览器文档阅读器

需要 Node.js 24 和 npm。从仓库根目录执行：

```sh
npm --prefix modules/document-reader ci
npm --prefix modules/document-reader run build
npm --prefix modules/document-reader run preview -- --base ./
```

打开终端给出的本机地址，选择 PDF、`.md` 或 `.markdown`。首次安装依赖需要联网；之后使用本地构建资源，不上传文档。[阅读器说明](../modules/document-reader/README.md)

### 构建 Windows 调试版

需要 Node.js 24、pnpm `10.12.3`、Rust `1.95`、MSVC C++ 工具链、Windows SDK 和 WebView2。从 x64 Developer PowerShell 执行：

```powershell
pnpm install --frozen-lockfile
npm --prefix modules/document-reader ci
pnpm typecheck
node node_modules/@tauri-apps/cli/tauri.js build --debug --target x86_64-pc-windows-msvc --no-bundle -- --locked
```

默认产物为 `src-tauri/target/x86_64-pc-windows-msvc/debug/clasho.exe`。这一步只构建，不启动或安装。开发构建仍继承部分上游首次启动行为；请用隔离 Windows 用户和测试数据验收，不要用现用客户端配置试跑。

## 路线图

1. 原创工作台：按 Agent、渠道、网络、请求与用量、文档、设置组织操作。
2. [桌面 PDF](../docs/superpowers/plans/2026-12-06-clasho-desktop-reader.md)与 [Markdown 阅读](../docs/superpowers/plans/2026-12-07-clasho-markdown-reader.md)：继续验收权限隔离、离线与候选安装包。
3. [连接与恢复验证](../docs/superpowers/plans/2026-12-06-clasho-phase0.md)：先在隔离环境验证初始化、同域出站、防重放和系统恢复，再进入真实 Agent 产品链。

## 贡献与许可

欢迎在 [Issues](https://github.com/zhuguang-ZFG/clasho/issues) 提交可复现的问题或设计建议。请写清平台、操作步骤和预期结果，不要上传密钥、实际代理配置或私人文档。

桌面底座源自 [CC Switch](https://github.com/farion1231/cc-switch/tree/73ce411e2c987dca21628678e731b947eb91b4b3)，保留原作者署名与 [MIT 许可证](../LICENSE)；[上游 README](../README.md) 仅供参考，不代表 Clasho 的功能或发行状态。独立浏览器阅读器使用 [PDF.js](https://github.com/mozilla/pdf.js)，依赖许可见相应项目与随构建收录的许可证文件。
