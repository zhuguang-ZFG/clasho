# Windows 阅读器生命周期：Clasho `14f341d`

本次是固定调试 EXE 的桌面观测。**P4 整项仍为 `unverified`**：下表只确认实测路径，不替代安装版、完整生命周期或其他产品门槛。

## 候选身份

| 字段 | 值 |
|---|---|
| `sourceCommit` | `14f341d3405dd5c8728b19e7d1b798237a3403c3`，源码树 `ae3ebfbddc070819f91fba214734889517812aa1` |
| `releaseId` | `null` |
| 平台与架构 | Windows x64，OS build `26200`，窗口 DPI `120`（125%） |
| 构建入口 | 固定 Tauri CLI：`build --debug --target x86_64-pc-windows-msvc --no-bundle -- --locked` |
| 依赖锁 SHA-256 | Cargo `4f0f3023349b5539387ca560da5910da41795addf42eb80189c80327a0ef4850`；pnpm `ff6290edc74336594ba8adf4739fbb77df92fbad7cad779bd72cded1db9bc0d4`；阅读器 npm `9f199d23661bb3c22db99de8ad3f38f3a7d3165d9c36e2f2f48f4d1758fb96f3` |
| EXE SHA-256 | `4cd9a6683b96010196c2882d301c461e3ea14aca7c65bf2b0331153fec308140` |
| 运行环境 | 获准的一次性 Windows 标准账户、全新本地与漫游配置、合成 PDF 与 Markdown；WebView2 具体版本未采集，未启动 Agent |
| 结束时刻 | `2026-12-07T17:06:11.017Z`（脱敏运行记录写入时刻） |

## 实测用例

| `caseId` | `expected` | `observed` | `result` |
|---|---|---|---|
| `mixed-tabs` | 原生选择两种文档；切回 PDF 时保留页码 | PDF 两页均显示预期文字；打开 Markdown 后切回 PDF 仍显示第二页 | `pass` |
| `focus-round-trip-search` | 搜索框按 F6 到主导航，Shift+F6 回搜索框；不撤销文件 | UI Automation 分别观测到两次焦点落点；往返后两个文件仍拒绝重命名 | `pass` |
| `close-one-tab` | 关闭 Markdown 后允许改名；另一份 PDF 不释放 | Markdown 标签消失并可重命名；PDF 仍拒绝重命名 | `pass` |
| `navigate-and-reopen` | 离开「文档」释放剩余文件；重进不自动重新授权 | 离页后 PDF 可重命名；重进显示选择器入口，没有先前两份文件的标签 | `pass` |
| `tray-after-unmount` | 阅读器离页后主窗可收进托盘、唤回及正常退出 | 实际窗口隐藏并恢复；托盘面板标题为 `Clasho`，退出码 `0`，Explorer 不再报告该托盘注册 | `pass` |

**证据引用（`evidenceRef`）：** [脱敏运行观测](./OBSERVATIONS.json)。重命名的正对照是在授权之前可改名，使用同一文件打开时失败，撤销后再次成功。运行后核对一次性账号、档案、暂存副本与候选进程都已移除；未安装 MSI、未修改网络或系统 DPI、未重启。

## 未覆盖与放行

以下仍是 `unverified`：阅读器保持挂载期间的托盘唤回；轻量模式进出；队列满或迟到回执时的撤销与额度释放；空页、工具栏、模态及旧代际的完整键盘矩阵；真实 Windows 150% 与跨屏；候选压力阈值、离线和安装运行。不能把离页后的托盘退出当作活动阅读器会话退出的证据。

`task_verify run` 返回 `project-or-git-baseline-unavailable`，未执行已配置检查。P4 及 P1–P6 不放行；更换源码、锁文件、候选摘要或环境后，应按受影响场景重验。
