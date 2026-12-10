# Windows x64 MSI：历史安装与卸载实测

对应[交付与验收契约 §4](../../../../docs/superpowers/specs/2026-12-06-clasho-delivery.md#4-windows-候选包与升级门槛)。这是独立的历史调试包验证，不是合并提交 `14f341d` 的 MSI，也不是发行或阅读器 P6 验收。

| 字段 | 值 |
|---|---|
| `gateId` | `MSI-LIFECYCLE` |
| `sourceCommit` | 未绑定干净提交；历史调试构建按产物摘要识别 |
| `releaseId` | `null` |
| 运行环境 | 获授权的全新 Windows x64 标准账户，使用机器已有的 WebView2 Runtime |
| MSI SHA-256 | `b54576c69febcbea651ee7cb12d517bf0f8a477fa9e850b4f3310a7b4c8cdad6` |
| 安装的 EXE SHA-256 | `c51661acdc237a46e644b1f299d20e389b98e8d6cc2ea74d0e44d17668136c3d` |
| 环境记录 | 2026-12-06（UTC）；未签名调试包、默认安装目录、禁止重启 |

| `caseId` | 预期 | 实际观测 | `result` |
|---|---|---|---|
| `per-user-install` | 只安装当前测试账户的产品，载荷、快捷方式和协议指向同一 EXE | 安装退出 `0`；读回当前账户注册和载荷摘要一致，快捷方式及 `clasho://` 指向已安装 EXE，没有自动启动 | `pass` |
| `uninstall-isolation` | 移除产品注册、文件和入口，保留共享父目录中的无关文件 | 卸载退出 `0`；已核对产品文件、注册、快捷方式和协议移除；无关文件逐字节保留 | `pass` |
| `cleanup` | 移除本次暂存副本、测试账户及档案 | 本次运行的清理回执均成功 | `pass` |

`evidenceRef`：[脱敏安装与卸载读回](./OBSERVATIONS.json)。保留下来的共享目录文件是在安装前放入的负对照；未以卸载退出码单独判定清理和隔离。

**未覆盖：** 安装器交互、安装后的应用启动和阅读行为、系统重启、升级与失败恢复、签名及正式发行。本报告不继承到新 MSI，也不放行任何完整发行门槛。
