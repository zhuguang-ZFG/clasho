# Convia PDF 阅读体验：2026-12-08

已实现并验证连续阅读、单页切换、缩放／旋转、折叠目录、跟随当前页的缩略图、搜索清除及紧凑工具栏。工作台阅读区占满可用内容区。此次是本地调试候选的功能验收，P1–P6 发行门槛仍按原计划分别验收。

## 候选

- 产品工作树 `.worktrees/clasho-public`，分支 `feat/clasho-workbench`，基线 `aa7c6c1e87a2c0138327bd5225dd916372c2c278`，含未提交改动；基线提交不能单独代表此次候选。
- Windows 11 build 26200，x64；WebView2 `158.0.4370.61`，实际 `devicePixelRatio = 1.25`。
- Tauri `build --debug --no-bundle -- --locked`；EXE SHA-256 `80afe75c9ef35c2c24e81617883e0d6d103cc115859343d7b6476fb3dc512c72`。
- [身份清单](./IDENTITY.json)记录依赖锁、实际源码、随包阅读器输入及合成文件摘要；未变更依赖锁或阅读器 ACL。
- 应用配置使用 `CC_SWITCH_TEST_HOME` 指向本次 validation 目录，WebView2 使用本次专用 profile；在当前 Windows 用户下运行，历史索引沿用产品的每用户 Credential Manager 机制。不是一次性 Windows 账户验收。未打开真实用户文档、启动 Agent、改系统网络、DPI 或文件关联。

## 实测结果

| 范围 | 结果 | 证据 |
|---|---|---|
| 浏览器交互 | 21 / 21 通过 | [逐项结果](./browser-results.json)、[运行脚本](./acceptance.py) |
| 迟到身份与键盘滚动 | 通过；身份完成前后滚动位置均为 854，未恢复旧的第 15 页 | [结果](./delayed-history-result.json)、[运行脚本](./delayed-history.py) |
| Windows 原生文件与阅读 UI | 14 / 14 通过 | [逐项结果](./native-results.json)、[运行脚本](./native.py) |
| 前端类型检查 | 通过 | [日志](./typecheck.log) |
| 既有 CI 工作流测试 | 32 / 32 通过；Node、Git Bash、gh 已能在子进程中使用 | [日志](./ci-tools.log) |
| 原生文件边界单元测试 | 5 / 5 通过 | [日志](./rust-tests.log) |
| 锁定依赖安装与构建 | `pnpm install --frozen-lockfile`、浏览器模块、Windows 调试 EXE 全部成功 | [安装](./install.log)、[浏览器构建](./browser-build.log)、[权威模块构建](./authority-browser-build.log)、[原生构建](./native-build.log) |

浏览器覆盖连续滚动、目录跳页、侧栏收起期间跨组缩略图、720/520px 重排、英文和中文搜索／Escape、旋转／缩放／模式切换、多标签、同版恢复、内容替换、历史清空、密码重试／取消、扫描件、损坏文件、关闭 120 页文档及 12 标签限额。观测期间页面异常为 0、外部请求为 0；这只是浏览器观测，不代替 Windows 断网门槛。

Windows 使用实际原生选择器和当前嵌入资产，覆盖 PDF 首次渲染、目录／缩略图、中文搜索、缩放／旋转／阅读方式、独立标签、Markdown 混合标签、错密／正确密码、扫描件、损坏文件、关闭释放及位置恢复。打开 PDF 时重命名被拒，关闭和离页后同一文件均可重命名；重新进入显示空阅读页，没有自动重新授权。调试进程正常退出，退出码 0。

实际挂载区为 `1056 × 646` CSS 像素，子阅读页 `innerWidth × innerHeight` 同为 `1056 × 646`，DPR 1.25。下图由同一次运行的主页面与子阅读页截图按实际挂载矩形合成，便于查看同窗布局；不是系统桌面截图。

![同窗阅读布局](./native-workbench-reading.png)

[浏览器宽窗](./after-reading.png) · [窄窗](./after-narrow.png) · [窄窗抽屉](./after-drawer.png)

## 修复与剩余门槛

异步渲染不再覆盖正在编辑的页码；跳页后先同步 PDF.js 位置再缩放。旋转保留当前页。缩略图在侧栏隐藏时也更新当前分组。键盘滚动会取消待恢复历史，避免迟到摘要抢回位置。损坏文档提供可见的重新选择入口。

未覆盖：原生拖放、可信 F6 全矩阵、150% 与跨屏、主页面／错误源／旧代际派发计数、传输压力、托盘／轻量模式全矩阵、断外网与进程外连计数、签名安装包、无开发工具环境及 SumatraPDF 性能对照。独立复核发现的两项交互问题已修复并回归；新增诊断用例不冒充操作员已审查的固定基线。

当前执行环境没有 `task_verify` 命令，工具目录和项目中也未发现其执行入口；调用 `task_verify run` 返回 `CommandNotFoundException`。它是操作员验证入口，不能安装同名未知包或创建替代成功脚本。该门槛保持未验证，不影响上表独立测试的实际结果。Rust、Node、Git Bash、gh 均已就绪，不再列为环境阻塞。
