# Convia 公益站自动签到与书签导入

> **2026-12-10 暂停：** 公益站签到整体移出当前交付范围；本规格保留为恢复用契约，注册表继续为空，W 项不排期、不验收。同日实施代码（`src-tauri/src/welfare_checkin/`、`commands/welfare_checkin.rs`、工作台面板与前端 API）已删除，恢复时按本规格重写。

## 目标

在 Convia 工作台管理用户主动添加的 AI 公益/API 站点，并在用户启用后按本地时区每日执行签到，汇总签到状态和站点额度。用户可从 Chrome 书签中选择文件夹导入站点候选，避免手工复制链接。书签导入只发现 URL，不读取 Chrome 登录态、Cookie、密码或浏览历史。

首版交付的是**站点适配器框架、书签候选导入、调度与状态模型**。没有经许可、安全和协议核验的站点适配器时，不能对候选站点发起签到。项目导航页或别的产品签到脚本不能冒充通用兼容性。

## 产品边界

- 公益站作为独立的“额度与签到”功能面，不属于 NewAPI 托管实例的初始化流程。NewAPI 管理员签到插件只用于相应 API 服务端，不构成客户端公益站连接器。
- 只有用户主动选择 Chrome 的 Chromium Bookmarks JSON 文件后才解析 URL、标题和文件夹层级；首版不扫描 Chrome Profile 数据目录，Netscape HTML 导入暂不支持。
- 导入只生成未启用的站点候选。规范化 URL、拒绝 `javascript:`、`file:`、非 HTTP(S)、含凭据 URL、localhost/私网地址；去重按规范化 origin。导入不会访问站点、登录、签到或开始调度。
- 每个 connector 是经过审核、版本固定的本地适配器实现，不执行站点下发的 JavaScript、网页脚本或任意用户脚本。只能访问该 connector 声明的精确 HTTPS origin 和路径范围；禁用跨域重定向及不必要的代理回退。
- 站点授权逐站保存。优先使用公开 API token/OAuth；仅在该站协议明确支持且经审查时保存站点专用 session credential。凭据使用 Windows Credential Manager 或平台安全凭据库，密钥不写入普通配置、书签、日志、命令行、环境变量或导出备份。
- 禁止绕过验证码、MFA、速率限制、付费墙或站点访问控制。出现 CAPTCHA/MFA/重新授权时，该站进入 `needs_user` 并暂停签到，提示用户在站点官方流程处理。

## 每日调度语义

- 自动签到默认关闭；用户必须逐站启用。启用时显示站点 origin、授权类型、下次执行时间和调度时区。
- 默认每天本地时间 **09:00** 执行，用户可逐站调整时刻和系统时区。遇到夏令时不存在的本地时间，顺延到该日期第一个有效时刻；重复的本地时间取第一次出现。仍按本地日历日计算“一天一次”，持久化 `site_id + local_date + attempt_id` 幂等键。系统时间回拨、进程重启或重复触发不能在同一站点同一当地日期重复签到。
- 调度只在 Convia 正常运行或托盘运行时执行，不安装隐藏 Windows Task Scheduler、服务或守护进程。应用启动后对启用站点补跑当天尚未执行的一次；不会补跑过去多天。
- 每站最多一个进行中请求；单次请求超时 15 秒，最多 2 次尝试（含首次），并遵守 `Retry-After`。adapter 必须声明操作幂等性；只有服务端明确支持幂等键或传输层能证明请求未发送时才允许一次重试。交付结果未知时不重放签到请求。
- 状态枚举：`disabled`、`scheduled`、`running`、`succeeded`、`already_checked_in`、`needs_user`、`rate_limited`、`failed`、`unsupported`。界面显示最近一次结果、下次本地执行时间和不含秘密的错误类别。

## Chrome 书签导入

提供文件选择器，让用户选择具体 Chrome Profile 下的 `Bookmarks` JSON 文件；不自动探测或扫描 profile。预览列出标题、origin、书签文件夹、是否已有连接器和 URL 拒绝原因。用户勾选后才新增候选，且所有新增候选初始为未授权、未启用。

预览/解析纯本地完成，不发网络请求。处理恶意 JSON/HTML 深度和体积限制、超长标题/URL、重复链接、循环/异常节点和文件替换；不回显查询串中的 token/password，报告中仅显示 origin 和脱敏路径。

## GitHub 参考项目

2026-12-08 公开 GitHub 搜索发现：

- [`panxunying/ai-coding-welfare`](https://github.com/panxunying/ai-coding-welfare)：MIT，公益站/免费额度目录，描述包含签到信息；更像站点发现目录，不是通用客户端签到协议。
- [`wynx1123/ai-welfare-hub`](https://github.com/wynx1123/ai-welfare-hub)：静态公益站目录/探活；搜索元数据未显示许可证，暂不复用代码。
- [`HSOS6/astrbot_plugin_newapi_checkinapi`](https://github.com/HSOS6/astrbot_plugin_newapi_checkinapi)：New API 服务端签到插件，AGPL-3.0；它不是面向任意公益站的桌面客户端适配器。
- [`MY-Final/opencode-kunrouter-auth`](https://github.com/MY-Final/opencode-kunrouter-auth)：MIT，针对 KunRouter/OpenCode 的站点插件；可能作为单站适配器参考，不可视为通用协议。

以上来自仓库搜索元数据与描述，尚未完成源码/依赖/站点条款审计。首版不直接嵌入这些项目；复用代码前须固定提交、审查源码和传递依赖、确认许可证及目标站条款，并做连接器逐站安全评估。GitHub Search API 的内容接口当前未授权，因此本规格不宣称已检查仓库实现细节。

## 模块与测试

1. `BookmarkImporter`：解析导出的书签结构并输出候选/拒绝记录；纯函数测试格式、origin 规范化、危险 scheme、凭据 URL、私网地址、重复项和超限输入。
2. `SiteConnectorRegistry`：只装载随包固定的审核 adapter；验证 ID、版本、精确 origin、允许操作和 credential reference 类型；不支持脚本插件。
3. `CheckinScheduler`：抽象时钟、时区与持久化幂等 store；测试时区跨日/夏令时、重复事件、重启补跑、并发互斥、速率限制和未知结果不重放。
4. `CredentialVault`：以平台安全存储实现；测试锁定/不可用/删除失败时 fail closed，不回退明文。
5. `CheckinWorkbench`：书签导入预览、逐站授权状态、自动签到开关、最近结果和停用；没有已审核适配器的站点保持 `unsupported`，不提供通用任意 URL 登录表单。

站点元数据、启用状态、运行记录和幂等键存放于 Convia 私有本地数据目录；不进入账号云同步或普通设置备份。删除连接时先禁用调度，再删除凭据；凭据库删除失败时保留 `pending_cleanup` 并持续提示，不得报告已完全删除。日志不记录凭据、Cookie、完整 URL 查询参数或签到响应正文。

安全传输要求：每次连接及每次重定向都校验目标域名和 DNS 解析结果；拒绝 loopback、私网、link-local、未指定、组播及保留地址。验证后的解析地址必须用于该次连接，TLS 仍按原始站点主机名校验；禁止跨 connector origin 重定向，禁止系统代理失败后直连回退。测试覆盖公网域名解析为私网地址、重定向到本地管理地址和请求中 DNS 改变。

验收以本地解析/状态机/凭据库替身测试、真实 Windows 安全存储测试、每个已启用站点的授权测试和真实网络请求证据分层记录。合成 connector 测试不能将任何站点标成可用。

## 站点连接器准入（W-14 前置）

`W-14` 的“已审核站点”指单个 connector 通过本节全部检查，且检查记录落盘。缺任一项即不装载、保持 `unsupported`；本节不预设任何具体站点，首版注册表继续为空。

| 检查项 | 必须记录的内容 | 未通过时 |
|---|---|---|
| 站点身份 | 二级域与全部凭据／签到端点的精确 origin；跳转链出现其他 origin 即拒绝 | 不装载 |
| 条款与授权 | 站点条款、robots 或服务说明中与自动化签到相关原文的摘录、链接与抓取日期；存在禁止条款即拒绝 | 不装载 |
| 凭据 | 仅由用户逐站授权后写入平台安全存储；不落配置文件、日志或诊断；Cookie 只保留该 origin | 不装载 |
| 请求形态 | 固定方法、路径、头、超时、重试次数与速率；DNS pin 之后仍核对 SNI／Host；不执行站点脚本 | 不装载 |
| 数据最小化 | 只解析签到所需字段；不保存正文、设备指纹或第三方标识 | 不装载 |
| 失效识别 | 登录失效、验证码、限流与页面改版的判定条件，以及停用行为（保持 `unsupported`，不重试爆破） | 不装载 |
| 版本固定 | connector 源码、依赖锁与站点契约样本的 SHA-256；站点改版后旧 connector 不得继续静默适配 | 不装载 |
| 复核 | 审核人、日期、结论与反例样本；站点改版或凭据语义变化后重审 | 不装载 |

记录写入 `evidence/welfare-checkin/SITE-ADMISSION/<site-id>/<run-id>/`，至少包含 `REPORT.md`（逐项结论与反例）与 `admission.json`（站点、origin、connector 版本、样本摘要、审核人与日期）。目录缺失或任一项未通过时不得注册该 connector，`W-14` 也不开始计数。

## 首版明确不包含

- 自动导入 Chrome profile、Cookie、密码、登录态或书签以外的浏览器数据。
- 任意 Python/JavaScript 签到脚本、社区脚本热加载、跨域跳转、代理绕过、批量并发签到。
- 无人值守处理验证码/MFA，或绕过站点条款和速率限制。
- 在用户退出应用后后台常驻/计划任务运行。
- 未完成「站点连接器准入」的真实公益站适配器。

## 证据与运行记录

框架层的可复验结果见[`evidence/welfare-checkin/WELFARE-FRAMEWORK/20261210T114413Z/`](../../../evidence/welfare-checkin/WELFARE-FRAMEWORK/20261210T114413Z/REPORT.md)（`gateId` `WELFARE-FRAMEWORK`）：`cargo test --lib welfare_checkin` 58 passed / 1 ignored（该 ignored 项为真实 Windows Credential Manager 往返，已用 `--ignored` 单独运行并通过），前端 3 文件 21 用例通过，8 个 locale 的 81 个文案 key 一致。

仍未验证且不得替代：`W-14` 已审核站点授权与幂等签到、`W-15` 活体网络与 DNS pin 观测、`W-16` 安装候选上的面板／托盘交互、`W-17` 书签导入期间的外连计数。没有通过「站点连接器准入」的 connector 时，上述四项只能保持 `unverified`；本规格不据此宣称任何站点可用，也不宣称「额度」能力。
