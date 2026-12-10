# Clasho 验证夹具约定

本目录存放**验证源码、输入锁、补丁与实验脚本**的约定位置，与 [`evidence/`](../evidence/) 中的脱敏报告分离。

## 与计划的对应

| 计划 | 约定路径（相对本仓库根或计划所述 VM 根） | 说明 |
|---|---|---|
| [阶段 0](../docs/superpowers/plans/2026-12-06-clasho-phase0.md) | `validation/phase0/` | `inputs.lock.json`、补丁、`lab.py` / `origin.py`、各 `test_*.py`、`network_recovery.ps1` |
| [首条 Pi 桌面预览](../docs/superpowers/plans/2026-12-07-clasho-pi-desktop-preview.md) | `validation/pi-desktop-preview/` | 计划落地后创建；未实现前不要假装已有夹具 |
| [桌面阅读器](../docs/superpowers/plans/2026-12-06-clasho-desktop-reader.md) | 以桌面工作树内受审测试为准（如 `document_reader::tests`） | 产品证据仍写入 `evidence/desktop-reader/` |

当前若子目录尚未创建，表示夹具**未入库**，对应计划任务保持未完成。

## 规则

1. 新增或修改断言、执行入口、夹具或策略须先审查；不能自行纳入当轮 `task_verify` 通过结果。
2. `task_verify run` 未实际覆盖的检查记 `unverified`，不得改写成成功。
3. 实验私密日志、凭证、请求正文不进入本目录的可审查副本；可审查摘要进 `evidence/`。
4. Windows 系统代理 / TUN / 强杀等只在授权隔离 VM 执行，不在宿主用户环境演练。
