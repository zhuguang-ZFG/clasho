# Convia 工作台界面契约：布局、状态与操作身份

> 状态：目标契约。开发分支已有四区导航、八组设置目录、Pi／OMP 默认提供商及模型只读检查、兼容入口，以及工作台和托盘共享的原生构建能力快照。设置中未实现的后端、迁移等能力仍明确不可用；网络代理与公益签到的界面入口已于 2026-12-10 移除；运行状态、首次接管引导和阅读器仍按本规格验收。
>
> 关系：[项目总规格](./2026-12-06-clasho-design.md)定义业务与放行边界；[Windows 原生阅读器契约](./2026-12-06-clasho-native-reader.md)拥有文件与 ACL 契约。本文拥有窗口、导航、托盘、只读状态、操作展示和工作台侧挂载接口。

## 1. 目标与边界

- 保持一个安装包、一个主窗口、一个托盘和一套设置。主窗口不是多个旧客户端的并排容器。
- 默认进入 Agent 工作台，导航固定为「Agent」「渠道」「文档」「设置」。没有仪表盘首页，也不按旧软件名称分一级菜单。
- 2026-12-10 起「网络」「请求与用量」暂停并移除：导航项、顶条网络状态、托盘网络行、设置分组与面板均已删除，前端 API 与文案一并删除。恢复时按本节契约重新实现，不以残留界面计入验收。
- 这是原创工作台，不是 CC Switch 的换皮：主导航、状态模型和操作单位重新设计；既有工作流只在「设置 › 工具与扩展」保留明确入口，字段和保存语义沿用现有实现，不把兼容入口伪装成新产品能力。
- 首屏只读：打开工作台、切页、展开详情不写入配置、不启动阅读资源、不改变网络。所有写入必须对应一次可追踪的操作。
- 顶条只保留 Agent 网关一个状态；网络代理暂停后不再有独立状态位，将来恢复时不得与网关合并成同一个开关、同一颗绿灯或同一句「已连接」。
- 界面只展示有依据的事实。加载中、未观测、不可用、已停用、已保存、已验证、已确认是不同状态；没有证据时显示未知，不用零、绿色或默认值填补。
- 阅读器的文件授权和命令 ACL 由原生层负责；工作台前端只负责挂载区域、布局、生命周期和焦点，不承担权限判断。

首批实现复用 `get_pi_current_state()`／`get_omp_current_state()`，仅在用户点击「读取配置」时读取所选客户端的默认提供商及模型。Pi 读全局默认项，OMP 读 `modelRoles.default` 并保留模型 ID 中的斜杠；这不是运行中进程的有效模型或真实路由证明。只有该客户端本次成功读回的数据可显示；模型缺值、空白或读取失败为「未确认」，可重读。切换客户端不派发读请求，迟到结果只归原客户端，任何读回都不标记路由已验证。托管 Agent 网关和 Mihomo 在此构建均明确不可用，既有兼容路由不能作为它们的就绪证据。兼容工具按需进入，离开编辑中的工具仍需确认；原有可选价格同步不在工作台首屏启动。

## 2. 窗口、导航与视觉结构

| 区域 | 内容 | 约束 |
|---|---|---|
| 窗口顶条 | 品牌标志、当前区域标题、Agent 网关状态、Windows 窗口按钮 | 顶条是拖动区；状态占一个可读标签。 |
| 左侧导航轨 | 四个固定入口；展开显示文字，收起显示图标与可访问名称 | 顺序和默认项固定；不支持的功能仍显示，但标注原因；暂停的入口不显示。 |
| 页头 | 区域标题、一句当前范围说明、主操作、必要的上下文选择器 | 主操作只有一个；破坏性操作不使用主按钮位置。 |
| 主区 | 列表与详情、页签、表单、请求或阅读内容 | 窄窗口下列表与详情分成两页，不压缩成不可读的双栏。 |
| 通知层 | 影响范围提示、冲突、恢复入口 | 不用 toast 承载需要用户处理的状态；关闭后仍可从对应页面找回。 |

- 状态标签必须同时包含文字、图标或形状差异；颜色只作辅助。Agent 网关可显示「就绪」「处理中」「已停用」「不可用」「未确认」及原因。网络代理恢复后须有独立状态位，不能把网络异常写成 Agent 重新接管。
- 视觉以墨绿为基础色，使用品牌折线标志；工具身份靠图标和名称区分，不按旧客户端给整页换肤。明暗主题跟随系统，高对比度模式使用系统颜色。
- 设置是导航中的独立入口；进入设置后主区换成设置目录与面板，导航轨保留，返回工作台时恢复原区域和列表位置。
- 默认窗口 `1120 × 700` DIP，正常最小 `720 × 480` DIP；记住上次尺寸，恢复和跨屏时按当前工作区逐轴收缩。若工作区比正常最小尺寸还小，按该轴可用尺寸降低系统窗口最小值；内容保持单栏和纵向滚动。Windows 缩放改变物理尺寸，不改变逻辑断点。

### 2.1 响应式布局

| 内容宽度（DIP） | 布局 |
|---|---|
| `≥ 1200` | 导航轨 + 列表 + 详情三栏；详情可同时显示摘要与一个编辑区。 |
| `880 – 1199` | 导航轨收起为图标轨；列表与详情两栏，详情宽度优先。 |
| `< 880` | 单栏。列表是索引页，详情是独立页；返回保留筛选、滚动位置和选中项；目录、缩略图、筛选项用抽屉。 |

- 表格在窄栏改为逐行卡片，不隐藏列；被截断的名称、模型或策略必须在可访问名称或详情中可读。
- 详情页必须有可见的返回入口和页标题；用浏览器式历史或窗口返回键都能回到列表。
- 「文档」的阅读工具栏在阅读器内部换行或收进更多菜单；工作台不绘制覆盖阅读内容的浮层。

## 3. 首次启动与引导

首次启动只提供三个显式起点，不预选、不自动执行：

| 起点 | 行为 | 不做什么 |
|---|---|---|
| 全新配置 | 创建 Convia 托管后端、独立数据目录和受保护的管理员凭证；网络模块保持停用。 | 不修改系统代理、不启用 TUN、不接管任何 Agent。 |
| 连接现有 NewAPI | 用户输入地址并确认证书身份；分别探测管理与模型调用能力。 | 缺少哪项只禁用对应能力；不提权、不初始化、不停止外部实例。 |
| 预览导入现有数据 | 用户显式选择来源目录或文件；只读列出可迁移项、重复项、冲突和不支持项。 | 不自动读取或迁入用户现有 CC Switch 数据，不注册 `ccswitch://`，不就地改写旧数据。 |

- 引导步骤固定为「选择起点 → 核对影响 → 应用并检查」。「核对影响」展示将写入的位置、会创建或改动的对象、不会触碰的旧程序和系统设置；导入必须展示脱敏差异。
- 所有写入使用同一个操作身份；取消预览不产生写入，应用失败停在同一页并显示已撤销或待处理的步骤。外部修改使预览失效时拒绝应用并要求重新预览。
- 可以跳过引导进入工作台。未配置的网关显示「未配置」「不可用」或「未确认」，不能显示绿色就绪。网络暂停期间不显示网络状态。文档能力独立依赖随包资源与本机平台，不因跳过引导或未启动网关而禁用。引导可从设置重新进入。
- 引导完成只表示步骤已执行并读回，不表示 Agent 已验证；真实客户端验证仍在 Agent 页面单独进行。

## 4. 功能界面

各页面共享同一状态语义和操作身份；下列只定义界面职责与可观察行为，模型、权限和请求交付细节以设计稿为准。

### 4.1 Agent

- 首屏左侧按「工具 + 配置档」列出 Agent，显示工具图标、配置档名、当前模型或角色、接入状态、是否需要重载。Pi 与 OMP 不合并成一个「已接管」总数。
- 右侧详情显示实际接入方式、所选模型或角色、路由版本、后端实例、最近一次真实验证及其请求标识；不显示 caller key 或文件中的凭据。
- 操作：选择模型、预览并接管、从真实客户端验证、恢复原配置。Pi 只涉及自有 provider 与默认项；首版 OMP 只改明确选中的 `modelRoles.<role>`，备用链及其他角色只读展示，不在同一操作写入。
- 已保存但未验证时显示「已保存，待验证」并给出重载提示；真实请求通过后才显示「已验证」，且只对应当前配置档、路由版本和后端实例。保存、节点测速、渠道探测和试请求都不能升级为已验证。
- 存在待恢复、外部冲突或旧进程占用时，详情显示实际读回值、未恢复项和下一步；不提供静默覆盖，不把旧进程当作本次配置。

### 4.2 渠道

> 截至 `a107cd0` 的主分支源码基线包含外部实例的只读渠道、模型与近 7 天用量，以及托管渠道的列表、启用、停用和删除操作。新增与普通字段编辑（名称、类型、分组、模型映射、Base URL）作为后续切片实现，试请求不计入该基线。令牌引用的展示与重绑均需要独立的凭据引用与保管契约，当前均未提供；各项运行能力仍须按固定候选和实测证据验收。
- 列表显示渠道名、模型、健康状态、出站策略和用量；健康探测、手动试请求、真实 Agent 请求分开标注，不能互相替代。
- 详情编辑模型映射、分组、名称、类型和 Base URL；令牌引用的展示与重绑都需要可验证的凭据引用与保管契约，契约未定前不展示令牌状态，也不提供重绑写入口。打开「试请求」不发送请求；打开、切换模型或取消预览都保持零上游请求。
- 停用渠道或吊销令牌前，列出已知受影响的 Agent 和角色；确认项说明新请求与在途请求的不同影响，不承诺撤销已发生用量。
- 托管与外部实例分别标注能力。外部实例缺少试请求、管理或模型调用能力时，对应按钮禁用并给出原因；不把外部实例伪装成受管实例，不用管理凭证替代推理授权。

#### 4.2.1 受管渠道的令牌引用与重绑

- 渠道上游密钥只由 NewAPI 保存。Convia 不持久化密钥正文，不生成或记录密钥哈希；日志、诊断、操作账本和 pending intent 都不包含密钥。
- 受管渠道视图带非秘密的 `keyRef` 与 `keyConfigured`：`keyRef` 是 Convia 在首次设置或每次更换密钥时生成的随机引用（UUID），`keyConfigured` 表示当前是否有密钥。界面显示 `keyRef` 的短引用和「已配置／未配置」状态。
- 首次创建渠道时，密钥正文只进入创建请求，同一请求携带新生成的 `keyRef`。创建重放只按 client token 与 `keyRef` 读回，不再需要密钥。
- 更换密钥与普通字段编辑分开，是独立的显式操作：
  - 用户重新输入密钥；前端生成新的 `keyRef`。操作身份绑定 `channelId + keyRef`，密钥正文只进入该次 apply 调用，不进入操作账本或持久化的 pending intent。
  - 后端先比较已存 `keyRef`：相同即本操作已应用，直接返回读回视图，不再需要密钥；不同则在同一个事务里更新 key 与 keyRef，并读回。
  - 回执丢失时先按 `keyRef` 读回：匹配即完成；不匹配且没有新密钥时返回 `key_required`，由用户重新输入密钥并用同一个 operation 重试。无法重新输入时保持「结果未确认」，并锁定新的密钥更换操作。
- 删除渠道同时删除密钥和 `keyRef`；Convia 不保留副本。普通字段编辑不触碰 key、keyRef 或 keyConfigured。

### 4.3 网络（暂停，界面已移除）

> 2026-12-10 暂停：导航项、顶条网络状态、托盘网络行与设置分组已删除。以下为目标契约，恢复时重新实现后验收。

- 页首显示当前网络档案及版本、路由模式、系统代理实际值、TUN 实际值和恢复组件状态；「已配置」不等于「已生效」。任一子项未知时显示未知，不显示「关闭」。
- 四个页签固定为「订阅与配置」「策略组与节点」「规则与 DNS」「连接」。订阅刷新状态、节点测速状态和模型测试状态分开显示，不复用同一个进度或成功标记。
- 刷新失败保留上次可用配置，显示上次成功时间和失败原因，不清空节点；切换路由模式、系统代理或 TUN 前展示影响的应用、连接和恢复范围。
- 策略组和节点显示配置策略与实际出口的区别；没有连接级证据时，节点只能标「配置策略」或「未归因」，不能把当前选中节点说成请求实际出口。

### 4.4 请求与用量（暂停，界面已移除）

> 2026-12-10 暂停：导航项与面板已删除，以下为目标契约；恢复时按本节验收。

- 「AI 请求」和「网络连接」是两个视图，不合并为一张表。AI 请求按 Agent → 模型 → 渠道检查；网络连接按规则 → 策略组 → 节点检查。
- 只有可证实关联时才联动；否则明确标注「未归因」。缺失的用量、上游模型、渠道或节点显示未知，不补零，不用时间接近或同域名推断。
- 请求详情提供到对应渠道、策略或网络页的入口；无法确认渠道时不把用户引向重新接管 Agent，网络出站失败不伪装成网关失败。
- 用量以 NewAPI 回执为计费口径；界面显示待确认、未知或已确认，不把 App 诊断日志当计费凭证。

### 4.5 文档

> 2026-12-10 起精读挂起（Zotero Reader 路线终止，无候选）：本节中高亮、批注、笔记与摘录相关条目为目标契约；PDF 当前只提供基础只读阅读。

- 「文档」页只提供一个隔离挂载区；其中包含文件标签、阅读工具栏、批注／笔记面板和「我的摘录」。工作台不复制另一套 PDF UI，不接受文件路径、内容、标题、摘录或笔记正文。2026-12-09 新增精读部分为待实现目标，不描述为已有能力。
- PDF 阅读保持现有基础只读交互与隔离挂载；精读（高亮／批注／笔记／摘录）已挂起，无实现候选。Markdown 保留已有只读标签，不宣称新增锚定批注。
- 用户选择文字后可高亮、选颜色和写评论；扫描页没有文本层时说明不能文字摘录，可添加页级笔记。批注列表显示引文、页码、颜色文字和评论，支持编辑、删除及跳回选区；来源 PDF 自带批注明确标记为只读。
- 笔记编辑在同一阅读器内，可插入当前文档已有高亮的摘录快照。删除原高亮不删除笔记内容；无定位信息的笔记不提供假回跳入口。「我的摘录」按文档／颜色／标签筛选，搜索引文、评论与笔记，按页序或更新时间排列，支持选定范围导出 Markdown／JSON。
- 首次「开始精读」解释本地保存哪些内容；加密 PDF 另提示摘录不受原 PDF 密码加密保护。普通打开／搜索不自动创建持久摘录或复制全文。未打开原文件时，已保存笔记仍可查看编辑；回原文弹出显式文件选择，内容版本不符时保留旧笔记并提示重新选择，不自动打开历史路径。
- 宽屏可显示正文和一个批注／笔记面板；窄屏使用抽屉或独立编辑页，返回保留选中项及草稿，不强塞三栏。高亮不能仅靠颜色区分，保存状态、来源页码、操作名称可被键盘和读屏访问；笔记输入时不抢占箭头、删除、R 等正文快捷键。
- 自动保存明确显示待保存、保存中、已保存、保存失败或结果未确认；成功由原生持久化读回决定。单标签关闭由阅读器先完成该标签草稿保存／放弃确认，再调用 `reader_close`，失败或取消不得提前撤销文件会话。正常离页、轻量模式或退出则经原生精读离页握手；失败保留页面，允许重试、取消离开或确认放弃未提交草稿。主工作台只接收 `study_pending` 等脱敏原因，不接收编辑内容。
- 进入页面不启动 NewAPI、Agent 网关或 Mihomo；查看已保存笔记无需启动 PDF worker。关闭最后一个文件标签释放其文件会话和 worker，精读管理页可继续挂载；离页在保存边界满足后撤销整代会话并销毁挂载。
- 清空阅读历史、删除一条记录、删除整份文档的精读数据为不同操作；后两者显示明确范围，整文档删除须确认且不删除 PDF。导出预览列明包含标题、摘录和笔记，原生保存选择器授权目标，取消不落盘；导出不表示首版已支持导入恢复。
- 挂载失败、资源缺失或构建不支持时，显示明确原因和重试；不降级为主页面内嵌渲染、本机 HTTP 或外部阅读器。范围以设计稿「本地文档阅读」为准；数据与保存／离页接口以原生阅读器契约 §5 为准，挂载边界见第 8 节。

### 4.6 设置与工具管理

设置目录固定为：

| 分组 | 职责 |
|---|---|
| 通用 | 启动、关窗行为、语言、文字缩放、托盘提示。文字缩放不更改工作台 WebView 的页面 zoom。 |
| 工具与扩展 | 既有工具工作流的兼容管理入口，见下。 |
| 后端与渠道 | 托管或外部 NewAPI、默认渠道行为、凭证引用状态。 |
| 外部配置 | 芯舟（ChipDeck）连接与配置入口；芯舟仍是配置、凭据和回执的权威。 |
| 迁移与备份 | 只读预览、独立目录导入、备份和恢复。 |
| 更新 | 仅接入 Convia 自己的签名更新源后启用；未接入时明确禁用，不检查、不打开上游更新页。 |
| 诊断 | 脱敏状态、日志范围、支持包；不包含密钥、订阅链接或文档内容。 |
| 关于 | 版本、构建、许可证、组件来源。 |

2026-12-10 起目录为八组：「公益签到」「网络与系统接管」两组已随对应功能暂停删除；公益签到的前后端代码一并删除，网络代理只剩规格契约。恢复时按本表与 §4.3／§4.8 重新实现。

「工具与扩展」是既有工作流的明确保留入口，不是新的产品主导航：

- **工具与配置档**：现有工具清单与可见性、供应商切换、配置档、账户与授权、工作区文件、OpenClaw 配置、Hermes memory 等按工具归入其条目。
- **扩展**：MCP 服务器、提示词、技能、插件；保留原有字段、保存语义和导入/恢复流程。
- **会话**：会话管理及工作区文件；与 Agent 的「配置档」区分，不把会话当作接管状态。
- **兼容导入**：CC Switch、喜鹊和 Clash 数据的只读预览；应用写入独立数据目录，不就地改写旧程序。

芯舟接入按[配置客户端接入计划](../plans/2026-12-06-clasho-chipdeck-config-client.md)执行；Convia 只做客户端，不成为芯舟配置的第二个写者。

这些入口可以在窄窗口下分层，但必须从设置到达，且不改变主导航的四项结构。现有工作流不能因为新工作台而失去入口、被改名成另一个功能，或被默认迁移。

### 4.7 托盘

> 2026-12-10 范围调整：网络代理暂停后，当前托盘只显示 Agent 网关状态。策略组节点切换和系统网络恢复留作暂停功能的恢复目标，不属于当前托盘操作或验收范围。

- 托盘菜单顶部只读显示 Agent 网关状态，文本与工作台快照同源；托盘不维护第二份状态缓存。快照读取失败或过期时显示未确认/不可用，不沿用旧的绿色状态。
- 当前操作包括：打开工作台、切换常用模型、查看状态。模型切换只影响新请求，不宣称改变在途请求。「查看状态」打开只读摘要，显示 Agent 网关状态和入口，不写入。
- 依赖未就绪、操作进行中、构建缺少或权限不足的命令禁用，并在菜单项说明原因；不存在「看起来可点但无反应」的项。
- 正常关窗只收进托盘；退出前若有在用的 Agent 配置，明确选择保留后台或恢复后退出。Agent 配置恢复失败时不自动退出或覆盖用户修改。
- 托盘图标使用品牌单色变体；16 px 下主轮廓和端点仍可区分。托盘菜单与提示文字表达同一个 Agent 网关状态，不以颜色单独表示状态。

### 4.8 公益签到（暂停）

> 2026-12-10 暂停：公益签到移出当前交付范围；设置面板、导航入口、托盘入口与前后端代码已删除（Rust 命令与调度器不再注册）。契约保留、不排期、不验收。

「公益签到」恢复时作为设置目录中的一个面板（§4.6），不新增主导航项。面板只操作本机私有数据。打开面板不发起签到、不自动导入、不扫描浏览器目录、不改变网关或网络状态。

| 区域 | 内容 | 约束 |
|---|---|---|
| 站点列表 | 已跟踪站点的 origin、状态、最近结果、下次本地执行时间与逐站启停 | 状态用文字加图标，颜色只作辅助；没有已审核连接器的站点显示「不受支持」并禁用启用操作，同时说明原因。 |
| 导入 | 由原生选择器选择一个 Chrome `Bookmarks` JSON 导出文件 | 预览列出候选标题、origin、书签文件夹与拒绝原因；按规范化 origin 去重并显示跳过数量；确认前零写入。 |
| 导入预览 | 候选勾选、拒绝与重复明细 | 预览过期或源文件被替换后拒绝确认并要求重新导入；取消不留下候选。 |
| 逐站计划 | 本地时间、时区、启用开关 | 启用前展示 origin、授权类型与下次执行时间；时区取当前系统值并可由用户修改；不显示任何凭据内容。 |
| 移除 | 停用并删除站点与凭据 | 先停调度再删凭据；凭据删除失败显示「等待清理」并持续提示，不显示已完全删除。 |

- 书签解析、去重与拒绝判断全部本地完成，预览与确认都不产生外连。拒绝原因至少区分不支持的链接类型、链接含密码、本机或私有地址、含查询参数或片段、无效链接和过长链接。
- 新导入站点初始为未启用、未授权。启用要求随包连接器与该站授权同时成立；缺少连接器时保持「不受支持」，不提供通用任意 URL 登录表单，也不接受脚本插件。
- 面板不展示 Cookie、token、密码或签到响应正文；凭据问题只显示「凭据保管库已锁定／不可用」等分类原因。授权状态、计划状态与运行结果分开显示，成功只来自本机运行记录，不由按钮状态或上一次结果推断。
- 面板在 125%／150% 缩放下可读、可键盘到达；表格在窄窗口按 §2.1 逐行卡片化，不隐藏状态列。

## 5. 状态与证据语义

### 5.1 读取状态

快照中的异步观测值共用下列六种读取状态；命令可用性单列于 §5.4。`disabled` 与 `unavailable` 不得互换。

| 状态 | 含义 | 界面要求 |
|---|---|---|
| `loading` | 首次读取进行中，尚无可用值。 | 显示加载与重试入口；不显示为关闭、为零或为就绪。 |
| `ready` | 有可信观测值，并记录依据与时间。 | 显示值、依据和观测时间；网关就绪必须来自受认证探测，网络实际值必须来自运行时读回。 |
| `transitioning` | 已知操作正在改变该对象，保留旧值作参照。 | 显示操作身份和「处理中」；禁止并发写同一对象。 |
| `disabled` | 能力存在，但用户、策略或当前范围不允许。 | 显示原因和恢复入口；不以隐藏代替说明。 |
| `unavailable` | 当前构建、环境或来源无法提供该能力。 | 显示缺失条件和可否重试；不提供假操作。 |
| `unknown` | 没有可信证据，或证据过期、来源丢失。 | 显示「未确认」及最后已知值（若有）；不用零或绿色。 |

快照过期、连接丢失或读回失败时，已有值转为 `unknown` 或 `unavailable` 并保留最后观测时间；不能把旧的绿色状态继续当作当前值。

### 5.2 已保存、已验证、已确认

| 断言 | 成立条件 | 不成立时 |
|---|---|---|
| 已保存 | Convia 的写入已持久化，并按同一身份读回摘要和版本。 | 只显示「待保存」「应用中」或「结果未确认」。 |
| 已验证 | 真实受支持客户端经当前配置档、路由版本和后端实例完成一次成功调用，且有请求标识。 | 显示「已保存，待验证」；保存、探测、测速和试请求都不能替代。 |
| 已确认 | 某次请求的渠道、上游模型或节点分别有可唯一定位的服务端或连接证据。 | 对应字段显示「未归因」；不拿当前选中节点、同域名或时间接近补位。 |

三者回答不同问题，不是一颗可以逐级变绿的徽章：一个配置可以「已保存」而从未「已验证」；一次请求的节点可以「已确认」而配置整体仍未验证；试请求成功不改变真实 Agent 的验证状态。任何相关版本、身份或后端实例变化，或原档被外部修改后，旧验证只留在历史，不为新路线背书。操作层的对应词只有 `applied`（读回后的已保存）和 `verified`（真实请求验证）；`confirmed` 只用于请求字段归因，不另造一个写入阶段。

### 5.3 禁止的升级

| 事件 | 允许显示 | 禁止显示 |
|---|---|---|
| 配置文件写入成功、读回一致 | 已保存 | 已验证、已生效、已连接 |
| 渠道健康探测成功 | 探测通过 | 渠道可用、Agent 已验证、节点已确认 |
| 节点测速或订阅刷新成功 | 测速结果、刷新成功 | 模型可用、请求实际出口 |
| 渠道试请求成功 | 试请求完成及可证实的归因 | Agent 已验证、渠道已替代真实调用 |
| 当前选中节点或策略组 | 配置策略 | 请求实际节点、已归因 |
| 流已开始输出但无终态 | 已收到部分输出 | 成功、完整、用量已知 |
| 恢复组件已启动 | 恢复组件就绪 | 系统设置已还原、原链路已验证 |

### 5.4 命令可用性

- 每个命令携带可用性、原因和可选修复入口。`enabled` 之外一律渲染为不可执行，并让键盘和读屏用户读到原因。
- 构建不支持的功能（如未随包的阅读器、未接入的签名更新源）标为 `unavailable`；用户或策略关闭的功能标为 `disabled`；依赖仍在加载时标为 `loading`，不把加载失败改写成停用。
- 禁用不用纯视觉置灰代替说明；按钮可用 `aria-disabled` 保留焦点与解释，或在旁边提供等价的可聚焦说明。不得让用户点到一个静默失败的命令。

### 5.5 错误呈现

| 类别 | 界面必须 | 界面不得 |
|---|---|---|
| 本地权限或恢复组件不可用 | 指出缺少的权限/组件、保留原设置、给出可执行的下一步。 | 申请常驻提权、静默改用其他路径、把未恢复显示成已关闭。 |
| 配置冲突或外部修改 | 显示冲突对象、原读回值和实际值，要求重新预览。 | 覆盖外部修改、把旧预览应用到新版本。 |
| 网络、DNS 或必经出站失败 | 保留 Agent 网关的独立状态，定位到网络页和受影响策略。 | 让用户重新接管 Agent、静默直连。 |
| 上游拒绝、限流或认证失败 | 保留可公开的状态、错误码和请求标识，区分客户端 key 与上游拒绝。 | 把上游认证失败写成 caller key 无效、自动换渠道重发。 |
| 结果未知、流中断或客户端取消 | 分别显示「结果未确认」「部分输出中断」「用户取消」，说明可能已产生用量。 | 自动重试、续传、补造成功终止帧或用量。 |

错误提示使用用户语言和可执行动作；原始认证正文、地址中的秘密和请求正文不回显。

## 6. 只读工作台快照

首屏由一次快照渲染；快照只读，不包含写入命令。后续更新必须携带 `snapshotId` 和 `dataGeneration`，界面不得混用两代数据。

当前构建提供 `get_workbench_snapshot()`，返回 `schemaVersion: 1` 的静态快照，无请求参数，仅接受原生识别的 `main` WebView；其他标签返回 `workbench_access_denied`。同一运行进程提供同一个不可变快照及 `snapshotId`／`dataGeneration`，不读取代理状态、用户配置、数据库或外部网络。原生菜单、悬停提示（平台支持时）和每次托盘面板定位回执中的 `workbenchStatus` 用它生成一行文案，不依赖兼容工具的用量快照。此版 `label`、`reason`（导航）和 `explanation` 为本地化键；未注入构建标识、未观察客户区几何及未知计数用 `null`，不伪造值。

首帧读取最多等 1.5 秒。命令拒绝、超时、未知版本或无效负载时，保留四区导航，网关状态置为「未确认」，桌面可手动重读；纯浏览器不调用原生命令。重读只接受一次完整响应，不能混用旧值。验收须分别观察正常回执、拒绝／超时、重读和托盘兼容数据读取失败；后者不能阻止网关状态出现。只有本版的 `unavailable / not_in_build` 可显示，不拿遗留代理的监听状态推断就绪。

```ts
// workbench-contract.ts：动态观测的 v2 目标类型；当前构建仍是仅含构建能力的 v1。
type Brand<T, K extends string> = T & { readonly __brand: K };

export type IsoInstant = string; // RFC 3339；单调时钟不序列化进快照
export type SnapshotId = Brand<string, "SnapshotId">;
export type OperationId = Brand<string, "OperationId">;
export type RequestId = Brand<string, "RequestId">;
export type TrialId = Brand<string, "TrialId">;
export type Revision = Brand<string, "Revision">;
export type ReaderMountId = Brand<string, "ReaderMountId">;
export type ReaderSessionId = Brand<string, "ReaderSessionId">;

export type SectionId =
  | "agent" | "channels" | "network" | "requests" | "documents" | "settings";

export type SettingsSectionId =
  | "general" | "tools" | "backends" | "network" | "external"
  | "migration" | "updates" | "diagnostics" | "about";

export type Count = {
  value: number | null;
  observedAt: IsoInstant | null;
  validForMs: number | null; // 动态计数的剩余有效期；未观测为 null
};

export type ReadyBasis = "authenticated_probe" | "runtime_readback" | "store_readback";

export type DisabledReason =
  | "user_disabled" | "policy_disabled" | "dependency_not_ready"
  | "operation_in_flight" | "external_instance" | "capability_unverified"
  | "preview_required" | "permission_denied";

export type UnavailableReason =
  | "not_in_build" | "component_missing" | "source_lost"
  | "unsupported_version" | "origin_unavailable" | "acl_rejected";

export interface EnableHint {
  label: string;
  section: SectionId;
  settingsSection?: SettingsSectionId;
}

export type Status<T> =
  | { state: "loading"; startedAt: IsoInstant; attempt: number }
  | { state: "ready"; value: T; observedAt: IsoInstant; basis: ReadyBasis;
      validForMs: number }
  | { state: "transitioning"; operationId: OperationId; previous: T | null; since: IsoInstant }
  | { state: "disabled"; reason: DisabledReason; explanation: string; since: IsoInstant; enable: EnableHint | null }
  | { state: "unavailable"; reason: UnavailableReason; explanation: string; since: IsoInstant; retry: "manual" | "none" }
  | { state: "unknown"; reason: "not_observed" | "evidence_expired" | "source_lost";
      lastKnown: { value: T; observedAt: IsoInstant } | null; since: IsoInstant };

export interface GatewayReady {
  instanceId: string;
  protocolVersion: string;
  readiness: "authenticated_probe";
  activeProfiles: Count;
  inFlight: Count;
}
export type GatewayStatus = Status<GatewayReady>;
// GatewayStatus 的 ready.basis 只能是 authenticated_probe；否则必须降为 unknown/unavailable。

export interface NetworkReady {
  profileId: string | null;
  profileRevision: Revision | null;
  routeMode: "rule" | "global" | "direct" | null;
  systemProxy: "off" | "on" | "external" | "conflict" | null;
  tun: "off" | "on" | "pending" | "conflict" | null;
  recovery: "ready" | "recovering" | "unavailable" | "pending" | null;
  activeConnections: Count;
}
export type NetworkStatus = Status<NetworkReady>;
// ready.basis 只能是 runtime_readback；ready 内的 null 表示该子项未观测，不是「关闭」。

// 首屏公开的命令子集；不是所有操作的完整枚举。
export type CommandKey =
  | "gateway.start" | "gateway.stop"
  | "agent.takeover" | "agent.restore" | "agent.verify"
  | "channel.save" | "channel.trial" | "channel.revoke"
  | "network.import" | "network.apply" | "network.mode.set" | "network.node.select"
  | "reader.mount" | "legacy.import" | "update.check";

export type CommandAvailability =
  | { state: "enabled" }
  | { state: "loading"; explanation: string }
  | { state: "disabled"; reason: DisabledReason; explanation: string; enable: EnableHint | null }
  | { state: "unavailable"; reason: UnavailableReason; explanation: string }
  | { state: "unknown"; explanation: string };
export type CommandTable = Readonly<Record<CommandKey, CommandAvailability>>;

export interface NavigationEntry {
  id: SectionId;
  label: string;
  availability: "available" | "loading" | "disabled" | "unavailable" | "unknown";
  reason: string | null;
  attention: { count: number; severity: "info" | "warning" } | null;
}

export interface WorkbenchNavigation {
  sections: readonly NavigationEntry[]; // 顺序固定，后台不得重排
  activeSection: SectionId;
  settingsSection: SettingsSectionId | null;
}

export interface Notice {
  id: string;
  severity: "info" | "warning" | "error";
  title: string;
  body: string;
  action: { label: string; section: SectionId; settingsSection?: SettingsSectionId } | null;
  dismissible: boolean;
}

export interface WorkbenchSnapshot {
  schemaVersion: 2;
  snapshotId: SnapshotId;
  capturedAt: IsoInstant;
  dataGeneration: string;
  app: { version: string; buildId: string | null; channel: "dev" | "preview" | "stable" };
  gateway: GatewayStatus;
  network: NetworkStatus;
  navigation: WorkbenchNavigation;
  geometryEpoch: number | null; // 未观察时为 null；挂载前需取得原生几何版本，见 §8
  summary: {
    agent: {
      profiles: Count; unverified: Count; needsReload: Count;
      pendingRestore: Count; conflicts: Count;
    };
    channels: { total: Count; degraded: Count };
    requests: { inFlight: Count; unattributed: Count };
    documents: { openSessions: Count }; // 原生脱敏聚合，无单文档字段
  };
  commands: CommandTable;
  notices: readonly Notice[];
}

export interface WorkbenchSnapshotEnvelope {
  envelopeVersion: 1;
  runtimeEpoch: string;
  sequence: number;
  snapshot: WorkbenchSnapshot;
}

export type ReadbackSource = "store" | "runtime" | "file";

export interface ReadbackRef {
  revision: Revision;
  readAt: IsoInstant;
  source: ReadbackSource;
  digest: string;
}

export interface VerificationRef {
  requestId: RequestId;
  profileId: string;
  routeRevision: Revision;
  backendInstanceId: string;
  verifiedAt: IsoInstant;
}

export type ConfigAssurance =
  | { level: "none" }
  | { level: "saved"; readback: ReadbackRef }
  | { level: "verified"; readback: ReadbackRef; verification: VerificationRef };

export type AttributionField = "unknown" | "confirmed";

export interface RequestAttribution {
  channel: AttributionField;
  upstreamModel: AttributionField;
  node: AttributionField;
  evidence: { requestId: RequestId; attemptNo: number | null } | null;
}
```

v2 目标类型保留了暂停中的「网络」和「请求与用量」区域，以及相关状态和命令，用于未来恢复时重新评审。当前适用的是四区导航；v2 中的网络、请求字段和网络命令不代表当前提供的界面、运行能力或验收条件。

- 首帧必须能只靠 `WorkbenchSnapshot` 画出导航、Agent 网关状态、当前页标题和禁用原因；不得先画一个空壳再异步补齐关键状态。
- 计数缺失用 `null`，不用 `0`；`attention.count` 只统计已确认需要处理的事项，未知事项不进入绿色或零值。
- `ready` 的 `basis` 与 `observedAt` 必须在详情中可见；网关就绪不能只凭端口返回 200 或进程存活，网络实际值不能只凭配置文件。
- `commands` 是首屏全局可用性；对象级命令（如某个配置档的验证、某个策略组的节点切换）在详情页按同一规则派生，不把全局 `enabled` 当作对每个对象的授权。
- 快照不包含密钥、令牌、订阅链接、文件路径、文档正文或请求正文。

### 6.1 动态观测的时效与顺序

以下为接入运行状态时的目标契约；当前不可变的 `not_in_build` 构建能力快照不启动轮询，也不据此声明运行就绪。

- 动态传输使用版本化外层 `{ envelopeVersion: 1, runtimeEpoch, sequence, snapshot }`，其中 `snapshot` 为完整 `WorkbenchSnapshot`。原生每次启动生成新的 `runtimeEpoch`；同一 epoch 的 `sequence` 严格递增，覆盖主动更新与手动重读。首次读取通过受认证原生响应建立 epoch；新 epoch 须重新读取完整快照后切换，不能仅凭推送替换。旧 epoch、重复或更小 sequence 一律丢弃；不比较 `snapshotId` 字符串或墙上时间来决定新旧。接入此传输须同时更新消费者和版本检查；原有裸快照只用于静态构建能力。
- 已启用的运行观测每 5 秒检查一次；同一来源最多一个检查在途。成功观测的有效期为 10 秒，由原生单调时钟从实际观测完成起算。重发缓存、读取快照或收到心跳不续期；一次检查未完成不延长上次结果。进程退出、来源断开或读回失败一经观察立即降级，不等有效期耗尽。未启用的组件不因检查而启动。
- 动态快照中每个 `ready` 观测和计数附带 `validForMs`（`0..10000`），表示生成响应时剩余有效期；此字段加入时快照 `schemaVersion` 升为 `2`。前端以发起完整重读时的本地单调时间加该值作为保守截止时间，扣除整个往返耗时；过期即降为 `unknown`，不能在接收时重新获得完整 10 秒。动态推送可立即降级或触发重读，不能单凭延迟未知的推送恢复肯定状态。连接正常时前端每 5 秒最多一次完整重读，且同一时刻最多一个在途；原生托盘使用实际观测的原生截止时间。静态构建能力、用户停用事实和历史请求证据不使用此运行 TTL。
- 系统挂起、恢复或重新建立通信后，先将运行观测置为 `unknown`，重新探测后才恢复就绪；系统时间前调或后调不能续期。计数失效时 `value` 与 `validForMs` 置为 `null`，保留最后观测时间，不补零；依赖失效观测的命令同步禁用。动态传输每次替换完整快照，不跨 `dataGeneration` 拼字段；同代际内同样必须执行 sequence 检查。

## 7. 操作身份模型

配置写入、恢复、引导、导入和验证各有一个操作身份。操作身份不是请求标识，也不是阅读会话标识。

```ts
export type OperationKind =
  | "gateway.start" | "gateway.stop"
  | "agent.takeover" | "agent.restore" | "agent.verify"
  | "channel.save" | "channel.disable" | "channel.revoke"
  | "network.import" | "network.apply" | "network.refresh"
  | "network.mode.set" | "network.node.select"
  | "legacy.import" | "onboarding.apply";

export type OperationSubject =
  | { kind: "gateway" }
  | { kind: "agent_profile"; profileId: string }
  | { kind: "channel"; backendInstanceId: string; channelId: string }
  | { kind: "network_profile"; profileId: string }
  | { kind: "tool_import"; source: "cc_switch" | "magpie" | "clash" }
  | { kind: "onboarding" };

export interface OperationReceipt {
  receiptId: string;
  at: IsoInstant;
  source: "native" | "backend";
}

export interface ConflictRef {
  field: string;
  expected: string;
  observed: string;
}

export interface OperationStep {
  stepId: string;
  state: "not_started" | "outcome_unknown" | "applied" | "restored" | "rejected";
  readback: ReadbackRef | null;
  errorCode: string | null;
}

export type OperationState =
  | { phase: "draft" }
  | { phase: "previewed"; previewDigest: string; expiresAt: IsoInstant }
  | { phase: "submitted"; submittedAt: IsoInstant }
  | { phase: "acknowledged"; receipt: OperationReceipt }
  | { phase: "applied"; readback: ReadbackRef }
  | { phase: "verified"; readback: ReadbackRef; verification: VerificationRef }
  | { phase: "rejected"; code: string; explanation: string }
  | { phase: "conflict"; conflicts: readonly ConflictRef[] }
  | { phase: "outcome_unknown"; lastPhase: "submitted" | "acknowledged" | "recovering";
      recovery: { queryBy: "operationId"; action: string } }
  | { phase: "partially_applied"; pendingStepIds: readonly string[]; action: string }
  | { phase: "recovering"; pendingStepIds: readonly string[] }
  | { phase: "recovery_failed"; pendingStepIds: readonly string[];
      conflicts: readonly ConflictRef[]; code: string; action: string }
  | { phase: "cancelled"; at: IsoInstant }
  | { phase: "rolled_back"; readback: ReadbackRef; restoredFrom: OperationId };

export interface WorkbenchOperation {
  operationId: OperationId;
  authorityId: string; // 当前用户数据谱系的持久权威身份，不是进程启动身份
  intentKey: string; // 前端生成；同一次用户意图复用，不由用户或 URL 决定
  kind: OperationKind;
  subject: OperationSubject;
  base: {
    dataGeneration: string;
    revisions: Readonly<Record<string, Revision>>;
    inputDigest: string;
  };
  previewDigest: string | null;
  state: OperationState;
  steps: readonly OperationStep[];
  createdAt: IsoInstant;
  updatedAt: IsoInstant;
}
```

| 阶段 | 界面文案 | 规则 |
|---|---|---|
| `draft` / `previewed` | 预览 | 不写生产；取消不改变任何对象。 |
| `submitted` | 正在应用 | 只允许一个写者；不接受同一对象的并发写。 |
| `acknowledged` | 已受理，等待读回 | 回执不是完成，不能显示「已保存」。 |
| `applied` | 已保存 | 必须有同身份的读回；网络对象还须读回实际设置。 |
| `verified` | 已验证 | 只用于真实客户端验证；保存、探测、试请求不能进入此阶段。 |
| `rejected` | 未应用 | 显示可公开的原因和下一步；不自动换参数重试。 |
| `conflict` | 未应用：外部已修改 | 保留用户草稿，要求重新预览；不静默覆盖。 |
| `outcome_unknown` | 结果未确认 | 保留原操作身份并核对原操作；不生成新身份重发。 |
| `partially_applied` | 部分已应用，待处理 | 至少一步已确认生效且整体未完成；列出已完成步骤和剩余项，不显示「未应用」。 |
| `recovering` | 正在恢复 | 按持久化步骤和当前所有权恢复；同一对象继续禁止其他写入。 |
| `recovery_failed` | 恢复未完成 | 展示未恢复项、冲突、读回和下一步；保留恢复入口，不显示「已回滚」或「已关闭」。 |
| `cancelled` | 已取消 | 只在尚未提交或确认未写入时使用。 |
| `rolled_back` | 已回滚 | 必须有回滚后的读回；不复活已撤销的凭据或权限。 |

身份与权威：

| 标识 | 生成者 | 用途 | 禁止 |
|---|---|---|---|
| `SnapshotId` | 原生工作台 | 一次只读快照的一致性 | 跨快照拼接状态；客户端自造。 |
| `OperationId` | 原生或受管后端 | 一次用户意图的写入/恢复/验证 | 前端自造、重试时换新、用按钮状态替代回执。 |
| `IntentKey` | 前端 | 同一意图的重复提交去重 | 不同意图复用；作为权限或最终身份。 |
| `RequestId` | Agent 入口 | 一次入站推理请求 | 信任入站同名头；拿它当操作身份。 |
| `TrialId` | 受管后端 | 一次渠道试请求 | 当真实 Agent 验证；自动换渠道重试。 |
| `ReaderMountId` | 原生阅读器宿主 | 一次挂载生命周期 | 当文件会话或权限凭据。 |
| `ReaderSessionId` | 原生文件层 | 一次文件授权与读取 | 暴露给工作台前端；按路径重建。 |

- 预览冻结 `dataGeneration`、相关 `revisions`、`inputDigest` 和 `previewDigest`；`inputDigest` 覆盖预览差异、来源身份和相关文件摘要。提交时任一不匹配即 `conflict`，不写入。`snapshotId` 只用于追踪当时读取代际，不作为全局失效条件。
- 回执丢失时进入 `outcome_unknown`，先按 `operationId` 查询原操作；恢复结果前不显示失败，也不重新提交。只有用户发起新的独立意图才创建新 `OperationId`。
- 旧验证记录保留在历史并绑定原 `routeRevision`；配置变化后不迁移、不背书新路线。渠道试请求和真实 Agent 验证使用不同记录类型。

### 7.1 身份登记、去重与重启恢复

- `authorityId` 在当前用户首次建立独立 Convia 数据时生成并持久化，标识这份配置与操作日志的数据谱系。普通进程重启、原地升级和受支持的数据代际迁移均保留它；`runtimeEpoch`、PID、监听端口或后端启动标识不参与去重命名空间。`dataGeneration` 仍用于提交前置检查，不用换代际绕过旧键。恢复组件与工作台沿用同一权威记录；外部服务的操作仍使用其自有权威身份。
- 恢复备份须恢复相匹配的 authorityId、操作日志和去重墓碑，并遵守总规格的数据恢复条件；同一数据谱系只能有一个活动写者。检测到身份缺失、日志不匹配或重复活动副本时阻止业务写入并显示恢复问题，不自动生成新身份继续旧操作。用户明确新建的独立数据使用新身份，不继承旧操作的执行权；身份本身不代替当前用户鉴权。
- 只读预览不登记持久化操作；`draft` / `previewed` 的原生 ID 可仅在内存中存在，不能凭该 ID 直接提交。用户确认后，前端生成并保留本次 `intentKey`；原生在任何业务写入前，持久化 `{当前用户、authorityId、intentKey} → operationId` 及对象、冻结摘要、初始步骤，沿用仍有效的预览 ID。登记成功先回传 `operationId`，前端随后以该 ID 提交。登记回执丢失只查询原 `intentKey`；未拿到持久化登记确认不提交业务操作。登记是恢复元数据，不是配置已应用。
- 同一去重键只对应一个操作；相同键但对象、操作种类或冻结摘要不同，返回 `intent_conflict`，零业务写入。去重、提交和对象锁在原生或权威后端执行，不依赖按钮禁用。登记或步骤日志无法持久化时拒绝开始下一步。
- 每步先持久化执行意图，再调用实际写者并按相同身份读回。业务写入与日志之间崩溃时，该步为 `outcome_unknown`；重启先列出当前用户获授权的未结操作，核对原写者回执和当前状态，不重发未知步骤。无法证明是否完成就保留未知并锁住受影响对象的其他写入；即使用户生成新意图也不能绕过此锁。允许只读查询及已核对的恢复操作。
- 未结操作及去重记录不按时间清除。终态详情至少保留 30 天；清理详情后仍在同一数据代际保留去重墓碑（键、ID、冻结摘要和终态），旧键返回原终态或「详情已清理」，不能再次执行。迁移保留未结记录和去重关系；其他账号或实例不能通过 ID 查询或继续操作。记录不含凭证、请求正文或未经脱敏的配置差异。
- 此契约不把推理请求变成可重试事务。涉及真实验证时，若无法确定请求是否已发出，沿总规格保留结果未知和可能产生用量，不重新发起。芯舟操作身份、查询和回滚仍由芯舟自己的权威接口提供。

### 7.2 部分应用与恢复

`steps` 保存每一步的证据；`applied` 和 `restored` 步骤必须有读回，未执行或未知步骤不能伪造读回。只有确定全部业务步骤未写入，整体才可进入 `rejected`、`conflict` 或 `cancelled`；开始写入后的外部冲突记录到步骤及恢复状态。存在未知步骤时整体使用 `outcome_unknown`，同时展示其他已确认完成的步骤。

已知部分生效时进入 `partially_applied`；原操作授权范围内的失败补偿进入 `recovering`，失败进入 `recovery_failed`。恢复只处理已核对的自有改动，不覆盖第三方新值，不复活撤权。再次处理先重读，已经恢复的步骤不重复写入；全部受影响项都确认恢复后才显示 `rolled_back`。设置恢复完成与原链路真实验证仍分开呈现。独立的用户回滚意图使用新操作并关联原操作；原意图的查询和失败补偿继续使用原 ID，不将补偿当作重新执行。

### 7.3 关联操作的冲突与提交顺序

`subject` 是界面展示对象，不是完整锁范围。原生依据当前受管关系及预览中的目标关系计算操作的资源集合，改绑包含旧、新两侧依赖，前端不能自行声明或缩小该集合。冻结的资源集合在业务写入前随操作日志持久化，用于重启后恢复冲突阻断。首版采用保守互斥，同一资源上的相关操作串行；纯只读查看不占写锁。

| 关联操作 | 共同互斥资源与边界 |
|---|---|
| Agent 接管、恢复、验证准入与网关启停 | 该配置档及其所依赖的网关、后端实例；停网关不能与依赖它的配置提交交错。 |
| 渠道保存、停用、令牌吊销与相关 Agent 配置提交 | 后端实例及涉及的凭证引用；同后端的这些变更首版串行，不能只按 channelId 或 profileId 分锁。 |
| 渠道出站绑定与网络档案应用、刷新、节点/模式切换、恢复 | 所依赖的网络内核和后端实例；共享策略的渠道进入同一冲突范围。未绑定网络的其他后端不因此被锁住。 |
| Windows 系统设置接管与恢复 | 恢复组件持有实际设置项的唯一写权限；系统代理按用户，路由/DNS 按接口及设置项互斥，不能用不同网络档案名绕过。 |
| 升级、数据恢复与业务写入 | 先关闭本 authorityId 的新操作准入，核对未结操作并排空写者，再按总规格执行；不能只锁升级页面。 |

- 先计算完整资源集合，按固定的资源种类顺序（网关、后端、凭证、网络内核、配置档、系统设置项）及各类稳定 ID 排序，再一次性尝试取得全部锁。任何资源冲突立即释放已取得的锁并返回 `operation_busy`，业务写入为零；不持有部分锁等待其他操作，也不在持锁时扩大集合。
- 全部锁取得后再次核对权限、预览有效期、数据代际、依赖身份和版本。依赖或资源集合变化时释放锁并返回 `conflict`，重新预览；不得用旧关系提交。锁覆盖实际变更和权威读回；正常完成后释放，结果未知或恢复未完成时由持久化未结记录继续阻止冲突写入。重启先恢复这些阻断，再开放操作准入。
- 锁不覆盖普通推理流的整个生命周期。验证操作仅在准入和冻结请求路由时持锁，之后仍按总规格处理在途请求；完成时若配置或依赖版本已变，验证证据只归原版本，不能升级当前配置状态。恢复组件作为实际系统写者参加同一冲突协调，不成为由工作台锁替代的第二个系统写者。

## 8. 阅读器挂载区契约

工作台在「文档」页提供一个矩形挂载区。挂载区只解决布局、生命周期、焦点和失焦恢复；文件选择、会话、范围校验、ACL 与撤销由原生层负责。桌面接入的前置验证与失败处理见[桌面阅读器实施计划](../plans/2026-12-06-clasho-desktop-reader.md)。

```ts
export interface ReaderArea {
  // 相对主窗口客户区的 CSS 像素；工作台布局缩放 1.0，原生读取实际 DPI
  x: number;
  y: number;
  width: number;
  height: number;
  layoutRevision: number; // 本次挂载内递增，原生丢弃旧值
  geometryEpoch: number; // 原生发布；测量前捕获，非比例或尺寸的权威值
}

export type ReaderMountFailure =
  | "capability_missing" | "origin_unavailable" | "acl_rejected"
  | "layout_invalid" | "webview_crashed" | "build_mismatch";

export type ReaderMountState =
  | { state: "idle" }
  | { state: "mounting"; mountId: ReaderMountId }
  | { state: "mounted"; mountId: ReaderMountId; generation: number;
      origin: "https://clasho-reader.localhost" }
  | { state: "unmounting"; mountId: ReaderMountId }
  | { state: "released"; mountId: ReaderMountId; releasedAt: IsoInstant }
  | { state: "failed"; mountId: ReaderMountId | null; reason: ReaderMountFailure;
      explanation: string };

export interface ReaderHostPort {
  mount(area: ReaderArea): Promise<{ mountId: ReaderMountId; generation: number }>;
  updateArea(mountId: ReaderMountId, area: ReaderArea): Promise<void>;
  unmount(mountId: ReaderMountId, reason: "navigate" | "reload" | "lightweight" | "exit"):
    Promise<{ released: boolean; reason?: "study_pending" | "cleanup_pending" }>;
  state(): ReaderMountState;
  subscribe(listener: (state: ReaderMountState) => void): () => void;
}
```

原生阅读器控制接口为 `reader_mount({ area })`、`reader_layout({ mountId, area })`、`reader_unmount({ mountId, reason })`；响应与 `ReaderHostPort` 对应。快照提供当前 `geometryEpoch`；向主 WebView 定向发送 `reader-mount-state`，载荷为 `{ sequence, geometryEpoch, state }`。原生在 DPI 或客户区尺寸变化后递增 `geometryEpoch`，在每次通知前递增 `sequence`；前端丢弃迟到通知，两者都不是授权凭据。`mountId` 由原生在启动挂载时分配，分配前的失败为 `null`；挂载 Promise 仅在专用源与控制器就绪时成功。原生独立监测主页面重载与窗口销毁，不能等待前端卸载回调。

| 责任 | 工作台前端 | 原生边界 | 阅读器 WebView |
|---|---|---|---|
| 授权 | 不判断、不缓存、不补授权。 | 按调用方 WebView、资源源和会话代际发放能力；只接受用户明确选择或真实拖放。 | 只使用本代际、本会话的授权。 |
| 文件 | 不接收路径、句柄、`sessionId`、文件名、字节或密码。 | 持有只读句柄；校验本机普通文件、范围、长度和代际；关闭时撤销并释放。 | 只拿 `sessionId` 读取自有文件；不越界、不改读其他文件。 |
| 布局 | 测量 `ReaderArea`，在缩放、移动、抽屉变化后更新；用同色底避免接缝。 | 按当前 DPI 转换为物理像素，应用子 WebView 边界；不扩大可读区域。 | 只在本区域内布局；工具栏和抽屉不越界。 |
| 生命周期 | 进入页面挂载，离页／重载先请求卸载并等待保存握手；普通关窗到托盘保留挂载。 | 协调精读事务与离页回执后销毁；旧代际迟到结果丢弃，真实强制销毁撤销文件。 | 关闭单个标签先处理草稿再释放自身资源；不重新打开已关闭文件。 |
| 焦点 | 挂载后将焦点交给阅读器；卸载后回到目标页标题或仍存在的来源控件；只有被覆盖的底层区域 `inert`，主导航仍可聚焦。 | 按下文处理跨 WebView 焦点交接，不把焦点授予已销毁的 WebView。 | 管理阅读快捷键、搜索和标签焦点；区域内 `Tab` 循环，`F6` 可离开。 |
| 失败 | 显示 `ReaderMountFailure` 和重试；不渲染空壳或假成功。 | 明确拒绝并返回原因；不降级到主页面权限或本机 HTTP。 | 只在获批源加载随包资产；不请求外部网络。 |

- 仅当快照中 `reader.mount` 可用时挂载；不可用则整个挂载区显示原因，不创建子 WebView，也不显示「正在加载」。
- 原生 ACL 按 WebView 标签/资源源和代际生效，不能按窗口继承。主工作台调用 `reader_pick`、`reader_read`、`reader_identity`、`reader_close` 或原生契约 §5.2 的精读命令必须在权限层被拒，原生命令体不运行。工作台侧 `reader_mount`、`reader_layout`、`reader_unmount` 是独立控制命令，只取可信的工作台调用方；不接收文件授权、路径或会话 ID。挂载状态只通过给主工作台的定向通知与已返回的原生回执更新。
- 工作台每次提交布局前以最新 `geometryEpoch` 重新测量，不重发旧矩形；同一挂载只保留最新待发的测量，串行提交。原生拒绝过期 `geometryEpoch`；变化期间隐藏子 WebView，按定向通知重新测量，提交有效布局后再显示。
- 挂载成功后，工作台不得在主页面绘制覆盖阅读区的浮层、菜单或拖放目标；阅读工具栏属于阅读器。
- 卸载先经原生阅读器契约 §5.3 保存握手，`released:false / study_pending` 时留在文档页，阅读器内处理草稿与确认；不切换页面后再尝试挽救草稿。保存边界完成后才进入销毁；在途读取未排空返回 `cleanup_pending` 并显示「清理待确认」。只有原生 `released:true` 才完成导航／轻量模式／正常退出，不复用旧会话；系统强制销毁依原生清理与事务恢复，不保证未提交内容。
- 125% / 150% 缩放下，挂载区与子 WebView 边界的偏差不超过 1 个物理像素；跨显示器 DPI 变化后重新测量，不保留旧边界。失败时不回退到主页面内嵌 PDF 渲染。

### 8.1 跨 WebView 键盘焦点

「文档」页的区域循环固定为「主导航 ↔ 阅读器」：`F6` 和 `Shift+F6` 都能从阅读器回到主导航的「文档」项，从导航进入阅读器则恢复本代际最后一个仍存在的焦点控件，无记录时落到「打开文件」。切区域焦点不卸载阅读器、不改变文件授权；随后在导航选择其他页才执行正常卸载。其他页面继续按导航、列表、详情顺序正向或反向循环。

原生宿主在受信任的键盘事件边界处理该组合键，核对实际焦点 WebView 和活动绑定，再切换焦点并向目标 WebView 定向通知；通知只含方向和挂载身份。阅读器不获得主工作台命令、通用事件发送或窗口控制权限。不得依赖阅读器脚本自报按键来授予额外能力；旧代际回调不能抢焦点。原生文件选择器或模态确认打开时遵循模态焦点约束，关闭后恢复来源控件，再允许区域切换。若候选平台不能在现有权限边界内完成交接，该键盘用例记未通过。

## 9. 无障碍

目标为 WCAG 2.2 AA；在独立审计完成前不宣称符合。发布验收至少覆盖：

- 语义地标、标题层级、页面标题随区域更新；切页后焦点落到该页 `h1`，返回时恢复原列表项。
- 可见焦点环，键盘可完成引导、建渠道、切模型、启停网关、打开 PDF、搜索和关闭标签；`Tab` 不进入被阅读器覆盖的底层区域。
- 快捷键：`Ctrl+1…4` 切换四个区域，`Ctrl+,` 打开设置，`F6 / Shift+F6` 按 §8.1 切换区域焦点，`Esc` 关闭抽屉或返回。`F6 / Shift+F6` 是包含阅读器在内的宿主区域导航键；其余工作台快捷键在输入框内和阅读器内不抢占本地操作。快捷键可在帮助中查到。
- 状态不能只靠颜色：同时有文字、图标或形状；高对比度模式和灰度下仍能区分网关状态与错误级别。指针目标不小于 `24 × 24` CSS 像素，主要行操作不小于 `32 × 32`。
- 动态状态使用适度的 `aria-live`；不逐帧播报进度和计数。禁用原因通过可访问名称或 `aria-describedby` 关联，聚焦即可读到。
- 表格有表头与行标题；窄窗卡片保留字段名。错误与对应输入关联，确认对话框有焦点陷阱并在关闭后归还焦点。
- 尊重「减少动画」；不使用闪烁或仅靠动画表达完成。文本在 200% 缩放和 125% / 150% Windows 缩放下不被裁切；允许截断时提供完整可访问名称。
- 托盘菜单支持键盘导航；提示文本包含 Agent 网关状态，不依赖图标颜色。

## 10. 响应式与 Windows 缩放验收口径

- 断点按 CSS 像素（DIP）判断；Windows 显示缩放不改变逻辑断点。按 §2 的默认尺寸、最小尺寸与工作区收缩规则验收，文字 200% 不改变工作台页面 zoom。
- 验收矩阵：`1920 × 1080` 的 100% / 125% / 150%，`1366 × 768` 的 125% / 150%，以及 `2560 × 1440` 的 150%。每个组合检查默认尺寸和最小尺寸。
- 在最小尺寸、单栏布局下，四个导航入口、网关状态、当前页主操作和返回入口仍可见；表单不出现横向滚动；详情字段不被永久隐藏。
- 125% / 150% 下检查：文字不被裁切、按钮不重叠、表格行不串位、抽屉可关闭、焦点环完整；阅读器挂载边界与原生子 WebView 对齐，切换 DPI 后不残留旧位置。
- 托盘 16 px 图标在 100% / 125% / 150% 下保持可辨认的主轮廓和端点；菜单文字与状态提示不被截断。
- 缩放验收使用逻辑窗口尺寸和真实 Windows 缩放设置，不以浏览器缩放或截图放大代替。

## 11. 发布阻断验收

每行都是对应工作台版本的发布阻断项；未执行或环境不足记「未验证」，不以静态检查、原型或截图代替。

2026-12-10 起，暂停功能相关断言不属于当前版本的放行门槛，包括网络节点状态、网络出站归因、系统网络恢复和公益签到。其余 Agent、渠道和阅读器断言仍适用；恢复暂停功能前须更新范围与验收条件。

| # | 场景 | 可观察通过条件 |
|---|---|---|
| 1 | 干净 Windows 账户首次启动 | 只有一个应用和一个主窗口；提供三个显式起点；不读取现有 CC Switch 数据，不注册 `ccswitch://`；取消引导不写入业务配置；跳过后未配置的网关不显示就绪，文档仍由本机能力决定。 |
| 2 | 引导预览与外部修改 | 应用前修改来源文件或目录，提交返回冲突且来源零写入；用户可重新预览；取消不产生部分数据目录。 |
| 3 | 单状态与导航 | Agent 网关就绪时顶条只有一个状态标签；四个导航项顺序固定；默认 Agent；打开「文档」不改变网关状态。 |
| 4 | 125% / 150% 布局 | 第 10 节矩阵中，最小窗口下四个入口、一个状态、主操作和返回入口均可见；无横向滚动；键盘可达；阅读器边界偏差不超过 1 物理像素；托盘图标可辨。 |
| 5 | 状态诚实性 | 用户停用网关显示 `disabled`，托管后端意外退出显示 `unavailable`，两者都不是 `loading`；未观测的用量显示未知而非 `0`；未知节点显示「未归因」；灰度/高对比度下仍能分辨状态。 |
| 6 | 保存与验证分离 | 保存 Pi/OMP 配置后显示「已保存，待验证」；真实客户端请求成功后才显示「已验证」；修改路由后旧验证降级并保留历史；渠道探测和试请求不改变该状态。 |
| 7 | 归因分离 | 同一请求分别显示配置策略、策略验证和请求归因；无连接证据时不显示实际节点；网络出站失败不提示重新接管 Agent。 |
| 8 | 阅读器挂载与 ACL | 进入「文档」创建阅读器子 WebView，离开后原生确认释放；主工作台调用 `reader_read` 被原生拒绝且读取处理计数为零；主页面收不到会话、路径或字节；挂载失败显示明确原因，不出现主页面内嵌阅读器或本机 HTTP 回退。 |
| 9 | 托盘 | 托盘提示与菜单显示同一 Agent 网关状态；切换模型只影响新请求；不可用命令有原因；退出时若有在用 Agent 配置，先提示保留后台或恢复后退出；恢复失败不显示「已关闭」，且保留 Agent 配置恢复入口。 |
| 10 | 既有工作流保留 | 从「设置 › 工具与扩展」完成一次 MCP、提示词、技能或供应商配置修改，重启后读回一致；CC Switch 数据只读预览后可应用到独立目录；主导航不增加旧应用入口，原字段和保存语义未被改名。 |
| 11 | 键盘与读屏 | 不使用鼠标完成第 1、3、6、8 项的核心路径；读屏能读出区域名、状态、禁用原因和验证依据；切页与卸载阅读器后焦点回到正确位置；200% 文本不丢失操作。 |
| 12 | 操作身份 | 同一意图重复提交只产生一次写入；回执丢失显示「结果未确认」，查询原 `operationId` 后只产生一次实际改动；新意图生成新身份；无读回不显示已保存，无真实请求不显示已验证。 |
| 13 | 动态状态时效与乱序 | 受控单调时钟下 10 秒未获新观测即降级；缓存重发不续期；断源、休眠恢复及墙上时间变化不保留旧就绪。注入同 epoch 乱序、重复包、旧 epoch 与旧数据代际，工作台和托盘均不回退；静态 `not_in_build` 不启动运行轮询。 |
| 14 | 身份登记与崩溃 | 丢弃登记响应后按原 intentKey 找回 ID，业务写入仍为零；相同键不同内容被拒。分别在步骤意图落盘后、写入后读回前中断并重启，未结操作可找回，未知步骤不重发、不被新意图绕过；终态详情清理后旧键仍不执行。 |
| 15 | 部分应用与恢复失败 | 第二步失败且第一步已生效时显示部分应用；补偿受权限或第三方改值阻断时显示恢复未完成及实际读回。重新核对后只恢复剩余自有改动，全部读回前不显示已回滚；含未知步骤时保留结果未确认及已完成证据。 |
| 16 | 阅读器键盘退出 | 仅用键盘进入阅读器、搜索、用 F6 和 Shift+F6 往返主导航，再切到 Agent；焦点、文件会话和卸载行为符合 §8.1。覆盖输入框、空阅读页、关闭标签、模态对话框和旧代际迟到事件；无权限扩张或焦点困住。 |
| 17 | 跨重启去重身份 | 重启和受支持的代际迁移后 runtimeEpoch 改变或数据换代，authorityId 保留；同一 intentKey 仍查到原 operationId，写入计数不增加。身份缺失、日志不匹配或重复活动副本均阻止写入；新建独立数据不能执行旧操作。 |
| 18 | 关联对象并发 | 并发触发接管与停网关、渠道改绑与网络刷新、同一设置项的接管与恢复，竞争方返回 operation_busy 且零业务写入。取得锁前修改依赖版本或绑定关系，提交被拒；无关资源可继续，未知操作重启后仍阻止冲突写入；在途验证结果不能为新版本背书。 |
| 19 | 公益签到（暂停，界面已移除） | 2026-12-10 起面板、导航入口与设置分组已删除，本行不在当前验收范围。恢复时按原场景重新实现并验收：导入导出的书签文件后，候选按规范化 origin 去重，危险 scheme、含凭据、本机／私网地址与带查询串的链接被拒，预览与确认期间受控外连计数为 0；确认后站点初始为禁用且未授权；没有连接器的站点启用被拒并说明原因；已启用站点的本地时间、时区与下次执行时间可读回，重启后同一当地日期不重复执行；凭据内容不出现在面板、日志或站点清单；移除后调度停止，凭据清理失败显示等待清理且不宣称已删除。 |

### 11.1 精读界面专项（对应 R1–R5，挂起）

> 2026-12-10 起精读挂起，本节与 R1–R5 保留为目标用例，当前不排期、不执行。

- 在默认／最小窗口、125%／150% 与键盘路径完成「打开 PDF → 开始精读 → 高亮评论 → 插入笔记 → 查找摘录 → 回原文 → 导出」，不新增顶层窗口，主工作台与三个后台不接收正文。
- 保存失败时切到 Agent、关闭标签或正常退出均不静默丢草稿；取消离开保留焦点和内容，成功保存后才切页，旧代际保存／定位回执不能改变新页面。
- 源文件缺失时笔记可管理，重选不同内容明确拒绝；列表空、搜索无结果、权限不足、损坏存储和导出取消各有不同提示，无“已保存”假状态。
- 颜色带可访问名称，读屏可识别引文／页码／评论／保存结果；窄窗笔记输入不受翻页快捷键干扰，F6 往返主导航不保存或丢弃尚未确认的草稿。

## 12. 未声明

- 不宣称已符合 WCAG 2.2 AA；不以本文替代独立审计。
- 不宣称完整工作台、真实客户端接管、托盘重构、阅读器或文件 IPC 已验收；浏览器和模拟原生传输的结果不替代 Windows 候选证据。
- 支持范围限总规格的 PDF 精读与 Markdown 只读阅读；不增加 EPUB、打印、OCR、PDF 正文编辑／批注写回、文献库或云同步，不改变旧程序、旧数据和系统默认打开方式。精读批注与笔记是 2026-12-09 新目标，不因本契约修订即宣称实现。
- 不新增模型、渠道、权限或请求交付语义；与设计稿冲突时以设计稿为准。
- 不宣称任何真实公益站适配器可用或站点条款已核验；公益签到暂停期间不以原型、截图或合成 connector 通过代替验收。
