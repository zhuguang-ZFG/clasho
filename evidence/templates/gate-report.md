# 门槛报告模板（脱敏）

> 复制到对应 `evidence/<track>/<gateId>/<run-id>/REPORT.md` 后填写。未跑用例保持 `unverified`，不要删字段。

## 候选身份

| 字段 | 值 |
|---|---|
| `sourceCommit` | |
| `releaseId` | （非发行候选填 `null`） |
| 平台 / 架构 | Windows x64 |
| 构建入口 | |
| 锁文件摘要 | |
| 产物 SHA-256 | |
| Windows / WebView2 / Agent 版本 | |
| 配置代际（脱敏） | |

## 门槛

| 字段 | 值 |
|---|---|
| `gateId` | 例如 `P0-2` / `PI-PREVIEW` / `P3` |
| 计划或规格锚点 | |
| 运行环境 | 隔离 VM / 干净账户 / … |
| 操作员 | |
| 开始 / 结束（Asia/Shanghai） | |

## 用例

| `caseId` | `expected` | `observed` | `result` | `evidenceRef` |
|---|---|---|---|---|
| | | | `unverified` | |
| | | | `unverified` | |

`result` 仅允许 `pass` / `fail` / `unverified`。

## 负对照

| 断言 | 仪器正向证明 | 本用例对照 | 结论 |
|---|---|---|---|
| | | | |

## 失效与未覆盖

- 本跑次未覆盖：
- 变更后需重验：

## 汇总

- pass:
- fail:
- unverified:
- 是否主张放行该 `gateId`：否（默认）
