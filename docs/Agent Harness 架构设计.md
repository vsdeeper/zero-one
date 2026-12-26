# Agent Harness 架构设计

本文档记录在本应用内实现 **agent harness** 的目标、关键决策、模块设计与里程碑。文中 Rust / TS 代码均为接口示意，实现细节以代码为准。阶段安排见第 6 节；M2 对原先阶段划分的调整见 6.1。

**读法**：先看第 1～3 节和第 6 节把握范围与阶段，再按模块查阅第 4 节。同一条约定只在对应设计章节写全，后文用交叉引用。

- [1. 目标与范围](#1-目标与范围)
- [2. 关键决策](#2-关键决策)
- [3. 总体架构](#3-总体架构)
  - [3.1 核心循环](#31-核心循环)
  - [3.2 模块落点](#32-模块落点)
- [4. 模块设计](#4-模块设计)
  - [4.1 模型层](#41-模型层servicesllm)
  - [4.2 Agent 循环](#42-agent-循环servicesagentrunnerrs)
  - [4.3 工具系统](#43-工具系统servicesagenttools)
  - [4.4 运行模式、权限与撤销](#44-运行模式权限与撤销permissionrs--checkpointrs)
  - [4.5 上下文与提示词](#45-上下文与提示词contextrs)
  - [4.6 会话持久化](#46-会话持久化db)
  - [4.7 IPC 与前端](#47-ipc-与前端)
  - [4.8 子 agent](#48-子-agentservicesagentsubagentrs)
  - [4.9 工作区与对话](#49-工作区与对话servicesworkspacers)
  - [4.10 调度 agent 与多个主 agent](#410-调度-agent-与多个主-agentservicesagentdispatcherrsm7)
- [5. 测试策略](#5-测试策略)
- [6. 里程碑](#6-里程碑)
  - [6.1 阶段安排说明](#61-阶段安排说明)
- [7. 平台差异](#7-平台差异)
- [附：主流 agent 的文件检索方式](#附主流-agent-的文件检索方式)
- [附：多 agent 形态取舍](#附多-agent-形态取舍)

## 1. 目标与范围

harness 是包在大模型外面的循环：把对话与可用工具发给模型，模型要求调用工具时由本机执行，把结果追加回对话后再次调用模型，直到模型给出最终答复。上下文管理、权限、流式输出、持久化都围绕这个循环展开。

**目标**

- 在选定工作区内理解内容、修改文件、执行命令验证。
- 模型能力使用云 API，API Key 沿用现有方案（系统凭据库，请求由 Rust 代发）。
- 全部能力在 Rust 后端实现，前端只负责展示与交互。

**非目标**

- 不建向量索引，不做语义检索（不引入 sqlite-vec / fastembed-rs）。
- 不引入 Python 运行时，不做本地模型推理。
- 不做角色之间自由对话的多 agent 协作（如规划、执行、审查角色互相对话）。多 agent 只采用自上而下的派发：调度 agent 直接回答问题、与用户讨论，需要做计划或执行时派发主 agent 并向其下达指令（见 4.10）；主 agent 派发子 agent（见 4.8）。各层之间只传递任务、指令与结论，不互相对话。
- 工作区记录、会话与计划随 `app.db` 同步；工作区里的真实文件不同步。不做多根可写工作区，一个工作区只有一个对话，不做多对话列表，见 4.9。参考工作区外的其他项目用「额外只读根」；用户点名的区外文件经审批后可读写，见 4.3 / 4.9。
- 第一版不做应用内整轮撤销与检查点；项目工作区可用 git 回撤。整轮撤销作为后期能力，见 4.4。

## 2. 关键决策

| 决策                                                                                                                   | 理由                                                                                                                                                                                                                                                                                                         |
| ---------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| 全部用 Rust 实现，不引入 Python                                                                                        | harness 只涉及 HTTP、工具执行、状态管理与事件推送；Python 生态优势在模型训练与本地推理，打包进桌面应用代价大（包体、跨平台构建、误报）                                                                                                                                                                       |
| 模型走云 API                                                                                                           | 免本地推理与模型分发，质量与上限由供应商保证                                                                                                                                                                                                                                                                 |
| 内部消息按「条目」建模，协议各写一个适配器                                                                             | 条目式模型可无损转换为 Chat Completions / Responses / Anthropic Messages，反向会丢失推理内容等信息                                                                                                                                                                                                           |
| 第一个适配器跟随主力模型，定为 Chat Completions                                                                        | 现有供应商为 DeepSeek；Chat Completions 是 OpenAI 之外各家通用的兼容标准                                                                                                                                                                                                                                     |
| 首个主力模型定为 `deepseek-flash`                                                                                      | 第一个适配器、默认提示词与工具描述都按该模型调优；用户仍可在已配置的供应商模型中改选                                                                                                                                                                                                                         |
| 子 agent 默认模型同为 `deepseek-flash`，可在输入框的模型设置弹窗中指定                                                 | 先与主力模型共用，减少供应商与适配器分叉；用户可在模型设置弹窗里改成其他已配置模型                                                                                                                                                                                                                           |
| 调度 agent 的模型与推理等级默认与主 agent 相同，可在模型设置弹窗中单独指定                                             | 它要直接回答问题、与用户讨论，还决定任务怎么拆，不默认降级，也不用低档思考；用户可换成更快的模型或调低推理等级。推理过程与主 agent 同样展示                                                                                                                                                                  |
| 子 agent 默认并发 4（按每个主 agent 合计）、每子 agent 默认 24 轮；二者均可在设置中改                                  | 有效并行通常 3～6 路；轮数高于通用 SDK 的 10，避免探索中途被掐断。token 先不设独立硬预算，靠轮数与模型上下文兜底                                                                                                                                                                                             |
| 模型决定调度，设置决定天花板；超限排队或强制收束，不走超限审批                                                         | 并发与轮数是费用和耗时闸门，不宜由模型自报上限。超并发排队、到轮数交回部分结论，比中途打断用户更合适                                                                                                                                                                                                         |
| 文件检索靠主动搜索（grep / glob / read），不建索引                                                                     | 索引会随 agent 编辑而过期；模型自行换关键词、顺着引用追踪的效果优于一次性召回；与 Claude Code、Codex CLI、Cline 的做法一致                                                                                                                                                                                   |
| 编辑采用「精确字符串替换 + 唯一性校验」                                                                                | 目前最稳的编辑方式；让模型输出 diff / patch 的出错率明显更高                                                                                                                                                                                                                                                 |
| 项目知识靠规则文件注入                                                                                                 | `AGENTS.md` 等直接拼进 system prompt，不走检索                                                                                                                                                                                                                                                               |
| 多 agent 分三层：调度 agent → 主 agent → 子 agent                                                                      | 调度 agent 与用户对话、读取文件回答问题并派发任务，主 agent 做计划与执行，子 agent 隔离搜索上下文、可并行、可用便宜模型；各层单向派发、只交回结论。角色对话式协作会因各自只看到局部上下文而做出互相矛盾的决定，token 消耗也成倍增加                                                                          |
| 用户平时与调度 agent 沟通，需要多轮指导某个任务时进入该主 agent 的视图直接对话                                         | 调度视图中的消息由调度 agent 判断是直接回答、派发新任务、向某个主 agent 下达指令，还是询问用户。单个任务的多轮指导放在它自己的视图中，消息直接送达：目标已经明确，运行模式由用户在该视图的输入框中切换，不需要调度 agent 判断；几个任务的对话不会混在一起，调度 agent 的上下文不被细节占满，也少一次模型调用 |
| 调度与主 agent 的视图放在同一区块，顶部固定为「调度」「任务」两个标签；右栏只放计划等辅助内容                          | 任务页用卡片列出全部任务，点击卡片进入视图，任务再多也不会挤满标签栏，也不需要用户逐个关闭标签。同一时间只看一个 agent 的对话，宽度充足；右栏留给计划，可以边看计划边对话                                                                                                                                    |
| 调度 agent 复用 runner，只有只读工具与调度工具，由事件触发                                                             | 能读文件才能自己回答问题、核对结果并把任务说明写准；不能写文件、不能执行命令，因此不占写入权。派发后立即返回，不等待主 agent，随时可以处理用户的新消息                                                                                                                                                       |
| 调度 agent 在用户已提出的要求范围内自主推进，超出范围先询问                                                            | 后续步骤用户已经说过的，不必每步确认；用户没提过的事、有明显取舍的方案与有歧义的需求由用户决定                                                                                                                                                                                                               |
| 多个主 agent 共用工作区，同一工作区同一时刻只有一个主 agent 写入                                                       | 主 agent 只有独立的上下文与视图，不各开 worktree，免去合并负担。写入权按工作区独占，不同工作区互不影响，不做冲突预判与合并；执行模式的新任务在写入权被占用时待命，释放后由用户确认开始，因为刚结束的任务常要多轮修复，自动开始会抢占写入权；计划与询问只读，可以并行                                         |
| 一个工作区只有一个对话和一个调度 agent，默认工作区是应用管理的普通工作区                                               | 写入权与主 agent 并发都按工作区划分，由一个调度 agent 统一安排，不会出现多个对话互相争用；上下文隔离由主 agent 承担，更早的内容用「新话题」切断。工具必须有根目录做沙箱，不属于任何项目的需求放在默认工作区                                                                                                  |
| 工作区、会话与计划存放在可同步的 `app.db`（用户数据根 `data/`）；本机绝对路径放在应用数据根的 `workspaces.json`        | 记录随库同步；路径换设备会失效，因此不进库。拉取换库时须等 agent 空闲，换库窗口内禁止重连主库，避免运行中的循环或新请求被关池打断                                                                                                                                                                            |
| 子 agent 用同一个 runner 递归实现，不引入框架                                                                          | 子 agent 只是换一份配置再跑一次循环；流式事件、审批、取消等核心需求都要深度定制，Rust 或 Python 的 agent 框架反而不好控制                                                                                                                                                                                    |
| 运行行为分执行、询问、计划；对话的默认模式是执行模式，输入区的模式选项只有询问和计划；执行模式下工作区内写文件自动执行 | 对齐日常改文件习惯：多文件改动不宜每次 diff 审批；写操作先靠 git 兜底，审批留给 shell 等更高风险动作；询问只读、计划先出方案再动手                                                                                                                                                                           |
| 计划模式产出计划正文 + 结构化待办；确认后同一会话续跑                                                                  | 正文写清约束、步骤与暂缓项；待办可勾选、可增补。确认后不另开执行子流程，按待办推进并回写完成状态                                                                                                                                                                                                             |
| 保留整轮撤销，优先级后移；通过对话指示撤销哪一轮                                                                       | 按单次工具调用撤销过细且容易和后续改动打架；项目工作区日常用 git 即可。应用内撤销面向「脏工作区 / 非 git 目录 / 只撤某一对话轮」，由用户在对话里指定轮次                                                                                                                                                     |
| 工作区保持单可写根；用户点名的区外文件经审批后可读写，参考其他项目另可用额外只读根                                     | 用户没有指定项目目录时，也常要处理自己点名的文件；逐文件审批让区外操作由用户把关。未点名的区外路径仍拒绝，避免误改、泄密面和回撤范围失控                                                                                                                                                                     |
| AI 界面用 Ant Design X：`@ant-design/x` + `@ant-design/x-markdown`；不用 `@ant-design/x-sdk`                           | 与现有 antd 6 / React 19 对齐。模型请求由 Rust 代发，前端只消费 Channel 事件，不走浏览器直连模型的 SDK                                                                                                                                                                                                       |
| 工作区列表放进现有应用侧栏，不做对话列表；切页继续用 `MenuKey`，切菜单不卸载聊天、不取消任务                           | 桌面应用不必上路由。选中工作区即进入它的对话，避免再开一列。切到工作台或其他工作区时，进行中的循环与流式界面都要保住                                                                                                                                                                                         |

## 3. 总体架构

agent 分三层。每个工作区一个调度 agent，由事件触发，自己回答问题、参与讨论，需要做计划或执行时派发主 agent 或向其下达指令；每个主 agent 在 runner 中闭环执行，可再派发子 agent。用户平时与调度 agent 沟通，也可以进入某个主 agent 的视图直接与它对话。调度层安排在 M7；此前每个会话只有一个主 agent，用户消息直接交给它（见 4.2）。

```mermaid
flowchart TD
    User[用户] -->|"调度视图中的消息；@ 只标明目标"| Disp[调度 agent]
    Disp -->|回答、讨论、询问、确认卡| User
    Disp -->|只读工具| Files[工作区文件]
    Disp -->|派发| MainA[主 agent A]
    Disp -->|"调整指令：下一次模型调用前注入"| MainA
    Disp -->|"取消指令：harness 立即停止"| MainB[主 agent B]
    User <-->|"主 agent 视图中直接对话、取消"| MainA
    MainA -->|完成、失败、需要用户补充| Disp
    MainB -->|完成、失败、需要用户补充| Disp
    MainA --> SubA[子 agent]
```

### 3.1 核心循环

调度 agent、主 agent 与子 agent 都运行下面这个循环，只是提示词、工具集与轮数不同；调度 agent 的触发方式与限制见 4.10。

```mermaid
flowchart TD
    A[用户输入] --> B[组装上下文：system prompt + 历史 + 工具定义]
    B --> C[调用模型（流式）]
    C --> C2{生成中收到插话？}
    C2 -- 是 --> C3[中断当前请求，保留已产生内容]
    C3 --> L[将插话追加为 User 条目]
    C2 -- 否 --> D{有工具调用？}
    D -- 否 --> K{有待注入的插话？}
    D -- 是 --> D2{工具开始前已有插话？}
    D2 -- 是 --> C3
    D2 -- 否 --> F[按运行模式做权限检查]
    F --> G[执行工具]
    G --> H[将结果追加到历史]
    H --> I{超过轮数上限或已取消？}
    I -- 否 --> K
    K -- 是 --> L
    L --> B
    K -- 否 --> E[输出最终答复，结束]
    I -- 是 --> J[终止并提示]
```

### 3.2 模块落点

遵循现有分层 `commands → services → db`。文件按设计落点列出，括号内为加入该文件的里程碑。

```
src-tauri/src/
  services/
    llm/                 模型层：条目模型、协议适配器、SSE 解析
      types.rs           内部条目与流式事件
      openai_chat.rs     Chat Completions 适配器（首个，M1）
      sse.rs             自行实现的 SSE 切分（M1）
    agent/               harness 主体
      runner.rs          agent 循环（可重入）、取消、轮数上限、插话中断
      config.rs          AgentConfig：提示词、工具集、模型、轮数
      session.rs         会话表；M5 之前在进程内，M5 起与库同步
      steer.rs           插话队列
      events.rs          带 agent 标识的事件分发
      context.rs         system prompt 与本轮工作区说明
      tools/             工具注册表
        sandbox.rs       路径沙箱
      permission.rs      运行模式与审批（M3 / M4）
      subagent.rs        子 agent 派发（M6）
      dispatcher.rs      调度 agent：事件触发、上下文组装、调度工具（M7）
      write_lock.rs      工作区写入权与待命状态（M7）
      checkpoint.rs      整轮撤销的检查点（M8）
    workspace.rs         工作区登记、路径规范化与去重、可用性检查、默认工作区
    path_open.rs         用系统默认程序打开工作区内路径
  db/workspaces.rs       主库中的工作区仓储；M2 建 workspaces，M5 增加会话与条目表
  dto/agent.rs           跨 IPC 的启动 / 插话入参、事件 DTO（ts-rs 生成）
  dto/workspace.rs       工作区 DTO
  commands/agent.rs      agent 命令，仅转发；M4 起增加审批，M5 起增加会话，M7 起增加调度相关命令
  commands/workspace.rs  工作区的列出、登记、移除、重新指定路径，仅转发
  commands/path_open.rs  打开工具卡片上的路径，仅转发
src-tauri/migrations/        主库迁移

src/
  lib/api/agent.ts       类型化 IPC 封装
  lib/api/workspace.ts
  lib/api/path-open.ts
  features/agent/        聊天页（Ant Design X）；M7 起分调度视图、任务页与主 agent 视图
  components/workspace-list/  侧栏工作区列表（M5）
```

## 4. 模块设计

### 4.1 模型层（`services/llm/`）

**内部条目模型**：一轮对话是一串条目，而不是「消息里挂 `tool_calls`」。

```rust
pub enum Item {
    System { text: String },
    User { text: String },
    AssistantText { text: String },
    /// 推理内容；opaque 用于协议要求原样回传的加密推理（如 Responses）
    Reasoning { text: Option<String>, opaque: Option<String> },
    ToolCall { id: String, name: String, arguments: String },
    ToolResult { call_id: String, output: String, is_error: bool },
}

pub enum StreamEvent {
    TextDelta(String),
    ReasoningDelta(String),
    ToolCall { id: String, name: String, arguments: String }, // 参数拼接完成后才发出
    Usage { input_tokens: u64, output_tokens: u64, cache_hit_tokens: Option<u64>, cache_miss_tokens: Option<u64> },
    Done { stop_reason: StopReason },
}

#[async_trait]
pub trait ModelAdapter: Send + Sync {
    async fn stream(
        &self,
        req: ModelRequest, // 条目、工具定义、模型名、是否思考、推理强度、最大输出 token
        cancel: CancellationToken,
    ) -> AppResult<BoxStream<'static, AppResult<StreamEvent>>>;
}
```

**Chat Completions 适配器要点**

- 使用 reqwest 的 `stream` feature，用 `bytes_stream()` 读取 SSE。SSE 切分在 `sse.rs` 自行实现，只处理 `data` 与 `[DONE]`。
- 流式下 tool call 的 `arguments` 是分片到达的，按 `index` 累积，流结束（`finish_reason`）后再整体发出。
- DeepSeek 的推理增量在 `reasoning_content`，统一映射为 `ReasoningDelta`，不混入正文。回传历史时把推理写回 assistant 的 `reasoning_content`；思考中取消或只留下 tool calls 时，assistant 的 `content` 仍写成空字符串，不能为 null。
- 开启思考时发送 `thinking.type = enabled`，有强度再带 `reasoning_effort`；关闭思考时发送 `thinking.type = disabled` 且 `reasoning_effort = none`。
- 请求带 `stream_options.include_usage = true`。用量里读取 `prompt_tokens`、`completion_tokens`，以及可选的 `prompt_cache_hit_tokens`、`prompt_cache_miss_tokens`。模型配置了最大输出 token 时写入 `max_tokens`，未配置则不发该字段。
- 一次返回多个 tool call 时，下一轮请求必须为**每个** `tool_call_id` 都带上结果，否则接口直接报错。工具尚未执行就被取消、插话打断或达到轮数上限时，由 runner 为这些调用补错误结果。
- 内置供应商目录以 DeepSeek 为起点。前端把目录里的 `baseUrl` 传给后端；后端没有覆盖地址时，只对 `deepseek` 回落到 `https://api.deepseek.com`，其他供应商返回可读错误。

**HTTP 客户端**：现有 `http::client::build_http_client` 设置了 15 秒**总超时**，会切断长时间的流式响应。模型请求走单独的 `build_llm_http_client`：连接超时 15 秒、读取空闲超时 120 秒，不设总超时，整体时长由取消与轮数上限控制。

**后续适配器**

- Responses：OpenAI 模型专用，使用 `store: false` 无状态模式，每轮发送完整历史，并回传加密推理内容（对应 `Reasoning.opaque`）以保持跨轮推理。
- Anthropic Messages：Claude 模型；部分国内厂商也提供兼容接口。

不使用 Responses 的 `previous_response_id` 有状态模式：harness 需要自行掌控完整历史，才能做截断、压缩、本地持久化与中途切换模型。

### 4.2 Agent 循环（`services/agent/runner.rs`）

runner 从第一版起就按**可重入**设计：所有差异都由参数传入，不依赖全局状态。调度 agent、主 agent 与子 agent 调用的是同一个函数，只是配置不同。

```rust
pub struct AgentConfig {
    pub kind: AgentKind,              // Main；M6 起再加 Explore 等，M7 加 Dispatcher
    pub system_prompt: String,
    pub tool_set: ToolSet,            // 工具注册表的子集；随运行模式与里程碑变化
    pub provider_id: String,
    pub model: String,                // 子 agent 默认 deepseek-flash，可被设置覆盖
    pub max_turns: u32,               // 子 agent 默认 24，可被设置覆盖；主 agent 为 40，调度 agent 为 24
    pub token_budget: Option<u64>,    // 第一版子 agent 不设独立硬预算，保持 None
    pub can_spawn: bool,              // 主 agent 在 M6 起打开；子 agent 与调度 agent 为 false
    pub reasoning_enabled: bool,
    pub reasoning_effort: Option<String>,
    pub max_output_tokens: Option<u64>,
}

/// 调用方先把用户输入追加为 User 条目，再把当前历史交给 runner
pub async fn run(
    config: AgentConfig,
    items: Vec<Item>,
    adapter: Arc<dyn ModelAdapter>,
    cancel: CancellationToken,
    events: EventSink,                // 内部携带 agent_id，转发到前端 Channel
    steer: SteerQueue,
    runtime: RunContext,              // 工作区根目录、生成阶段标记与插话中断通知
) -> Result<RunOutcome, RunFailure>;
```

循环主体：

```rust
for turn in 0..max_turns {
    let events = adapter.stream(build_request(&items, &tools), cancel.clone()).await?;
    let (assistant_items, tool_calls) = consume(events, &channel).await?; // 边收边推给前端
    items.extend(assistant_items);

    if tool_calls.is_empty() {
        return Ok(());
    }
    // 只读工具可在同一批内并发；写文件与 shell 按顺序执行。M3 起按运行模式做权限检查
    for call in tool_calls {
        let output = match permission.check(&call).await {
            Decision::Allow => tools.run(&call, &cancel).await,
            Decision::Deny(reason) => ToolOutput::error(reason),
        };
        items.push(Item::ToolResult { call_id: call.id, output, .. });
    }
}
// 超过最大轮数：结束循环，交回已有内容并标明「已达上限」（子 agent 作为 ToolResult 回传）
```

- **终止条件**：模型不再调用工具、达到 `max_turns`、用户取消、出现不可恢复的错误（鉴权失败、网络中断、回复达到长度上限、模型未正常结束本次生成）。达到轮数上限时交回已有结论并标明「已达上限」，不当成完整结果，也不因此向用户申请加轮数。循环失败时仍保留已写出的条目，便于界面留下半截回复。
- **工具错误不中断循环**：参数解析失败、文件不存在等都作为 `is_error` 结果交回模型，让它自行修正。
- **取消**：用 `tokio_util::sync::CancellationToken` 贯穿模型请求与工具执行；取消时中断 HTTP 流并结束正在运行的进程。取消是硬停，与插话不同。`agent_cancel` 必须带上前端轮次：启动尚未登记时先记下，对上后再停；本轮已结束后的迟到取消忽略，避免误伤下一轮。退出应用时取消所有进行中的循环。
- **并行工具调用**：只读工具（含只读子 agent）可并发执行；写文件与 shell 按顺序执行，避免互相干扰。同一批工具的结果仍按调用顺序写回历史。
- **会话与循环**：调度 agent 与每个主 agent 同时各只有一个顶层循环。运行句柄按会话登记在 `AppState`。调度层之前（M2～M6）每个会话只有一个主 agent，`agent_id` 固定为 `main`。M5 之前会话与条目不落库。子 agent 在所属主 agent 的循环内部运行，不单独占用会话。切前端菜单、切到另一个工作区或视图都不取消循环，见 4.7。

**插话**

任务执行中允许用户再发消息。界面与文档统一称「插话」；命令名保留 `agent_steer`。不新开第二个顶层循环，而是把消息投入当前循环的插话队列。插话可能是补充、追问、改变方向或其他内容。

调度层之前（M2～M6）：会话只有一个主 agent，插话直接进入它的队列；harness 不预先判断其意图，注入后由模型根据内容判断。调度层（M7）起，消息交给所在视图的 agent：调度视图中的消息交给调度 agent，主 agent 视图中的消息直接交给该主 agent，对方运行中都按插话处理。主 agent 的队列同时接收用户插话与调度指令，按到达顺序注入。纠偏在工具开始执行前会中断当前生成，见 4.10；取消后的处理沿用下列规则。

注入时机：

- 一次模型请求在发出时已带上当时的全部消息，生成过程中无法把新消息送进同一次流，也不能暂停后从原处继续。因此工具尚未开始执行时收到插话（含思考、正文输出，以及模型已给出工具调用但本机尚未开始执行），立即中断当前模型请求，保留已产生的思考和正文，把队列中的插话按到达顺序追加为 `User` 条目，再发起新的模型请求。已消耗的 token 不退回。
- 工具已经开始执行时收到插话，不中断当前这一批工具调用（含写文件、shell、子 agent）。等这批跑完并把真实结果写回历史后，再按到达顺序注入插话，下一次模型调用即可看到。

界面与队列：

- 用户发送插话后，消息流立即显示该插话，并用 `Bubble.Divider` 标明「插话」，插话正文按普通用户消息靠右显示。此时插话已进入队列，模型要到下一次请求才读到它。
- 多条插话按顺序注入，不丢弃。
- 插话不自动批准或拒绝挂起中的审批；用户仍须点允许 / 拒绝，或改用取消。
- 插话只进入主 agent 上下文。主 agent 根据插话内容判断意图，再决定是否取消仍在运行的子 agent、改待办或调整后续步骤。
- 计划模式确认前、确认后执行中，都可以插话。
- 模型给出最终答复时若队列里还有插话，不结束本轮，注入后再继续。
- 插话请求到达时若这一轮已经结束，把这条消息作为下一条普通用户消息，开始新的一轮。前端发送插话时带上它认为正在运行的轮次，以及当时是否认为本轮仍在运行。启动尚未登记、但前端认为本轮在跑时，插话先按目标轮次暂存，登记后再入队。

取消与失败：

- 用户取消当前任务时，尚未注入的插话不再交给模型，下一次发送时也不自动带入模型上下文。界面上已经显示的插话气泡保留，分隔线仍写「插话」，是否注入不改界面用词。用户若仍希望模型处理这条内容，需要重新发送。
- 该轮取消后才到的「运行中插话」直接标为未生效，不再按空闲路径开新一轮。启动失败或本轮循环失败后，同样丢掉针对该轮的迟到运行中插话。

**必须从第一版就预留的扩展点**（以后再补改动面很大）：

1. `run` 接收 `AgentConfig`，不写死提示词、工具集与模型。
2. 事件从一开始就带 `agent_id` 与 `parent_agent_id`。
3. 工具注册表支持按访问级别或名称取子集。
4. 可写的工作区根目录、以及已附加的只读根，都放在 `ToolContext` 里传入，不做全局配置；可写根以后可指向 worktree。
5. 取消一律用 `CancellationToken`，不用布尔标志，子任务用 `child_token()`。
6. 持久化的条目带 `agent_id`（见 4.6）。
7. runner 从第一版就接收插话队列，执行中可注入 `User` 条目，不另起顶层循环。
8. 主 agent 的标识、运行句柄、插话队列与取消令牌按 agent 维度登记，不假设一个会话只有一个主 agent；队列条目区分来源（用户插话 / 调度指令）。调度层在 M7 新增上层。runner 在工具开始执行前收到插话时中断当前模型请求，保留已产生的思考内容和正文，并在注入后发起新的模型请求；M2 起对用户插话启用这一能力，M7 的调度纠偏沿用同一时机。

### 4.3 工具系统（`services/agent/tools/`）

```rust
#[async_trait]
pub trait Tool: Send + Sync {
    fn name(&self) -> &'static str;
    fn description(&self) -> &'static str;   // 写清何时用、参数怎么填、返回什么
    fn parameters(&self) -> serde_json::Value; // JSON Schema
    fn access(&self) -> Access;               // ReadOnly / Write / Execute，用于权限策略
    async fn run(&self, ctx: &ToolContext, args: serde_json::Value) -> ToolOutput;
}
```

**首批工具**

| 工具             | 访问级别 | 要点                                                                                                                                                                                                                         |
| ---------------- | -------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `read_file`      | 只读     | 支持 `start_line` / `end_line`（从 1 开始，含两端）；输出带行号；不限制读取大小，指定行范围时返回该范围的全部内容，未指定时返回整个文件；读取不需要审批；拒绝二进制文件和非 UTF-8 文件。图片等非文本文件的读取能力以后再扩展 |
| `list_dir`       | 只读     | 遵守 `.gitignore`；不限制深度与条数，列出目标目录下的全部层级和条目。`path` 省略时列出工作区根目录；目录以 `/` 结尾                                                                                                          |
| `glob`           | 只读     | 用 `ignore` crate 遍历，按修改时间从新到旧排序；不限制返回的路径数量。`path` 省略时从工作区根目录查找；模式不含 `/` 时匹配任意目录下的文件名                                                                                 |
| `grep`           | 只读     | 用 `grep-searcher` + `grep-regex`（ripgrep 底层库）；输出 `路径:行号:匹配行`；可用 `glob` 过滤文件，可用 `case_insensitive` 忽略大小写；不限制匹配条数，不截断匹配行                                                         |
| `edit_file`      | 写       | 精确替换，匹配不唯一或不存在时返回错误并要求补充上下文                                                                                                                                                                       |
| `write_file`     | 写       | 仅用于新建文件或整体重写                                                                                                                                                                                                     |
| `run_shell`      | 执行     | 需审批；带超时；取消时结束整个进程树；输出截断                                                                                                                                                                               |
| `spawn_agent`    | 派发     | 仅 `can_spawn` 的 agent 可见；派发只读子 agent，返回其最终结论（M6，见 4.8）                                                                                                                                                 |
| `dispatch_agent` | 调度     | 仅调度 agent 可见；用任务标题、任务说明与运行模式派发主 agent，立即返回（M7，见 4.10）                                                                                                                                       |
| `steer_agent`    | 调度     | 仅调度 agent 可见；向指定主 agent 下达调整指令，立即返回（M7，见 4.10）                                                                                                                                                      |
| `cancel_agent`   | 调度     | 仅调度 agent 可见；停止指定主 agent，立即返回（M7，见 4.10）                                                                                                                                                                 |
| `ask_user`       | 调度     | 仅调度 agent 可见；向用户显示确认卡并结束本次运行，用户决定后再次触发（M7，见 4.10）                                                                                                                                         |
| `undo_round`     | 写       | 后期工具：按对话轮次还原该轮写过的文件；由用户在对话中指示后调用，见 4.4                                                                                                                                                     |

**通用约束**

- **路径沙箱**：实现放在 `tools/sandbox.rs`。写类工具（`edit_file` / `write_file`，以及后期 `undo_round`）解析后须位于当前工作区可写根之内，用户点名并经审批的区外文件除外。只读工具（`read_file` / `list_dir` / `glob` / `grep`）默认同此；若已附加额外只读根（M8），只读工具还可进入这些根。`ToolContext` 预留 `extra_read_roots`，M8 之前为空。一律处理 `..` 与符号链接逃逸。用户未点名的区外路径一律拒绝；用户点名的区外文件按下文「用户点名的区外文件」处理。
- **用户点名的区外文件**：这项能力随 M4 的审批机制安排；M4 之前，区外路径一律拒绝。默认工作区与项目工作区的对话都适用。用户在对话中明确给出工作区外的文件路径后，读写该文件都需要审批。授权按任务生效：同一个主 agent 首次操作某个文件时审批，批准后它再操作这个文件不再重复审批；拒绝后它不再访问该文件，除非用户再次点名；其他主 agent 操作同一文件时重新审批。调度 agent 只能读取，批准后在当前话题内有效。调度层（M7）之前只有一个主 agent，授权同样在当前话题内有效（「新话题」见 4.9）。
  - 只限用户点名的文件本身，不扩大到它所在目录或其他文件。模型自行提出的区外路径仍拒绝。
  - 运行模式的限制照常生效：询问模式与计划确认前只能读取，不能修改。
  - 审批卡展示文件的完整路径与操作类型（读取 / 修改）；修改时展示改动内容。
  - 应用数据根、用户数据根本身及其子目录中的文件（默认工作区除外）、磁盘根目录不可通过点名访问。
  - 点名的文件位于另一个已登记工作区时，修改仍受该工作区的写入权约束：该工作区的写入权被其他主 agent 持有时，这次修改等待其释放，避免同时写入。
  - 区外文件的修改同样先写临时文件再整体替换；后期检查点记录其修改前内容。
- **额外只读根（参考其他项目）**：用户在对话中给出路径，或经目录选择框挑选后，将该目录加入当前话题的只读根，调度 agent 与此后在该话题内派发的主 agent 都可读取。模型不得自行把未点名的盘符或目录加成只读根。附加根只开放只读工具；要改其中的文件，由用户点名该文件并经审批，或把那个项目登记为工作区并在该工作区中处理，或另走经批准的 shell。附加根须是已存在的目录，且不能是应用数据根、用户数据根本身或其子目录（与登记工作区的限制同类）；磁盘根目录拒绝。开始新话题后，附加的只读根对调度 agent 与之后派发的主 agent 失效，已派发的主 agent 保留到结束；用户撤销附加时，对所有 agent 立即失效。
- **只读工具的输出大小**：`read_file`、`list_dir`、`glob`、`grep` 的结果不设行数、条数或字符上限，也不为读取增加审批。这样可以减少实现复杂度和用户审批，避免截掉模型需要的内容。`read_file`、`grep` 的工具描述和 system prompt 引导模型：查找特定内容时，先用 `grep` 定位，再用 `read_file` 指定行范围读取附近内容；需要了解整个文件时，再读取整个文件。工具结果连同对话历史超出模型上下文窗口时，上游接口可能拒绝下一次请求；此时向用户提示错误，并保留已有对话内容。`run_shell` 的输出截断见上表，属于 M4。
- **换行符**：Windows 下文件常为 CRLF，而模型给出的文本通常是 LF。`edit_file` 匹配前统一换行符，写回时保留文件原有风格。
- **编码**：非 UTF-8 文件返回可读错误，不静默乱码写回。
- **原子写入**：`edit_file` / `write_file` 先写同目录临时文件，再整体替换原文件，并发读取不会读到写了一半的内容。
- **工具描述**：工具描述的质量对效果的影响往往大于实现本身，需要随评测持续迭代。

### 4.4 运行模式、权限与撤销（`permission.rs` / `checkpoint.rs`）

本节从 M3 起。M2 的主 agent 只有四个只读工具。

运行行为分为执行、询问、计划三种**运行模式**，决定本轮可用工具与是否打断用户。

输入区的模式选择只提供「询问」和「计划」：

- 点击输入框左侧的 `+`，在菜单中选择询问或计划，两者互斥。
- 选中后，`+` 右侧显示带模式名称和 `×` 的标签，点击 `×` 移除标签。
- 对话的模式按会话保存，字段为 `agent_sessions.mode`，取值为执行 / 询问 / 计划，默认执行。发送消息后标签保留，直到用户点击 `×` 移除，或改选另一种模式。M5 之前会话不落库，模式先跟着内存会话走，会话表建立后再写入该字段。
- 没有选中标签时，对话处于默认的执行模式。执行模式不出现在选择菜单中。移除标签后，对话回到默认的执行模式。
- M7 起，`agent_sessions.mode` 是调度视图中的对话模式；每个主 agent 视图的输入框另有自己的模式标签，对应 `main_agents.mode`，两者互不影响，规则见 4.10「运行模式」。

| 模式     | 工具范围                                                                                | 写文件（工作区内）         | shell / 其他高风险 |
| -------- | --------------------------------------------------------------------------------------- | -------------------------- | ------------------ |
| **执行** | 只读 + 写文件 + shell（及后续派发子 agent）                                             | **自动执行**，不逐文件审批 | 需审批             |
| **询问** | 仅只读（`read_file` / `list_dir` / `glob` / `grep`）                                    | 不可用                     | 不可用             |
| **计划** | 先只读梳理，产出**计划正文 + 结构化待办列表**；用户确认后再按**执行**策略执行改动与命令 | 确认计划前不可写           | 确认计划前不可用   |

**计划模式**

- **计划正文**：Markdown，写清目标、约束、做法、验收方式，以及明确暂缓 / 不做的项。
- **待办列表**：结构化条目（标题、可选说明、状态：待办 / 进行中 / 完成）。模型生成初稿；用户确认前可改、可增删。执行中随进度回写状态。
- **确认前**：只读工具可用，不写文件、不跑 shell。
- **确认后**：由**同一个主 agent** 续跑，不另开执行子流程。随后按执行模式的权限执行；计划正文与待办保留在会话中，便于对照。
- 用户可只确认部分待办，未确认的项不执行。
- 确认前或执行中，用户都可插话（见 4.2）；插话的意图由模型判断。

补充约定：

- **不默认「每文件 diff 审批」**：任务常改多个文件，逐次确认摩擦过大。执行模式下工作区内的 `edit_file` / `write_file` 直接落盘。审批 UI 仍可为 shell（及危险命令）展示完整命令与工作目录；若用户主动收紧策略，也可对单次写操作展示 diff 再批准，但不作为默认路径。工作区外的参考读取走用户点名的额外只读根；用户点名的区外文件经审批后可读写，不靠模型自行出界。
- **权限记忆按工作区隔离**：后续可加命令白名单、「本任务内始终允许 shell」「在此工作区始终允许 shell」等，存在该工作区的 `settings` 中，不跨工作区生效，也没有全局一键放行。
- **审批挂起**：需审批的工具执行前推送 `ApprovalRequired`，用 `tokio::sync::oneshot` 挂起；前端调用 `agent_approve` 带上决定后唤醒。取消某个 agent 时，它挂起的审批视为拒绝。调度层（M7）起，审批卡在输入框上方的「待审批」浮层中由用户操作：主 agent 视图只列该任务的审批，调度视图汇总本工作区的全部审批，在任一处处理后两处同时移除。调度 agent 不能代用户批准。
- **多个主 agent 的写入**（M7）：运行模式按主 agent 生效。派发时由调度 agent 按任务选择，不得高于用户在调度视图中最近一条消息发送时对话的模式；之后用户可在该主 agent 的视图中自行切换（见 4.10「运行模式」）。同一工作区同一时刻只有一个主 agent 持有写入权，不同工作区互不影响。执行模式的主 agent 在写入权被占用时待命，释放后由用户确认开始；询问模式与计划模式确认前只读，不需要写入权；计划确认后进入执行，同样需要写入权。见 4.10。
- **子 agent 的权限**：只能是父 agent 的子集，且不得超过当前运行模式允许的范围；子 agent 的审批请求走同一套机制冒泡到前端，并标明来自哪个 agent。
- **第一版写文件兜底**：项目工作区优先用 git 回撤。默认工作区往往不是 git 仓，改错需自行恢复，直到 M8 整轮撤销。
- **整轮撤销（后期，见 M8）**：保留，但不进入 M3 主路径。粒度是**对话轮次**：用户发送一条消息，到该次 agent 循环结束（含中间多次模型调用与工具执行）。这与 runner 的 `max_turns`（模型调用次数）不是同一概念。
  - 只撤销该轮 agent 写过的文件：已有文件回到该轮开始前，该轮新建的文件删除。对话记录默认保留。
  - **不做**按单次 `edit_file` / `write_file` 撤销。同一文件常被连续改多次，跳着撤中间某一次会得到半旧半新的内容。
  - **主交互是对话指示**：用户说「撤销上一轮」「撤销第 3 轮」「撤销改登录的那一轮」。模型识别轮次后调用 `undo_round`，由 harness 按检查点还原；禁止模型再用 `edit_file` 把内容改回去冒充撤销。轮次对不上或有歧义时先询问用户。
  - 每轮需要稳定标识（会话内递增的轮次号，外加该轮用户消息摘要），便于对话里指认。
  - 若该轮之后文件又被改过（后续轮次或用户手改），还原前检测冲突并提示，避免静默覆盖。
  - `undo_round` 视为写操作：询问 / 计划确认前不可用；执行模式下因用户已明确要求撤销，直接执行。
- **检查点（与整轮撤销同期，M8）**：该轮每次写文件前保存原内容（新建文件记为「不存在」），按对话轮次归档。检查点按工作区归属，存放在用户数据根下的 `checkpoints/`（见 4.6），不进可同步的 `data/` 工作区。没有检查点时，`undo_round` 不可用，提示改用 git。

### 4.5 上下文与提示词（`context.rs`）

默认提示词与工具描述先按主力模型 `deepseek-flash` 调优；更换主力模型后需重看工具调用是否稳定。

system prompt 注入：

- 助手身份：称为「智能助手」，提示词写作「你是 Zero One 中的智能助手」。工作区中不一定是代码，可能是设计资料、文档或其他文件；要求根据当前任务和工作区中的内容决定处理方式。处理文件时仍遵守下面的工具使用准则。
- 回复语言：要求简洁回答，使用用户当前消息所用的语言；用户明确要求使用某种语言时，按用户的要求回答。
- 操作系统与 shell：Windows 为 PowerShell，macOS 为 zsh，其他平台为 bash。否则模型容易写出与当前环境不符的命令。
- 当前日期。具体工作区根路径不写入 system prompt，避免重新指定路径后改写请求开头。M8 起把已附加的只读根写入提示词。M4 之前还写明：工具只能访问当前工作区内的路径，工作区外的路径会被拒绝。M4 起按 4.3 说明用户点名的区外文件；M8 起再说明额外只读根。
- 当前工作区路径的说明：作为内部 `System` 条目，适配器转成 `system` 消息。说明声明「从这条消息起」的工作区根路径。还没有说明，或最后一条说明的路径与当前根路径不同时，在最新用户消息之前追加一条新说明；路径相同则不改历史，旧说明留在原处。当前路径以最后一条说明为准。重新指定路径后（M5 之前还包括同一会话切换工作区），对话历史里仍保留此前的说明和回答中的旧路径，模型可能沿用旧路径；把新路径放在当前问题旁边，便于模型以最后一条说明为准。system prompt 同时说明当前路径以历史中最后一条工作区说明为准。
- 工作区根目录的 `AGENTS.md`（及按约定引用的规则文件），设长度上限。这项从 M5 起注入；M7 起调度 agent 同样注入，便于了解项目并写准任务说明。
- 工具使用准则：先搜索再修改、编辑前必须读过文件、不确定时询问用户。查找特定内容时，先用 `grep` 定位，再用 `read_file` 指定行范围读取附近内容；需要了解整个文件时，再读取整个文件。
- （M8 整轮撤销起）撤销某轮改动必须调用 `undo_round`，不得用编辑工具把文件改回去；轮次不明确时先问用户。

上下文管理分阶段：

1. 第一版：只读工具结果不截断。后端从模型流里取出每轮 token 用量并推送 `Usage` 事件，同时记下上游返回的 `prompt_cache_hit_tokens` 与 `prompt_cache_miss_tokens`（未返回则为空）并写入应用日志；界面统计和接近上限时提示用户开始新话题放在 M5。
2. M7：自动压缩，把早期轮次总结为摘要条目，保留最近若干轮原文，调度 agent 与主 agent 共用。每个工作区只有一个长期对话，不能只靠用户开始新话题控制长度。调度 agent 还会去掉以往运行中的只读工具结果，见 4.10。

### 4.6 会话持久化（`db/`）

工作区、会话与条目存放在可同步主库 `app.db`，位于用户数据根下的 `data/`。应用数据根只放本机私有文件。用户数据根为家目录下的 `.zeroone`（Windows 一般为 `%USERPROFILE%\.zeroone\`，macOS / Linux 为 `~/.zeroone/`；后两者默认隐藏该目录）。

M2 在 `app.db` 建 `workspaces` 表并持久化工作区登记，仓储在 `db/workspaces.rs`，迁移目录是 `src-tauri/migrations/`。M5 之前会话与条目放在进程内，前端会话 id 在聊天运行时创建时生成。`agent_sessions`、`agent_items` 在 M5 加入，用于会话持久化。

文件位置：

```
<应用数据根>/                 本机私有，不同步（Windows 一般为 %APPDATA%\com.zeroone\）
├── settings.json             界面偏好
├── sync.json                 同步状态
└── workspaces.json           用户工作区 id → 本机路径

<.zeroone>/                   用户数据
├── data/                     可同步，镜像到云盘
│   ├── app.db                主库：工作区登记、会话、条目、计划
│   └── assets/               对话资源，按内容哈希存放
├── workspaces/default/       默认工作区的根目录，文件不同步
└── checkpoints/              后期：按对话轮次保存写前原内容，按工作区分目录
```

本机绝对路径不进库：换设备后路径会失效。用户工作区的路径写在 `workspaces.json`；默认工作区路径由本机 `.zeroone/workspaces/default/` 算出。对话附件复制到 `data/assets/<内容哈希>`，库中只记元数据；回显读取这份副本。工作区文件与用户点名的区外文件不复制进 `assets/`。

拉取会关池并整体替换 `app.db` 与 `data/` 资源。有 agent 轮次正在运行时拒绝拉取。拉取全程处于换库窗口：关池后禁止普通连接、工作区与后台重连重新打开主库，仅同步编排在换库后专用重连。拉取在关池前持有工作区锁，等正在进行的登记结束。新的对话与工作区列表、写入返回可读错误。换库成功后先补齐默认工作区登记，再记录同步基准；其后任一步失败仍写入 `sync.json` 失败状态，错误带备份路径。主库已替换后若重连失败，须清掉默认工作区就绪标记，后续连库再补登记。拉取失败后前端须刷新依赖库内容的查询，因为主库可能已被替换。同步是整库覆盖，不合并；拉取前若本机有改动，确认弹窗提示将覆盖本机数据（含工作区登记）。

用 SQLite 库文件而不是 JSON 文件：条目在运行中逐条追加写入，还需要按工作区读取对话、分页加载历史。路径常量与解析沿用 `db::paths` 的约定，`ResolvedPaths` 包含 `user_dir`、`data_dir`、`assets_dir`、`default_workspace_dir` 与 `workspaces_path`。

示意结构：

- `workspaces`：`id`（默认工作区固定为 `default`）、`name`、`kind`（`default` / `user`）、`settings`（JSON：权限记忆、默认模型等）、`created_at`、`last_opened_at`。不含本机路径。
- `agent_sessions`：`id`、`workspace_id`（非空且唯一，每个工作区一条，首次进入时创建）、`provider_id`、`model`、`mode`（对话的模式：执行 / 询问 / 计划，默认执行）、`created_at`、`updated_at`；计划模式还保存当前计划正文与待办列表（可进 `settings` 同类 JSON 字段，或独立列，实现时再定表结构），M7 起计划归属各主 agent。计划正文存在库中，可导出为 Markdown。
- `agent_items`：`id`、`session_id`、`agent_id`、`parent_agent_id`、`seq`、`kind`、`payload`（JSON）、`created_at`。调度指令条目的 `payload` 带改写后的指令与用户原话；用户在主 agent 视图中直接发送的消息是该主 agent 的普通 `User` 条目。「新话题」分隔也是一种条目。对话附件在 payload 中记附件 id，文件本体在 `data/assets/`。
- `main_agents`（M7）：`id`、`session_id`、`title`、`task`（派发时的任务说明）、`mode`（主 agent 的运行模式：执行 / 询问 / 计划，派发时确定，开始新一轮时可变更）、`mode_set_by_user`（用户是否在该主 agent 的视图中切换过模式）、`status`（待命 / 可执行 / 运行中 / 完成 / 失败 / 达到上限 / 用户取消 / 调度取消 / 已中断）、`summary`（交给调度 agent 的结论摘要）、`changed_files`（改动的文件清单）、`created_at`、`finished_at`。

条目按 `seq` 追加写入，恢复会话时按序重建；DB 实体经 `dto` 映射后再跨 IPC 返回。

调度层（M7）之前，主 agent 的 `agent_id` 固定为 `main`。M7 起，调度 agent 固定为 `dispatcher`；每个主 agent 使用派发时生成的 id，`parent_agent_id` 指向 `dispatcher`。子 agent 用派发它的 `spawn_agent` 调用 id 作为 `agent_id`，这样恢复会话时能把子 agent 的过程挂回对应的工具调用卡片。

重建某个主 agent 的模型上下文时只取该主 agent 自己的条目，子 agent 的中间过程与其他主 agent 的条目都不进入。调度 agent 的上下文范围见 4.10。M7 之前，主 agent 的上下文从最近一个「新话题」分隔之后开始。

### 4.7 IPC 与前端

**命令**（只做接收与转发）

对话循环（M1 / M2）：

- `agent_start(request, channel)`：启动一轮循环，事件经 `tauri::ipc::Channel` 推送。`request` 含 `session_id`、`turn_id`、`input`、`provider_id`、`model`、`base_url`、`reasoning_enabled`、`reasoning_effort`、`max_output_tokens`、`workspace_id`。会话已有循环在跑时拒绝再次 `agent_start`。启动前检查工作区存在且可用，不可用时返回可读错误。供应商元数据由前端传入，API Key 仍由 Rust 读凭据库。
- `agent_steer(request, channel)`：执行中插话。`request` 在启动参数之外还有 `steer_id`、`expect_running`。写入当前循环的插话队列时返回 `queued`；本轮已经结束时，作为下一条普通用户消息开始新的一轮并返回 `started`，新一轮的事件经 `channel` 推送。M7 起由 `agent_send` 取代，前端不再直接调用。
- `agent_cancel(session_id, turn_id)`：取消指定会话的指定轮次。启动尚未登记时记下，对上后再停。M7 起改为按 agent 取消，见下文。

工作区与路径（M2）：

- `workspace_list` / `workspace_add(root_path)` / `workspace_remove(id)` / `workspace_relocate(id, root_path)`：`commands/workspace.rs`。目录选择框在前端打开，选中后再把路径交给后端。
- `open_path(path, workspace_root)`：用系统默认程序打开工作区内已存在的文件或目录，供工具卡片上的路径点击。

后续里程碑：

- `agent_approve(session_id, call_id, decision)`（M4）
- `agent_get_session(workspace_id)`（取得或创建该工作区的对话）/ `agent_list_items(session_id, agent_id, before_seq)`（按轮分页加载历史，M7 之前 `agent_id` 为 `main`）/ `agent_new_topic(session_id)`（插入分隔条目）/ `agent_undo_new_topic(session_id)`（移除末尾的分隔条目，其后已有新内容时返回错误） / `agent_update_session(...)`（模型与模式，M5）
- 调度层（M7）：
  - `agent_send(session_id, agent_id, input, mode?, target_agent_id?)`：用户发送消息，`agent_id` 为接收方。为 `dispatcher` 时交给调度 agent，`target_agent_id` 只来自用户的 @，用来标明目标；为主 agent 时直接送达，不经过调度 agent，不接受 `target_agent_id`。`mode` 为发送时输入框所选的模式。接收方运行中按插话处理，已结束时开始新的一轮；主 agent 运行中而 `mode` 与当前一轮不同时，留到这一轮结束后按新模式开始。
  - `agent_start_pending(session_id, agent_id)`：用户点击「开始」，启动处于「可执行」的主 agent，不经过调度 agent。
  - `agent_cancel(session_id, agent_id)`：用户在主 agent 视图中手动取消，不经过调度 agent；`agent_id` 为 `dispatcher` 时只停止调度 agent 当前的运行，不影响主 agent。
  - `agent_decide(session_id, card_id, decision)`：用户对调度 agent 发出的确认卡作出决定。

**事件 DTO**（`dto/agent.rs`，ts-rs 生成到 `src/lib/api/bindings/`）

按里程碑发出：

- M1 / M2：`TextDelta`、`ReasoningDelta`、`ToolStarted`、`ToolFinished`、`Usage`、`TurnStarted`、`TurnFinished`、`Error`、`LimitReached`，以及插话的 `SteerQueued`、`SteerInjected`、`SteerDiscarded`。`ToolStarted` 另带这次调用使用的工作区根路径，供界面打开路径。`TurnStarted` 只在插话开出新一轮且已登记后发出，带上新一轮的轮次。
- M4：`ApprovalRequired`。
- M6：子 agent 的 `AgentSpawned`、`AgentFinished`。
- M7：主 agent 生命周期事件（派发、待命、可执行、开始执行、结束，结束原因区分完成 / 失败 / 达到上限 / 用户取消 / 调度取消）、调度指令入队与注入、确认卡的 `DecisionRequired`、计划可能过期提示。

每个事件都带 `session_id`、`agent_id` 与 `parent_agent_id`。M7 之前前端只展示 `agent_id` 为 `main` 的事件；消息流从 M2 起按 `agent_id` 过滤，M7 复用为主 agent 视图。

**前端**

界面组件用 Ant Design X，不自绘一套对话壳：

| 用途                | 组件                                                                                                                                  |
| ------------------- | ------------------------------------------------------------------------------------------------------------------------------------- |
| 工作区列表          | `Conversations`（M5）                                                                                                                 |
| 消息流              | `Bubble.List`；插话用 `Bubble.Divider` 标明「插话」，插话正文按普通用户消息靠右显示；取消后尚未注入的插话气泡保留，分隔线仍写「插话」 |
| 正文                | `@ant-design/x-markdown` 的 `XMarkdown`。代码块和 `read_file` 成功结果用 `@pierre/diffs` 渲染，并跟随应用深浅模式                     |
| 推理                | `Think`（可折叠），标题显示「思考了」与用时                                                                                           |
| 工具调用 / 子 agent | `ThoughtChain`（可折叠；子 agent 嵌在对应 `spawn_agent` 节点下）。卡片标题用中文工具名，耗时跟在名称后                                |
| 输入                | `Sender`                                                                                                                              |
| @ 选择主 agent      | `Suggestion` 配合 `Sender`（M7）                                                                                                      |
| 空会话              | `Welcome` + `Prompts`                                                                                                                 |
| 主题                | 使用 `XProvider`，合并 antd 与 X 的中文 locale                                                                                        |

不用 `@ant-design/x-sdk`（`useXChat`、DeepSeek Provider 等）：那是前端直连模型，与「请求由 Rust 代发、事件走 Channel」冲突。`@ant-design/x-card` 第一版不用。运行模式切换、计划正文与待办、shell 审批、写后 diff 摘要、额外只读根，X 没有对等组件，继续用 antd 拼。

**布局与切页**

- 沿用现有 `MenuKey` 切页，不引入路由库。M5 之前侧栏菜单为「工作台」和「对话」；M5 起去掉「对话」菜单项，改为在工作区列表中点选。点工作区只改 React 状态，右侧换成该工作区的对话，没有 URL 跳转。
- 工作区列表是应用外壳的一部分，落在 `components/workspace-list/`，不放进 `features/agent/`。`features` 只放功能页；列表常驻侧栏，工作台也能看到、点选，属于跨页复用。它走 `lib/api`，不引用 `features`。列表从 M5 起画进侧栏。
- 列表画进现有应用侧栏（宽 232px，不加宽），不在聊天页再开一列。`AppLayout` 只收插槽，不内置列表实现：由组合根 `App.tsx` 传入，画在菜单与设置之间。
- 侧栏菜单按内容收缩。
- 点工作区后右侧是它的对话，页头用工作区名，「工作台」取消选中。M5 之前只有一条内存会话，切到对话时页头为「新对话」。
- **切菜单不卸载聊天、不中断任务**（含切到工作台、切到另一个工作区）：
  - 循环、工具、取消都在 Rust `AppState`。切页不调用 `agent_cancel`。只有用户点取消、调度 agent 下达取消指令、移除工作区、或退出应用时的收尾才停。
  - 会话运行时（当前工作区、Channel 订阅、进行中状态）挂在 `App` 层并保持挂载。聊天页仍放 `features/agent/`，由 `App` 保持挂载；工作台显示时把聊天藏起来，不要卸掉。
  - 侧栏给有任务在跑的工作区标进行中。回到该工作区时接着显示后续输出。进行中标记随 M5 工作区列表一起做。
  - 每个 agent 最多一个顶层循环。切到另一个工作区或视图都不取消任何 agent。

**工作区列表**（`components/workspace-list/`）

```
工作台

工作区                    ＋
  默认工作区
  zero-one              ●  ⋯
  other-app                ⋯

设置
```

- 默认工作区固定在第一项，其余按最近使用排序。标题右侧的 `＋` 添加工作区。
- 项目工作区的 `⋯` 菜单：重新指定路径、移除。默认工作区没有这个菜单。不可用的工作区置灰，仍可点开查看历史。
- 不展示对话列表，也没有对话的重命名、置顶、归档。

**新话题**（M5）

- 「新话题」按钮放在输入框右下角、模型设置图标的左边（M6 之前在模型 / 推理等级级联的左边），用圆形图标按钮，悬浮提示「新话题：之前的消息不再带入上下文」。它决定下一条消息从哪里开始计算上下文，因此放在输入框内。M7 起只有调度视图的输入框提供，主 agent 视图不提供。
- 点击后立即在消息流末尾插入一条分隔线，不需要二次确认。此前的消息保留可见，但不再带入模型上下文，规则见 4.9。
- **撤销**：分隔线之后还没有新内容时，分隔线上显示「撤销」，点击后移除分隔线，恢复之前的上下文，以及按话题生效的区外文件授权与额外只读根（见 4.3）。之后一旦有新内容（用户发送消息，或主 agent 事件触发调度 agent 运行），不再提供撤销。
- 以下情况按钮不可用：
  - 当前 agent 正在输出。M7 起只看调度 agent，主 agent 运行中仍可开始新话题。
  - 对话为空，或最近一条分隔线之后还没有新内容，避免连续插入空话题。
  - 有确认卡尚未处理（M7）。先作出决定再开始新话题，否则调度 agent 收到决定时已看不到当初提问的上下文。
- 上下文接近上限时，提示中直接提供「新话题」按钮，可用条件与输入框中的相同；M7 起该提示只在调度视图显示，主 agent 视图靠自动压缩。

**历史加载**

- **按轮分页**（M5）：打开工作区时只加载最近 20 轮，向上滚动接近顶部时自动加载上一页，画面停在原位置。分页以完整的一轮为单位，不把一轮切成两半。20 轮是初始值，实现时按实测调整。M7 起主 agent 视图使用同一套加载方式。
- **长对话体验优化**（M8，按需）：不影响功能，优先级不高，实际使用中出现卡顿或不便时再做。
  - 回到底部时只保留最近一页，释放此前翻看时加载的更早内容；正在向上查看时不释放。
  - 历史中的工具卡片先只加载名称、路径与状态，展开时再读取完整结果。只读工具的输出没有大小限制（见 4.3），这部分内容可能很大。
  - 流式输出时只更新当前消息，历史消息不重新渲染。
  - 向上查看时显示「回到底部」按钮；此时有新内容不自动滚动，只在按钮上提示。
- **暂不使用虚拟滚动**：`Bubble.List` 不支持，需要自行替换消息列表；消息高度随流式输出、折叠与代码块渲染不断变化，容易跳动，也影响跨消息选中复制。完成上述优化后实测仍卡顿时再考虑，后端分页接口不需要改。

**聊天页**（`features/agent/`）

消息流与输入（M1 / M2）：

- 空会话展示欢迎与快捷提示。消息流展示正文、可折叠推理、工具卡片和插话。助手消息外层用过程折叠，标题区分「工作中」与「已完成」并显示本轮用时。工具卡片显示中文名、耗时，路径可点开。达到轮数上限时在该轮助手消息中标明「已达上限」。
- 输入区的模型 / 推理等级级联，默认优先 `deepseek-flash`，推理默认 `high`。M6 之前保留这一级联；运行中禁用改选。没有可用模型时，输入区提示先在设置中添加模型供应商和可用模型。
- 任务执行中输入区仍可发送：走插话，不新开一轮；另提供取消。输入区只显示一个操作按钮，外观与 `Sender` 官方按钮一致：任务运行中显示停止按钮，用于取消，执行中的插话通过回车发送；任务未运行时显示发送按钮。插话在用户发送后立即出现在消息流中，标明为插话。
- 错误一律经 `App.useApp()` 的 `message` 提示。默认按错误文案展示；需要按错误码分支时再用 `IpcError.code`。

工作区入口（M2～M4）：

- 聊天页提供工作区选择、添加、重新指定路径和移除，添加时使用系统目录选择框；显示根路径与不可用标记。工作区栏在任务运行中禁用。默认选中默认工作区；工作区不可用或尚未选出时，输入区不可用。
- M5 起工作区的选择与操作移到侧栏列表，聊天页的工作区栏移除。

运行模式与计划（M3）：

- 输入框左侧的 `+` 菜单提供询问和计划两个模式选项；选中后在 `+` 右侧显示可点 `×` 移除的模式标签，发送后保留。没有选中标签时，对话处于默认的执行模式，见 4.4。
- 计划模式展示计划正文与待办列表，确认前可改待办；确认后同一会话进入执行，并回写待办状态。M3～M6 尚无右栏标签页，计划在输入框上方的「计划」入口中列出，点击后在聊天区查看并确认。

消息流与审批（M3 起）：

- 执行模式下写文件卡片可展示已应用的 diff 摘要，便于复查，而不是执行前强制审批。整轮撤销不做成每张工具卡片上的按钮，由用户在对话中指示撤销哪一轮（M8）。
- shell 等需审批动作展示完整命令与工作目录（M4）。审批卡放在输入框上方的「待审批」浮层中。

模型与并发（M6 起）：

- 应用设置的模型相关内容只配置供应商及模型参数，不指定各 agent 使用哪个模型。各 agent 的模型与推理等级在输入框的模型设置弹窗中指定。
- 输入框右下角不再显示「模型 / 推理等级」文字，改为圆形的模型设置图标按钮。M6 的弹窗设置主 agent 和子 agent 的模型与推理等级；子 agent 默认模型为 `deepseek-flash`。M7 起加入调度 agent，模型与推理等级默认与主 agent 相同。
- 模型选项来自已配置的供应商模型。推理等级表示思考强度，选择 `off` 即关闭思考；可选项按所选模型支持的等级显示。弹窗中的修改保存后生效，运行中的任务不因修改而中断。
- 子 agent 的过程按 `agent_id` 折叠展示在对应的 `spawn_agent` 卡片下，默认只显示任务说明、状态与最终结论。
- 并发与轮数上限仍在应用设置中修改：子 agent 并发上限默认 4（按每个主 agent 合计），每子 agent 轮数默认 24；M7 起还可改主 agent 并发上限（默认 3，按工作区合计）。改动对之后新派发的任务生效，不打断已在运行的任务。

额外只读根（M8）：支持为当前话题附加 / 移除额外只读根（对话给出路径，或目录选择框），界面标明可写根与只读参考目录。

**调度视图、任务页与主 agent 视图**（M7）

聊天区顶部固定两个标签：「调度」和「任务 N」，N 为未结束的任务数量，为 0 时只显示「任务」。两个标签共用同一区块，一次显示一个视图；任务标签内先是任务卡片列表，点击卡片进入该主 agent 的视图。右侧另有按需打开的右栏，只放计划等辅助内容。

调度视图：

```
┌ [调度]  任务 2 ⚠ ─────────────────────────────────────────┐
│ 用户 / 调度 agent 的消息流                                │
│ 〔任务卡〕修复同步预览时间显示 · 执行 · 运行中            │
├───────────────────────────────────────────────────────────┤
│ 待审批 1   计划 1                                         │
│ [+] [计划 ×] [@修复同步预览 ×]        [新话题] [⚙] [发送] │
└───────────────────────────────────────────────────────────┘
```

任务页：

```
┌ 调度  [任务 2 ⚠] ─────────────────────────────────────────┐
│ ┌ 修复同步预览时间显示 ─────┐ ┌ 补充标题栏平台说明 ─────┐ │
│ │ 执行 · 等待审批           │ │ 执行 · 可执行    [开始] │ │
│ │ 最近进展：准备运行测试    │ │ 写入权已释放            │ │
│ └───────────────────────────┘ └─────────────────────────┘ │
│ 更早的任务                                                │
└───────────────────────────────────────────────────────────┘
```

主 agent 视图，右栏打开了计划：

```
┌ 调度  [任务 2 ⚠] ───────────────────┬ 计划 · 修复同步预览 × ┐
│ ← 任务  修复同步预览时间显示 ▾      │ 计划正文              │
│ 计划 · 等待确认                     │ □ 待办一              │
│ 〔任务说明〕                        │ □ 待办二              │
│ 正文 / 推理 / 工具卡片 / 子 agent   │                       │
│ 用户直接发送的消息 / 〔调度指令〕   │ [确认计划]            │
├─────────────────────────────────────┤                       │
│ 计划 1                              │                       │
│ [+] [计划 ×]             [⚙] [发送] │                       │
└─────────────────────────────────────┴───────────────────────┘
```

- **调度视图**（「调度」标签）：用户与调度 agent 的完整对话。调度 agent 的推理过程和只读工具卡片与主 agent 使用相同的折叠展示。
  - **任务卡**：派发时显示在调度 agent 的消息下，展示标题、运行模式、状态与最近进展。按 `agent_id` 读取实时状态，不保存派发时的快照，翻回历史时看到的也是当前状态。点击后直接进入该主 agent 的视图。
  - **确认卡**：调度 agent 发出的确认卡不放入「待审批」浮层，也不悬浮。它显示在输入框上方，和状态栏一样在布局中占用自身高度。状态栏和确认卡不同时展示：有确认卡时暂时隐藏状态栏，从上到下依次为消息流、确认卡、输入框；没有确认卡时显示状态栏。全部确认卡处理完后，状态栏恢复显示，其中的待审批和计划内容保持不变。卡片展示问题和选项，选项标明对应主 agent 的任务名称，操作按钮放在底部。
    - 确认卡和状态栏都占用布局高度，消息流的可视区域止于它们上方，因此不会遮挡消息。确认卡出现或收起时，如果用户停留在消息流底部，仍保持在底部。
    - 确认卡的展示优先级高于审批。有确认卡时直接展开显示，用户无需先打开入口；审批仍通过「待审批」入口处理。
    - 同一时间只显示一张确认卡；有多张时按产生顺序依次显示，并标明进度。用户作出决定后卡片收起，消息流中保留一条该决定的记录。
    - 确认卡显示期间输入框仍可使用，用户也可以直接输入消息回复。
  - **@ 任务**：用于在调度视图中顺带交代某个任务，要多轮讨论时进入该任务的视图。输入 `@` 时列出本工作区的主 agent，范围与顺序同任务页。选中后输入框显示「@任务名」标签，告诉调度 agent 这条消息针对哪个任务，消息仍由调度 agent 处理。发送后标签保留，点击 `×` 移除。一次只能选一个主 agent。
    - 「@任务名」标签与询问 / 计划模式标签可以同时显示：前者表示目标，后者表示对话的模式，互不影响。
    - 必须输入消息内容才能发送，只有「@任务名」标签、内容为空或只有空白时不能发送。只想开始「可执行」的任务时，点击「开始」即可，不需要发消息。
    - 进入某个任务的视图不会给调度视图的输入框加上「@任务名」标签，避免用户没有注意到目标而发错。
    - 调度 agent 把消息转给主 agent 后不自动切换视图，用户点击回复中的任务名进入该任务查看。
- **任务页**（「任务」标签）：用卡片列出本工作区的主 agent，放在 `features/agent/components/TaskBoard/`。
  - 每张卡片显示任务名、运行模式、状态与最近进展。需要用户处理的（待审批、计划待确认、等待补充信息、可执行）排在最前，其次运行中、待命，已结束的排在最后。默认显示未结束的任务与当前话题内已结束的任务，更早的收进底部的「更早的任务」。
  - 待命的任务标明原因（写入权被占用或已达并发上限）；条件满足后实时改为「可执行」并显示「开始」按钮，用户点击后开始执行，也可以告诉调度 agent 开始。
  - 点击卡片进入该主 agent 的视图。还没有任务时显示空状态，说明任务由调度 agent 派发。
  - 有任务待审批、计划待确认或等待用户回答时，「任务」标签上显示提醒标记，在调度视图中也能看到。
- **主 agent 视图**：在「任务」标签内打开，展示执行过程，用户可在其中直接与该主 agent 对话，消息不经过调度 agent，规则见 4.10「消息投递」。
  - **头部**：左侧「← 任务」返回卡片列表；任务名可下拉选择其他任务，不必先退回列表，范围与顺序同任务页。另显示运行模式与状态（待命时注明原因）；待命与可执行时提供取消按钮，可执行时另有「开始」按钮。
  - **消息流**：顶部是调度 agent 派发时写的任务说明；之后依次是正文、可折叠的推理、工具调用卡片、子 agent 折叠、用户直接发送的消息、调度指令（附用户原话）。取消时尚未注入的消息气泡保留，分隔线用词不变。
  - **输入框**：与调度视图相同，`+` 菜单提供询问和计划，标签显示该主 agent 当前的运行模式，没有标签时为执行；不提供 `@` 和「新话题」。运行中显示停止按钮，点击后直接停止该主 agent，不经过调度 agent，也不弹确认；运行中按回车发送插话。
- **状态栏**：两种视图都有，位于输入框上方，并排显示「待审批」「计划」两个入口，顺序固定。没有内容的入口不显示，都没有时状态栏不占位置。调度视图汇总本工作区的全部主 agent，主 agent 视图只列该任务自己的。
  - **待审批入口**：只放需要用户操作的审批卡。用 antd `Popover` 显示「待审批 N」，N 为待处理审批卡的数量。点击入口打开浮层，在浮层中查看并处理审批。
    - 每张审批卡都标明所属主 agent 的任务名称（调度 agent 读取区外文件的审批标明「调度」），并展示待审批的操作。操作按钮放在内容底部。
    - 浮层中同一时间只展示一张。有多张时按产生顺序依次展示，并标明进度，如「1 / 3」。
    - 用户作出决定后，该审批从两种视图的待审批内容中同时移除，接着展示下一张；所属 agent 的消息流中保留一条该决定的记录。全部处理完后浮层关闭，入口隐藏。
    - 浮层打开时输入框仍可使用，用户也可以直接输入消息回复。
  - **计划入口**：用 antd `Dropdown` 显示「计划 N」，N 为列出的数量。调度视图列出未结束任务与当前话题内任务的计划。鼠标悬浮时展开列表，每项显示所属主 agent 的任务名称和计划状态（待确认、可能过期、已确认）。点击某项后，在右栏打开或切换到该计划的标签页。
- **右栏**：只放辅助内容，用 antd `Tabs`（可关闭的卡片式标签），放在 `features/agent/components/SidePanel/`。
  - 标签数据只记类型与 ID（如 `{ kind: 'plan', id }`），各类型注册自己的标签名与渲染组件；新增类型不改标签栏本身。M7 只有 `plan`（计划）一种，M8 再增加其他类型。
  - 计划标签页展示计划正文与可修改的待办，标明所属主 agent 的任务名称。待确认的计划在这里提供确认操作。计划标为「可能过期」时，列出计划后被修改过的文件，由用户决定先重新核对还是直接确认。
  - 点击已打开的内容切换到对应标签，不重复打开。标签由用户手动关闭，全部关闭后右栏收起。左侧切换视图时右栏保持不变，可以边看计划边对话。
  - 分栏宽度可拖动，两侧各有最小宽度；放不下两栏时（如窗口接近最小宽度 900px），右栏改为覆盖左侧视图，显示「← 返回对话」。
- **进入方式**：点击任务页的卡片、调度视图中的任务卡，或审批卡、系统提示、调度 agent 回复中的任务名，都进入对应主 agent 的视图。
- **状态保持**：每个工作区记住当前标签、「任务」标签中打开的任务、各视图的滚动位置与未发送的输入，以及右栏的标签与分栏位置。切到「调度」再切回「任务」时，仍停在刚才的任务。这些状态暂不持久化，挂在 `App` 层的会话运行状态中；切换视图或工作区都不影响任何 agent 的运行。
- **侧栏工作区行**：除「进行中」外，工作区内有待审批、计划待确认或等待用户回答时加提醒标记，切到别的工作区也不会漏掉。
- **M2～M6 的衔接**：此前每个会话只有一个主 agent，聊天页即它的执行过程，输入框照常放在聊天页，审批卡放在输入框上方的「待审批」浮层中。侧栏工作区列表与「新话题」从 M5 起。聊天页工作区入口、计划入口与消息流过滤见上文。M7 新增调度视图、任务页与右栏，原聊天页的消息流与输入框复用为主 agent 视图。

### 4.8 子 agent（`services/agent/subagent.rs`）

**定位**：主 agent 通过 `spawn_agent` 工具派发子任务。子 agent 有独立的对话历史，跑完循环后只把最终结论作为工具结果交回。价值在于三点：大量搜索的中间结果不撑爆主上下文；互不依赖的调查可以并行；模型可与主 agent 分开配置（默认均为 `deepseek-flash`，在模型设置弹窗中可改）。

**执行流程**

1. 主 agent 的模型在某一轮返回一个或多个 `spawn_agent` 调用，参数为自包含的任务说明与子 agent 类型。
2. runner 为每个调用启动一个异步任务，用对应类型的 `AgentConfig` 递归调用 `runner::run`。
3. 子 agent 独立跑完循环，结论作为该调用的 `ToolResult` 交回。正常结束交回最终答复；达到轮数上限则交回已有结论并标明「已达上限」，不得伪装成完整结果。同一轮的多个结果按调用顺序收集，保证每个 `tool_call_id` 都有结果。
4. 主 agent 基于结论继续下一轮。

对模型接口而言，子 agent 只是另一条普通的流式请求，云 API 无需任何特殊支持。

**技术实现**：全部在 Rust 进程内完成，子 agent 是 tokio 异步任务，不开新进程。

| 需求                       | 实现                                                            |
| -------------------------- | --------------------------------------------------------------- |
| 并行运行多个子 agent       | `tokio::task::JoinSet`                                          |
| 限制同时运行数量           | `tokio::sync::Semaphore`                                        |
| 取消父任务时连带取消子任务 | `CancellationToken::child_token()`                              |
| 子 agent 事件推给前端      | `tokio::sync::mpsc`，事件附上 `agent_id` 后转发到同一个 Channel |
| 子 agent 审批冒泡给用户    | `tokio::sync::oneshot`，与主 agent 共用审批机制                 |
| 共享客户端、注册表、配置   | `Arc`                                                           |
| async 函数递归调用         | `Box::pin`                                                      |

```rust
async fn run_spawn_calls(calls: Vec<SpawnCall>, ctx: Arc<RunContext>, cancel: CancellationToken,
                         events: EventSink, limit: Arc<Semaphore>) -> Vec<ToolOutput> {
    let mut set = JoinSet::new();
    for (idx, call) in calls.into_iter().enumerate() {
        let (ctx, limit) = (ctx.clone(), limit.clone());
        let child_cancel = cancel.child_token();
        let child_events = events.child(&call.id);       // agent_id = 调用 id，parent 指向当前 agent
        set.spawn(async move {
            let _permit = limit.acquire_owned().await;   // 并发上限
            let config = AgentConfig::for_kind(call.kind, &ctx);
            (idx, run(config, call.task, ctx, child_cancel, child_events).await)
        });
    }
    let mut results = vec![None; set.len()];
    while let Some(Ok((idx, out))) = set.join_next().await {
        results[idx] = Some(to_tool_output(out));
    }
    results.into_iter().map(|r| r.unwrap_or_else(ToolOutput::cancelled)).collect()
}
```

**派发决策**：派不派、派几个、交代什么任务，由主 agent 的模型自主决定，harness 不写规则判断。并发与轮数的天花板由设置决定，模型不能自行突破。超限不走用户审批：超出并发的派发排队等待空位；子 agent 达到轮数上限则强制结束。harness 通过以下手段引导并兜底：

1. **工具描述**（最主要）：写清适用与不适用的场景，以及任务说明的写法。示例：

   ```text
   派发一个子 agent 独立完成任务，它只返回最终结论。

   适用：
   - 需要在多个文件或目录中广泛搜索，且中间结果不需要保留在当前对话中
   - 有多个互不依赖的调查问题，可在同一轮派发多个子 agent 并行处理
   - 运行测试或构建并总结大量日志输出

   不适用：
   - 已知文件路径或一次 grep 就能找到的内容，直接用对应工具更快
   - 需要根据当前对话细节反复调整的工作
   - 修改文件（子 agent 只有只读工具）

   子 agent 看不到当前对话，task 必须自包含：写明目标、已知线索、需要返回的内容与格式。
   ```

2. **子 agent 类型说明**：每种类型配一段用途描述，由模型按描述挑选。
3. **system prompt 准则**：如「面对陌生工作区的开放性问题，先派子 agent 搜索，再基于结论行动」。
4. **硬性约束**（在代码中强制，不依赖模型自觉）：
   - 嵌套深度一层：子 agent 的 `can_spawn` 为 false，看不到 `spawn_agent`。
   - 并发上限默认 **4**，每个子 agent 轮数默认 **24**；二者均可在设置中修改。建议范围：并发 1～6，轮数 8～48。并发上限按每个主 agent 合计：每个主 agent 持有自己的信号量，它派发的子 agent 共用这份名额，与其他主 agent 的子 agent 互不占用。超出当前上限时，同一主 agent 多出的派发按先后排队等待空位；子 agent 达到轮数上限则强制结束，并交回已有结论与「已达上限」说明。主 agent 看不到子 agent 内部过程，只能根据该标记判断结论可能不完整，再决定是否另派更窄的新任务或自行继续；不能给已结束的子 agent 自动加轮数。
   - token 第一版不设独立硬预算，靠轮数上限与模型上下文窗口兜底。
   - 工具集只能是父 agent 的子集，第一版子 agent 只有只读工具。
   - 子 agent 继承父 agent 的 `ToolContext`：可写根与已附加的只读根相同，不能自行扩大出界范围。

此外还有两种触发来源，不经主 agent 判断：

- **用户显式指定**：用户在输入中要求派发，或前端提供入口；仍由模型执行，只是用户替它做了决定。
- **harness 按规则调用**：在固定时机直接调用辅助模型，如上下文压缩时的总结、（后期）每轮改完文件后的只读审查。这些属于流程的一部分，复用同一个 runner 与 `AgentConfig`。

**子 agent 类型**

| 类型      | 工具                                                     | 模型                                      | 阶段 |
| --------- | -------------------------------------------------------- | ----------------------------------------- | ---- |
| `explore` | `read_file` / `list_dir` / `glob` / `grep`               | 默认 `deepseek-flash`，模型设置弹窗中可改 | M6   |
| `verify`  | 只读工具 + `run_shell`（仍需审批），用于跑测试并总结日志 | 默认 `deepseek-flash`，模型设置弹窗中可改 | M8   |
| `review`  | 只读工具，审查本轮 diff                                  | 默认 `deepseek-flash`，模型设置弹窗中可改 | M8   |

子 agent 模型在输入框的模型设置弹窗中指定，选项来自已配置的供应商模型列表；未改时三类都用 `deepseek-flash`。应用设置不指定子 agent 使用的模型。

**写冲突**：同一目录同一时刻只允许一个 agent 写。第一版子 agent 一律只读；若以后支持写类子 agent，要么串行执行，要么各自用 `git worktree` 建独立目录作为 `ToolContext` 的工作区根目录，由用户挑选或合并结果，harness 不自动合并。多个主 agent 共用同一工作区时的写入权见 4.10。

**可观测性**：记录每次派发的任务说明、类型、轮数、token 用量、耗时与是否被取消。常见问题有两类：派发过度（一次 grep 能解决也派子 agent）与任务说明不完整（子 agent 缺少关键线索而搜偏），基本都通过修改工具描述改善；更换主力模型后需重新观察。

### 4.9 工作区与对话（`services/workspace.rs`）

**一个工作区一个对话**：用户选中工作区即进入它的对话，不再有「新建对话」。对话在代码与库中称为会话（session），与工作区一一对应，首次进入时创建。M7 起一个对话包含一个调度 agent 与它派发的全部主 agent，主 agent 归属工作区，不受话题划分影响。M5 之前只有一条进程内会话，可在聊天页切换工作区；M5 起按工作区分开。

**工作区**是一个登记过的项目文件夹，承载该项目范围内的一切：

- 工具可写根目录，即写操作的沙箱边界（`ToolContext` 的工作区根目录由此而来）。只读工具默认同此边界；附加的额外只读根只扩大读范围。
- 项目规则：根目录下的 `AGENTS.md`。
- 权限记忆（见 4.4）；后期还有按对话轮次归档的检查点。
- （后期）项目级默认模型。

一个工作区只对应一个可写根目录，不做多根可写工作区。参考其他项目不把对方登记进当前工作区，而是由用户为当前话题附加额外只读根；用户点名的单个区外文件经审批后可读写（见 4.3）。

**默认工作区**：应用首次启动时自动创建，id 固定为 `default`，根目录为用户数据根下的 `workspaces/default/`，用于不属于任何项目的需求（处理临时文稿、解释片段等）。它在数据上与普通工作区完全一致，只是 `kind = default`、由应用管理、不可移除、不可重新指定路径。登记还在但目录被删时，打开或启动前会重建空目录。因此所有对话都必然属于某个工作区。侧栏把它固定列在第一项，见 4.7。M2～M4 的聊天页工作区栏列出默认工作区，便于在侧栏列表之前切换。

**登记与去重**：本机路径规范化后再比较：转为绝对路径、解析符号链接、统一分隔符；Windows 下不区分大小写并统一盘符大小写。规范化后的路径写入 `workspaces.json`，不入库。`workspaces.json` 不存在视为空映射；读失败或解析失败时返回错误并保留原文件，不得按空映射写回。登记写入与路径映射须一起成功，映射文件写入失败时回滚刚改过的主库登记。同一文件夹不能登记两次，也不能与已登记的工作区（含默认工作区）互相包含，即不能是其子目录或上级目录；写入权按工作区划分（见 4.10），嵌套会让两个工作区同时写入同一批文件。登记时还需校验：路径存在且是目录；不能是应用数据根、用户数据根本身或其子目录（默认工作区除外）；磁盘根目录拒绝。重新指定路径时同样校验，比较时排除工作区自身。去重与包含关系只比较本机已映射路径和默认工作区目录。列表与可用性按映射解析；无本机路径或目录不存在时工作区不可用，提示重新指定路径。

**可用性**：打开工作区或启动 agent 前检查根目录是否存在。`WorkspaceDto` 带 `available`。文件夹被移动或删除时标记为不可用：历史对话可查看，不能继续运行 agent，前端提示「重新指定路径」（`workspace_relocate`）。重新指定后对话与权限记忆保留。M5 之前对话只在进程内，重新指定路径后，这一次运行中的内存对话仍保留。

**移除**：移除工作区只删除登记、对话与（若已有）检查点，不触碰项目文件夹本身；需 Popconfirm 二次确认。若移除的是聊天页正在使用的工作区，改选默认工作区。

**新话题**（M5）：对话长期存在，用「新话题」切断更早的上下文，避免越积越长、旧内容干扰判断。

- 在消息流中插入分隔条目，此后的模型上下文从最近一个分隔之后开始。更早的消息仍保留在界面与库中，不删除。
- M7 起只切断调度 agent 的上下文，不影响主 agent：正在运行的继续运行，未结束的任务始终带入调度 agent 的上下文，因此换了话题仍可要求它停止或调整之前的任务。用户 @ 更早的任务，或在它的视图中继续对话时，该任务重新列入调度 agent 的任务清单。
- 只由用户点击触发，调度 agent 不自行开始新话题，自动压缩也不插入分隔。按钮位置、撤销与不可用的情况见 4.7。
- 同一工作区需要长期保留的独立讨论，由用户要求派发一个讨论任务，之后在它的视图中继续（见 4.10）。

第一版不做对话的重命名、置顶、归档与历史搜索；历史多到确实难找时，再增加按消息内容与任务名的搜索。

**与 worktree 的关系**：子 agent 并行用的 worktree（M8）是某个工作区下的临时子目录，属于该工作区，不登记为新工作区，也不出现在侧栏。

**跨设备映射**：工作区记录随 `app.db` 同步；用户工作区的本机路径不进库。换设备后，库中的用户工作区没有本机路径，标记为不可用，须重新指定路径。默认工作区始终使用本机 `.zeroone/workspaces/default/`。工作区文件不同步。

### 4.10 调度 agent 与多个主 agent（`services/agent/dispatcher.rs`，M7）

**定位**：调度 agent 相当于用户的总指挥，每个工作区一个。它能读取文件，自己回答问题、参与讨论；需要做计划、改文件或执行命令时派发主 agent，或向已有主 agent 下达指令。主 agent 有独立的上下文与视图，各自在 runner 中闭环执行，可再派发子 agent（见 4.8）；多个主 agent 可并行处理不同任务。用户需要多轮指导某个任务时，进入该主 agent 的视图直接对话。

**分工**

| 情况                                 | 由谁处理                                                                    |
| ------------------------------------ | --------------------------------------------------------------------------- |
| 问答、讨论、查看少量文件             | 调度 agent 自己                                                             |
| 需要在大量文件中排查，或读取内容很多 | 派发询问模式的主 agent，在后台运行                                          |
| 做计划、修改文件、执行命令           | 派发计划或执行模式的主 agent                                                |
| 用户主动要求派发                     | 不论任务类型都派发主 agent，包括调度 agent 自己能处理的问答、讨论与查看文件 |

用户主动要求派发时优先按用户的要求，不再判断是否值得派发；运行模式仍按任务内容选择，用户指定了模式的按指定，但都不超过对话模式允许的范围（见下文「运行模式」）。其余情况由调度 agent 的模型按上表判断，harness 不写规则判断。派发出去的任务之后可以在它的视图中直接继续，也可以在调度视图 @ 它，由调度 agent 转交，见下文「消息投递」。

**任务拆分**：默认不拆，前后连续的工作交给同一个主 agent。「先排查再修」由一个执行模式的主 agent 从排查做到修复和验证，它保留排查时读过的内容，不必经结论转述，也少几次模型调用。只有几件事互不相关、可以并行处理时才拆。

以下情况分两步，但仍是同一个任务：先以询问模式派发，查清后由同一个主 agent 转为执行模式接着修。

- 写入权正被其他任务占用：先排查，不必空等。
- 用户要求先看排查结论，再决定是否修改：用户同意后再继续。

**运行方式**

- 复用 runner（见 4.2），使用自己的 `AgentConfig`：工具集为四个只读工具与四个调度工具，单次运行轮数上限为 24，不计入任何主 agent 的轮数。达到上限时交回已有内容并标明「已达上限」。
- **不写文件、不执行命令**，不占写入权。只读工具遵守与主 agent 相同的路径沙箱。
- **不等待主 agent**：调度工具都立即返回，派发后结束本次运行，主 agent 有结果时再由事件触发。它不使用 `spawn_agent`：子 agent 运行期间工具批次不会结束，用户的新消息只能等待；大范围搜索改为派发询问模式的主 agent。
- 由事件触发：用户在调度视图发来消息；主 agent 完成、失败、达到轮数上限或需要用户补充信息（用户直接发起的一轮与设为不汇报的一轮除外，见下文「汇报」）；用户在确认卡上作出决定。
- 同一工作区的调度 agent 同时只有一个循环。运行中到达的事件：
  - **用户消息**：按插话处理（见 4.2）。工具开始执行前立即中断当前生成并注入；工具已在执行时，等当前批次结束后注入。
  - **主 agent 事件**：不中断生成，在下一次模型调用前注入；几个主 agent 接连结束时合成一条汇报。给出最终答复时若仍有未处理的事件，继续本次运行。
- 用户可在调度视图点击停止，只结束调度 agent 当前的运行，不影响主 agent。
- 模型与推理等级默认与主 agent 相同，可在输入框的模型设置弹窗中单独指定（选项来自已配置的供应商模型，须支持函数调用）。它要直接回答问题、参与讨论，还决定任务拆分与任务说明，写偏时主 agent 会沿错误方向跑完全程，因此不默认降级。
- 推理过程在调度视图中展示，交互与展示方式和主 agent 一致，推理内容随消息保存。

**上下文**

- 含 system prompt（工作区路径、`AGENTS.md`、分工与自主范围）、当前话题内的用户消息与它自己的回复，以及任务清单。
- **任务清单**：未结束的主 agent 始终列出，已结束的只列当前话题内的，以及用户在当前话题内 @ 过或直接对话过的更早任务。每项含任务说明、运行模式、状态、结论摘要、改动的文件清单，以及用户在该任务视图中直接发送的消息，不含主 agent 的完整执行过程。清单由 harness 在每次调用模型前更新。用户直接发送的消息与原任务说明不一致时，以用户的消息为准，避免调度 agent 按旧要求核对或纠正。
- **去掉以往的读取结果**：一次运行结束后，其中只读工具的调用与结果成对移出后续上下文，只保留它的回复；需要时重新读取，也避免依据过期的文件内容作答。界面与库中仍保留。
- 仍接近上下文上限时自动压缩，见 4.5。

**调度工具**

| 工具             | 参数                                                                                         | 由 harness 执行                                                                                                                                                                                                                                                                                                                                                                                                                                                                          |
| ---------------- | -------------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `dispatch_agent` | 标题、自包含的任务说明、运行模式                                                             | 创建主 agent；写入权被占用或达到并发上限时进入待命                                                                                                                                                                                                                                                                                                                                                                                                                                       |
| `steer_agent`    | 目标主 agent、指令（可选，省略时只转交用户原话）、运行模式（可选）、结束后是否汇报（默认是） | 目标尚未开始执行工具时（包括思考输出和正文输出阶段），立即中断它当前的模型请求，注入指令后重新请求；已经开始执行工具时，写入队列，当前批次结束后注入。中断前已产生的思考内容和正文保留。目标已结束时，作为它的新一轮，重新申请写入权与并发名额；运行模式默认不变，指定时按指定的模式运行，目标未结束或模式已由用户在其视图中切换过时，指定模式返回错误。目标处于「待命」时，指令留到开始后一并交给它；处于「可执行」时开始执行，仅限本次运行中有用户的新消息或确认卡决定时，否则返回错误 |
| `cancel_agent`   | 目标主 agent                                                                                 | 直接触发目标的取消令牌，立即停止，不进入队列，也不交给主 agent 判断；待命与可执行的任务直接标为已取消                                                                                                                                                                                                                                                                                                                                                                                    |
| `ask_user`       | 问题、选项                                                                                   | 在输入框上方显示确认卡，结束本次运行；用户决定后再次触发                                                                                                                                                                                                                                                                                                                                                                                                                                 |

- 参数用 JSON Schema 定义，在 Rust 后端用 `serde` 解析并校验，拒绝未知字段、缺失字段与非法枚举值。不通过时，与其他工具一样把错误作为 `is_error` 结果交回模型修正，不影响同批其他调用。
- 执行前再做业务校验，不通过时同样返回错误：目标主 agent 属于当前工作区；运行模式不超过允许范围；目标没有被用户手动取消（见下文「取消」）；目标最近一轮由用户直接发起时，本次运行中有用户在调度视图的新消息或确认卡决定；自动派发没有超过次数上限（见下文「自主范围」）。
- 简单的询问直接写在回复中，需要用户在几个选项中选择时才用 `ask_user`。
- 模型请求失败时，在调度视图显示错误与「重试」按钮，已经执行的调度工具不重复执行。

**自主范围**：以用户已经提出的要求为界。

- **可以自行推进**：
  - 主 agent 结束后，读取改动的文件核对结果，再向用户汇报。
  - 用户已说明的后续步骤。如写入权被占用时先派了排查，而用户说过「查到就修」，排查结束后让同一个主 agent 转为执行模式接着修；此时写入权空闲就直接开始，仍被占用则待命，由用户确认开始。
  - 主 agent 需要补充信息，而用户之前的消息或工作区文件中已有答案时，直接作答，并在调度视图说明代答内容。
  - 核对时发现任务没有达到原要求，向该主 agent 下达指令继续处理。
- **先询问用户**：
  - 用户没有提过的事，如排查时顺带发现的其他问题。
  - 方案有明显取舍，或需求有歧义。
  - 目标不明确的取消。
- 自行派发或下达指令时，在调度视图说明做了什么、依据用户的哪项要求。
- 是否超出用户要求由模型判断，harness 无法校验，因此另设硬性上限：用户没有在调度视图发来新消息或作出决定期间，由事件触发的派发与让已结束任务继续的指令合计最多 **5** 次，超过后工具返回错误，要求转为询问用户。这样即使判断失误，也不会无人看管地一直运行。
- 用户正在直接指导的任务，调度 agent 不自行插手：最近一轮由用户在主 agent 视图中发起的，只有用户在调度视图提出要求时，才向它下达指令或停止它。
- 有先后依赖的任务，等前一个结束后再派发后一个，不提前派发成待命任务。

**运行模式**：调度 agent 为每个任务选择运行模式，权限从高到低为执行、计划、询问，不得超过用户在调度视图中最近一条消息发送时对话的模式。以下「对话」指调度视图中的对话。

- 对话处于默认的执行模式时，三种都可选择：只读的排查与讨论用询问，避免白占写入权；用户要求先出方案，或改动较大、需要用户先定方案时用计划；其余用执行。
- 对话处于计划模式时可派发计划或询问；处于询问模式时只能派发询问。用户的要求需要更高权限时，说明原因并请用户切换模式，不自行提升。
- 任务卡显示运行模式。询问模式的主 agent 发现需要改文件时，在结论中说明需要修改的内容并结束；用户原本就要求修改的，由调度 agent 让同一个主 agent 转为执行模式继续，否则先询问用户，用户同意后同样由它继续。
- 主 agent 只在开始新一轮时变更运行模式，一轮运行中不变。调度 agent 变更时同样不得超过上述允许范围。
- **用户在主 agent 视图中切换模式**：由用户直接决定，不受调度视图的对话模式限制。移除「询问」或「计划」标签后发送消息，该主 agent 就以执行模式开始新的一轮，保留原有上下文，并申请写入权。运行中切换模式后发送的消息不作插话，等当前一轮结束后按新模式开始新的一轮；想立即切换时先点停止。用户切换过模式的主 agent，调度 agent 不再变更它的模式，需要变更时请用户到该视图中切换。
- 主 agent 处于询问模式或计划确认前，而用户在它的视图中要求修改文件时，主 agent 说明当前模式，请用户移除模式标签后再发送。
- 计划确认后，该主 agent 转为执行模式，视图中的「计划」标签随之移除，后续的修复直接在执行模式下继续。
- **对话模式不允许时提示用户**：用户要求执行，而对话处于计划或询问模式时，调度 agent 不执行，直接在回复中说明当前模式，请用户移除输入框中的模式标签后再发送，不显示确认卡，也不代用户切换。用户移除标签后说「继续」即可，调度 agent 从上下文中知道要继续哪件事。@ 主 agent 时同样适用。
- 对话处于执行模式时，用户在调度视图要求处于询问模式的主 agent 修改文件，若该模式是调度 agent 选的，直接让它转为执行模式继续，不另外确认：调度 agent 选询问是为了避免占用写入权，不是用户的限制。若是用户自己切换的，请用户到该视图中移除标签。目标仍在运行时，等它这一轮结束后再转。
- 计划仍由用户确认，调度 agent 不能代为确认。

**指令内容**：调度 agent 改写后的要求，并由 harness 附上用户原话。用户 @ 主 agent 且意思明确时不改写，只转交原话，减少输出、缩短等待，也避免转述走样。主 agent 按指令执行，原话用于补充路径、文件名等细节；对调度指令，主 agent 不再判断用户意图，只决定如何执行。指令在主 agent 上下文中标明来自调度 agent；Chat Completions 没有对应角色，发送时转为带「调度指令」标记的 `user` 消息，与用户直接发送的消息区分。主 agent 视图按时间顺序展示：中断前的输出保留在调度指令上方，注入后的新输出显示在其下方。

**消息投递**

消息交给所在视图的 agent。

在主 agent 视图中发送：

- 直接送达该主 agent，不经过调度 agent，不改写，也不触发调度 agent。意图由主 agent 根据内容判断，与 M2～M6 的单主 agent 对话一致。
- 运行中按插话处理（见 4.2）。已结束时作为它的新一轮，重新申请并发名额，执行模式还要申请写入权；申请不到时进入「待命」，消息保留，开始后一并处理。
- 处于「可执行」时发送消息，视为用户确认开始；处于「待命」时留到开始后一并交给它。
- 主 agent 不能派发其他主 agent。用户提出与当前任务无关的新任务时，它请用户到调度视图中提出。

在调度视图中发送：

- 一律交给调度 agent。闲聊与能直接回答的问题由它回复，不转给主 agent。
- 用户 @ 某个主 agent 时，目标就是它，调度 agent 不再猜测目标，只判断要做什么：
  - 继续、补充、纠偏、讨论：原样转交，按 `steer_agent` 的时机注入。
  - 要求停止：直接取消，立即生效。
  - 目标处于「可执行」：视为用户确认开始，带着这条消息开始执行；处于「待命」时留到开始后一并交给它。
  - 要求执行，而对话模式不允许：说明当前模式，由用户自行移除模式标签，见上文「运行模式」。
- 没有 @ 时，消息内容能明确对应某个主 agent 的直接下达指令，目标不明确时先询问用户。

两种视图的界面规则见 4.7。

**取消**

- 用户在主 agent 视图点击停止或取消：不经过调度 agent，harness 立即停止该主 agent，不弹确认。
- 用户在调度视图通过消息要求取消：由调度 agent 判断。用户明确指出要停止哪个任务时，直接取消；目标或意图不明确时，先显示确认卡。
- 取消后，该主 agent 队列中尚未注入的指令不再交给模型，界面上相关消息保留，分隔线用词不变。harness 推送生命周期事件告知调度 agent（区分用户手动取消与调度取消）。
- @ 主 agent 说「停下」与不带 @ 说明目标的效果相同，由调度 agent 判断后立即取消；点击取消不需要模型判断，生效最快。
- 用户手动取消后，在用户于调度视图发来新消息，或在该主 agent 的视图中直接继续之前，调度 agent 针对它的指令一律返回错误，避免自行重启用户刚停掉的任务。

**汇报**：是否汇报看这一轮由谁发起。

- **调度 agent 发起的一轮**（派发或下达指令）：主 agent 完成、失败或达到轮数上限时，把结论与改动的文件清单交回调度 agent，由它核对后在调度视图汇报；需要用户补充信息时，也先交给调度 agent，由它作答或转为询问用户。用户中途直接插话的，仍按这一轮的发起方汇报。
- **用户直接发起的一轮**：结果与提问都直接显示在主 agent 视图中，不触发调度 agent，失败时也不触发。结论摘要与改动的文件清单仍记入任务清单，调度 agent 下次运行时可以看到。用户不在该视图时，靠任务卡片与「任务」标签的状态和提醒得知结果。

用户在调度视图查询进展时，调度 agent 根据任务清单回答，不向主 agent 下达指令。

调度 agent 转交讨论与问答类消息时设为不汇报，因为回答已显示在主 agent 视图中，再汇报是重复：这一轮结束后不触发调度 agent，只在调度视图推送一条系统提示，点击任务名查看，结果记入任务清单；失败时仍照常触发。由调度 agent 转交、涉及修改文件的一律汇报。

**边界**

- 不能代用户批准权限，审批卡必须由用户操作；也不能代用户确认计划。
- 意图或目标不明确时，不执行取消或调整，改为询问用户。

**写入权**：写入权按工作区划分，同一工作区同一时刻只有一个主 agent 持有写入权，不影响其他工作区。不做冲突预判，也不做合并。

- **范围**：写入权按工作区 ID 登记，工作区已按规范化路径去重且不允许嵌套（见 4.9），不同工作区不会写到同一文件，可以同时写入。待命提示注明当前占用写入权的主 agent。
- **持有方式**：执行模式的主 agent 开始执行时取得写入权，直到它结束（完成、失败、达到上限或取消）才释放；运行期间的写文件与 shell 都只能由它执行。
- **执行模式**：派发时写入权已被占用，新的主 agent 进入「待命」，不开始执行。写入权释放后标为「可执行」，由用户确认开始，规则见下文「待命与可执行」。
- **询问模式**：只读，不需要写入权，不受影响。
- **计划模式**：确认前只读，不需要写入权，可与正在写入的主 agent 并行梳理并产出计划。用户确认后进入执行，按执行模式取得写入权；写入权被占用时同样待命。
- **计划可能过期**：计划期间读取的文件可能随后被正在写入的主 agent 修改。harness 记录计划 agent 读过的文件及读取时的状态；计划完成或用户确认计划时，若其中有文件已被修改，把计划标为「可能过期」并列出变化的文件，由用户决定先让主 agent 重新核对这些文件，还是直接确认。确认后待命期间文件又被修改的，开始执行时把变化的文件告知主 agent，要求先重新读取。
- **执行时的过期检查**：主 agent 读过的文件若随后被修改，`edit_file` 返回错误，要求重新读取后再编辑。与 M3「编辑前必须读过文件」一起实现，也覆盖用户手动修改的情况。
- **写入不留半截文件**：写类工具先写临时文件，再整体替换原文件，只读的 agent 只会读到修改前或修改后的完整内容。

**并发**：同时运行的主 agent 数上限默认 **3**，按工作区合计，设置中可改，建议范围 1～8。上限主要防止模型请求过多触发限流，也避免审批与汇报积压超出用户能跟进的量。

- 只统计运行中的主 agent：待命、可执行与已结束的不占名额；等待审批或等待用户补充信息的仍算运行中。调度 agent 不占名额。
- 子 agent 并发上限按每个主 agent 合计（见 4.8）。默认配置下，一个工作区同时进行的模型请求最多为调度 agent 1 个，加主 agent 与子 agent 3 + 3 × 4 = 15 个；多个工作区同时运行时按工作区数累加。

**待命与可执行**：写入权被占用与达到并发上限共用这套状态。

- 写入权释放或名额空出时，harness 把条件已满足的任务标为「可执行」，并在任务卡与调度视图提示，不调用模型，也不自动开始。刚结束的任务常要由用户验证，再经过多轮修复，自动开始下一个会占走写入权，使前一个任务无法继续修复。
- 由用户确认开始：点击任务卡片或主 agent 视图中的「开始」（不调用模型），在该视图中发送消息，或告诉调度 agent 开始。调度 agent 不能自行开始待命或可执行的任务。
- 可执行的任务不预占写入权与名额。用户先让其他任务继续、写入权再次被占用时，它回到「待命」。多个任务同时可执行时，用户先开始的取得写入权，其余需要写入权的回到待命。
- 用户不希望继续的，可在待命或可执行期间取消。
- 退出应用后，未结束的任务不在下次启动时自动恢复或开始，标为已中断，由用户决定是否继续。

**对话示例**

以下除注明外，示意调度视图中的消息形态。〔任务卡〕〔确认卡〕由 harness 按调度工具的调用渲染；〔系统〕提示由 harness 直接推送，不调用模型。示例中的任务与工作区均为虚构，各段相互独立，不构成连续的时间线。

直接回答：

> **用户**：同步预览的时间是在哪里格式化的？
>
> 〔工具卡片〕搜索内容 · 读取文件
>
> **调度 agent**：在 `SyncPreview.tsx` 里，直接用文件名中的时间，没有带秒。

派发主 agent，排查任务用询问模式：

> **用户**：把同步预览的时间显示修一下，顺便看看 runner 取消后会不会泄漏任务
>
> **调度 agent**：拆成两个任务并行处理。排查只需读取文件，用询问模式，不占写入权。
>
> 〔任务卡〕修复同步预览时间显示 · 执行 · 运行中
>
> 〔任务卡〕排查 runner 取消泄漏 · 询问 · 运行中

写入权被占用时待命，释放后由用户确认开始：

> **用户**：再把设置页标题栏的平台说明补一下
>
> **调度 agent**：已创建任务。写入权正被「修复同步预览时间显示」占用，等它释放后可以在任务卡上点「开始」。
>
> 〔任务卡〕补充标题栏平台说明 · 执行 · 待命（写入权被占用）
>
> 〔系统〕「修复同步预览时间显示」已完成，写入权已释放。「补充标题栏平台说明」现在可执行。［开始］
>
> **用户**：@修复同步预览时间显示 跨年的日期还是显示错了，再修一下
>
> 〔系统〕「修复同步预览时间显示」继续执行，「补充标题栏平台说明」回到待命。

@ 主 agent，调度 agent 原样转交：

> **用户**：@修复同步预览时间显示 时间要带秒
>
> **调度 agent**：已转给「修复同步预览时间显示」。

进入主 agent 视图直接指导，由用户切换模式（以下为主 agent 视图中的消息）：

> **用户**（「询问」标签）：残留的进程是哪一步启动的？
>
> **主 agent**：是 `run_shell` 启动的子进程，超时后只结束了外层 shell。
>
> **用户**（已移除「询问」标签）：那就改成结束整个进程树
>
> 〔系统〕转为执行模式，继续运行。
>
> 〔工具卡片〕编辑文件
>
> **主 agent**：已改为超时后结束整个进程树。
>
> **用户**：取消的时候也要这样处理

对话处于计划模式时要求执行，只提示，由用户自行关闭：

> **用户**：@排查取消后残留进程 按结论修掉
>
> **调度 agent**：当前是计划模式，不能修改文件。关掉输入框里的「计划」标签后告诉我继续，我就让它接着修。
>
> **用户**（已移除「计划」标签）：继续
>
> **调度 agent**：已让「排查取消后残留进程」转为执行模式接着修。

没有 @，由调度 agent 判断目标并下达指令：

> **用户**：同步预览的时间要带秒
>
> **调度 agent**：已转给「修复同步预览时间显示」。

对应主 agent 视图中显示：

> 〔调度指令〕显示时间保留到秒，格式与云盘快照文件名一致。
>
> 用户原话：「同步预览的时间要带秒」

明确取消：

> **用户**：排查那个不用做了
>
> **调度 agent**：已停止「排查 runner 取消泄漏」。

目标不明确，在输入框上方直接显示确认卡：

> **用户**：先停一下
>
> **调度 agent**：现在有两个任务在运行，要停哪个？

输入框上方：

> 〔确认卡〕□ 修复同步预览时间显示　□ 排查 runner 取消泄漏　［停止所选］［都不停］

连续的工作不拆分，由一个主 agent 完成：

> **用户**：先查清楚取消后为什么会残留进程，查到就修掉
>
> 〔任务卡〕排查并修复取消后残留进程 · 执行 · 运行中

同样的要求，写入权被占用时先排查，查清后由同一个主 agent 接着修：

> **用户**：先查清楚取消后为什么会残留进程，查到就修掉
>
> **调度 agent**：写入权正被「修复同步预览时间显示」占用，先用询问模式排查，查到后由它接着修。
>
> 〔任务卡〕排查并修复取消后残留进程 · 询问 · 运行中
>
> **调度 agent**：原因找到了：`run_shell` 超时后没有结束子进程。你说过查到就修，已让它接着修。
>
> 〔系统〕「排查并修复取消后残留进程」转为执行模式，继续运行。

发现用户没有提过的问题，先询问：

> **调度 agent**：「排查 runner 取消泄漏」已完成，没有发现泄漏。过程中看到 `run_shell` 的超时提示不够清楚，要派一个任务去改吗？

几个主 agent 接连结束，合并为一条汇报：

> **调度 agent**：两个任务都已结束。「修复同步预览时间显示」已完成，我核对了 `SyncPreview.tsx`，时间已带秒，测试通过；「梳理同步模块的错误码」达到轮数上限，只梳理完 push 部分，pull 部分要接着处理吗？

回答进展（根据任务清单回答，不向主 agent 下达指令）：

> **用户**：修得怎么样了
>
> **调度 agent**：「修复同步预览时间显示」正在运行，正在等你审批运行测试。

主 agent 需要补充信息，用户之前没给过答案，转为询问：

> **调度 agent**：「补充标题栏平台说明」想确认：macOS 上标题栏不改配色，写成「不支持」还是「跟随系统」？

用户之前已给过答案，直接代答并说明：

> **调度 agent**：「补充标题栏平台说明」问 Linux 是否要写，你前面说过「三个平台都写」，已按此回复它。

## 5. 测试策略

按项目约定，测试不使用真实 API Key，不发起真实模型请求，不读写系统凭据库中的真实条目。

- **模型层**：用 `wiremock` 返回预先写好的 SSE 响应，覆盖文本增量、分片 tool call 拼接、多个 tool call、推理内容、上游错误状态。
- **agent 循环**：用 wiremock 编排多轮响应（第一轮返回 tool call，第二轮返回最终答复），断言工具被执行、结果被回传、事件顺序正确。
  - 取消、轮数上限、工具报错不中断。
  - 取消必须对上轮次；启动前到达的取消在登记后生效；迟到取消不误伤下一轮。
  - M2～M6 插话：生成阶段中断当前请求并保留已产生内容；工具尚未开始执行时插话不跑本批工具；工具执行中插话等当前批次结束后注入且不新开顶层循环。
  - 插话到达时本轮已结束则作为新的一轮。取消后尚未注入的插话不进入后续模型上下文。
  - 取消或启动失败后，针对该轮的迟到运行中插话标为未生效，不再开新一轮。
- **工具**：用 `tempfile` 建临时工作区，覆盖路径逃逸拒绝、CRLF 文件替换、匹配不唯一、超时。
  - `read_file` 指定行范围时完整返回该范围，未指定时完整返回整个文件；`list_dir` 返回全部层级和条目；`glob`、`grep` 返回全部结果。
  - `run_shell` 覆盖输出截断（M4）。
  - 用户点名的区外文件（M4）：首次操作需审批，同一任务内再次操作同一文件不再审批，拒绝后不再访问，其他任务与新话题需重新审批；模型自行提出的区外路径拒绝；询问模式与计划确认前不能修改；应用数据根与用户数据根内的文件拒绝；位于其他工作区且其写入权被占用时修改等待释放。
  - 额外只读根（M8）：未附加的区外路径只读也拒绝；附加后只读工具可进入、写类工具仍拒绝；模型未获用户点名不得自行附加。
- **整轮撤销**（M8）：覆盖按对话轮次还原、新建文件删除、后续改动冲突提示；撤销只经 `undo_round` 执行。
- **子 agent**（M6）：用 wiremock 按请求内容区分主 agent 与子 agent 的响应，覆盖同一轮多个派发的结果顺序、并发上限（每个主 agent 各自计数，超出排队，不同主 agent 互不占用）、父任务取消连带子任务、子 agent 看不到 `spawn_agent`、达到轮数上限时强制结束、事件与条目带正确的 `agent_id`。
- **工作区**：用 `tempfile` 覆盖路径规范化与去重（含 Windows 大小写与分隔符差异）、拒绝不存在的路径、磁盘根目录、应用数据根与用户数据根内的路径、登记与重新指定路径时拒绝与已有工作区互相包含（含默认工作区）、默认工作区自动创建且不可移除、目录删除后标记不可用、重新指定路径后对话保留；主库重新打开后仍能从 `workspaces.json` 读回用户路径；`workspaces.json` 损坏时读写失败且原文件不被空映射覆盖；`remove` / `relocate` 在路径映射写入失败时回滚主库登记；拉取换库期间拒绝工作区列表与写入。
- **数据同步**：两台设备经同一云盘目录往返后数据一致，拉取后同步预览不把补登记误判为本机有改动；无快照时本机数据不动并写回失败状态；主库已替换后若补登记失败，仍把失败写入 `sync.json` 并保留备份。
- **对话与新话题**（M5）：每个工作区只有一条会话，重复进入取得同一条；历史按轮分页加载，一轮不会被切开；新话题之后的模型请求不含更早的消息，更早的消息仍可读取；撤销后恢复之前的上下文，分隔之后已有新内容时撤销返回错误；对话为空、末尾已是分隔、agent 正在输出或有未处理的确认卡（M7）时不能开始新话题。
- **调度层**（M7）：用 wiremock 区分调度请求与主 agent 请求。
  - 工具范围：调度 agent 只能看到只读工具与调度工具，看不到写文件、`run_shell` 与 `spawn_agent`；调度工具立即返回，不等待主 agent 结束。
  - 投递：调度视图中的消息一律到调度 agent，@ 只标明目标，内容为空时不发送；@ 且未改写时，主 agent 收到的内容与用户原话一致；设为不汇报的一轮正常结束后不触发调度 agent，失败时仍触发，结果都记入任务清单；调整指令附用户原话；直接回答的内容不进入主 agent。
  - 直接对话：主 agent 视图中的消息直接送达，不产生调度请求；用户发起的一轮结束或失败后不触发调度 agent，结论、改动文件与用户消息记入任务清单；调度 agent 发起的一轮中用户插话后仍照常汇报；已结束时开始新一轮并重新申请写入权与名额，申请不到时待命且消息不丢；可执行时发送消息即开始；没有调度视图的新消息时，调度 agent 针对用户直接发起的任务下达指令返回错误。
  - 模式切换：对话模式不允许执行时不下达指令，也不改变对话模式；用户移除模式标签并再次发送消息后，才可转为执行模式。用户在主 agent 视图中切换模式不受调度视图对话模式限制，运行中切换的从下一轮生效；用户切换过后，调度 agent 变更该任务的模式返回错误；计划确认后转为执行模式。
  - 运行中的事件：用户消息按插话时机注入；主 agent 事件不中断生成，在下一次模型调用前注入，多个事件合并处理。
  - 纠偏时机：主 agent 尚未开始执行工具时中断当前模型请求并注入，中断前的思考内容和正文保留在上下文中；已开始执行工具时，在当前工具批次结束后、下一次模型调用前注入。
  - 取消：取消指令立即停止目标主 agent，不影响其他主 agent；手动取消不经过调度 agent，用户在调度视图发来新消息或在该任务视图中继续前，调度 agent 针对该任务的指令返回错误；停止调度 agent 不影响主 agent；取消后未注入的指令与插话丢弃。
  - 参数校验：JSON 无法解析、含未知字段、缺少必填字段或枚举值非法时返回错误结果，不执行该调用，同批其他调用照常执行；目标不属于当前工作区时返回错误。
  - 自主范围：调度视图没有用户新消息期间，自动派发达到上限后返回错误，用户在调度视图发来消息或作出决定后重新计数。
  - 运行模式：调度 agent 派发或变更的模式高于用户在调度视图中最近一条消息发送时对话的模式时返回错误；已结束的主 agent 可在新一轮由询问转为执行，保留原上下文并重新申请写入权；未结束时变更模式返回错误。
  - 上下文：多个主 agent 的上下文互不混入；以往运行的只读工具调用与结果成对移出；新话题后未结束的任务仍在任务清单中，已结束的不再列出，用户 @ 后重新列出。
  - 写入权：同一工作区同一时刻只有一个主 agent 持有写入权，不同工作区可同时写入。询问模式与计划确认前不受写入权影响。计划读过的文件被修改后标为可能过期；读后被改的文件编辑失败。
  - 待命与可执行：写入权释放或名额空出后标为可执行，不自动开始；用户点击开始或告诉调度 agent 后才开始；没有用户新消息时调度 agent 启动它返回错误；写入权再次被占用时回到待命；多个可执行时只有先开始的取得写入权；待命与可执行的任务可取消。
  - 并发：主 agent 上限按工作区合计，不同工作区互不影响，待命、可执行与已结束的不占名额。
  - 界面：任务页按状态排序并显示提醒；点击卡片进入视图，返回与下拉切换正常；切到「调度」再切回时停在原任务，滚动位置与未发送的输入保留；审批在任一视图处理后两处同时移除；切换视图时右栏不变。

- **切页保活**：切到工作台或其他工作区后，进行中的循环仍在；回到该工作区能继续看到后续输出。不因切页调用 `agent_cancel`。

## 6. 里程碑

| 阶段 | 内容                                                                                                                                                                                                                                                                                             | 完成标志                                                                                               |
| ---- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ | ------------------------------------------------------------------------------------------------------ |
| M1   | 条目模型、Chat Completions 流式适配器、独立 HTTP 客户端、Ant Design X 聊天页（无工具）；默认模型 `deepseek-flash`；预留插话队列；`MenuKey` 切页且切到工作台不卸载聊天、不取消任务                                                                                                                | 能与 `deepseek-flash` 流式对话并可取消                                                                 |
| M2   | 工作区登记（含默认工作区）；在主库 `app.db` 建 `workspaces` 表并持久化工作区登记，本机路径写入 `workspaces.json`；聊天页提供工作区选择、添加、重新指定路径和移除；`read_file` / `list_dir` / `glob` / `grep` 与 agent 循环、事件推送、执行中插话（工具开始前中断当前生成，工具执行中等批次结束） | 能回答关于工作区内容的问题                                                                             |
| M3   | `edit_file` / `write_file`、运行模式（对话默认为执行模式，写自动；菜单选项为询问 / 计划，计划：正文 + 待办，确认后同会话执行；对话模式存入 `agent_sessions.mode`）、写后 diff 摘要                                                                                                               | 能按要求修改文件                                                                                       |
| M4   | `run_shell`：审批、超时、进程树终止、输出截断；用户点名的区外文件经审批后可读写                                                                                                                                                                                                                  | 能执行命令验证改动                                                                                     |
| M5   | 在主库 `app.db` 中增加会话与条目表，完成会话持久化，每个工作区一个对话；应用侧栏工作区列表（添加、重新指定路径和移除）、「新话题」、历史分页加载、`AGENTS.md` 注入、token 用量统计                                                                                                               | 选中工作区即可恢复并继续它的对话                                                                       |
| M6   | 子 agent：`spawn_agent`、`explore` 类型、并发默认 4 / 每子 agent 默认 24 轮（设置中可改）、前端折叠展示；子 agent 默认模型 `deepseek-flash`；输入框模型设置图标与弹窗，设置主 agent 和子 agent 的模型与推理等级                                                                                  | 主 agent 能并行派发搜索子任务并使用其结论                                                              |
| M7   | 调度 agent 与多个主 agent。调度 agent 的只读工具与调度工具、自主范围、消息处理见 4.10；调度视图、任务页、可直接对话的主 agent 视图、右栏计划、待审批与确认卡见 4.7；写入权、主 agent 并发与待命状态见 4.10；上下文压缩见 4.5                                                                     | 调度 agent 能直接回答问题，并行派发多个主 agent 处理不同任务，并调整或取消；用户能进入任务直接多轮指导 |
| M8   | 按需增强：额外只读根、整轮撤销、符号大纲工具（tree-sitter）、`verify` / `review` 子 agent、worktree 并行、Responses / Anthropic 适配器、右栏新标签类型（文件只读预览、主 agent 改动汇总、`run_shell` 完整输出）、长对话体验优化（见 4.7）                                                        | 按实际使用中的短板逐项推进                                                                             |

M2 完成后应能回答关于工作区内容的问题；M3、M4 完成后是一个可用的 agent。改错回撤在整轮撤销之前依赖 git。M1、M2 实现 runner 时就要落实 4.2 的扩展点，M6 才主要是新增一个工具，M7 再新增调度层，并沿用 runner 在工具开始前中断生成的能力处理纠偏。M2～M6 每个会话只有一个主 agent，用户消息直接交给它。

### 6.1 阶段安排说明

M2 相对原先的阶段划分，按下面几条收口。设计细节写在对应章节，这里只记为何这样切。

- **工作区表放在 M2**：M2 要登记项目工作区，登记只放在内存会在重启后丢失。工作区最终存放在 `app.db`，提前建表可以避免 M5 再迁移工作区登记。M2 只建 `workspaces` 表；M5 在这个库中增加会话与条目表。见 4.6。
- **工作区入口先放在聊天页**：侧栏工作区列表属于 M5。M2 要能选择项目目录，因此 M2～M4 在聊天页提供工作区选择、添加、重新指定路径和移除。见 4.7。
- **用户点名的区外文件随 M4**：首次操作需要审批，审批挂起和审批界面与 shell 审批同属 M4。M4 之前区外路径一律拒绝。额外只读根仍留在 M8。见 4.3。
- **主 agent 轮数上限为 40**：M1 的上限是 1，只够一次无工具回复；M2 需要多轮调用只读工具后再回答。见 4.2。
- **登记工作区时拒绝磁盘根目录**：把磁盘根登记为工作区，会让工具的访问范围覆盖整块磁盘。见 4.9。
- **插话时机**：进行中的模型请求无法追加新的提示词，继续完成偏离用户意图的生成不如中断后按最新意图重新生成。规则见 4.2；M7 的纠偏沿用同一时机，见 4.10。
- **只读工具不限制输出大小**：读取范围由模型根据工具描述引导自行选择，避免截掉模型需要的内容。见 4.3。
- **提示词身份与回复语言**：身份用「智能助手」，回复语言跟随用户当前消息。见 4.5。

## 7. 平台差异

以下能力实现时需要按平台处理，行为不一致的部分写入 `docs/应用平台差异说明.md`，并在功能入口说明：

- system prompt 向模型说明的 shell：Windows 为 PowerShell，macOS 为 zsh，其他平台为 bash。这是提示词中的环境说明。
- `run_shell`（M4）：Windows 用 PowerShell，macOS / Linux 用用户默认 shell 或 `sh`。
- 进程树终止：Windows 用 Job Object，macOS / Linux 用进程组。
- worktree 并行（M8）：依赖本机安装 git，检测不到时给出可读提示。
- `open_path`：用系统默认程序打开工作区内路径；各桌面平台都提供，失败时返回可读错误。

## 附：主流 agent 的文件检索方式

| 产品           | 方式                                             | 向量索引 |
| -------------- | ------------------------------------------------ | -------- |
| Claude Code    | Grep / Glob / Read，加上负责搜索的子 agent       | 否       |
| Codex CLI      | 在 shell 中执行 `rg`、`find` 等命令              | 否       |
| Cline          | 正则搜索、读文件、tree-sitter 列出符号定义       | 否       |
| Aider          | tree-sitter 提取定义与引用，按图排序生成仓库地图 | 否       |
| Cursor         | grep 与语义搜索两种工具并存，索引在云端          | 是       |
| Windsurf       | 语义索引，加上专门训练的快速并行 grep 子 agent   | 是       |
| GitHub Copilot | 远端代码搜索索引加本地索引                       | 是       |

共同趋势：主动搜索是基础；语义检索即使存在，也作为与 grep 并列的可选工具由模型决定是否调用，而不是每轮自动做检索增强。

## 附：多 agent 形态取舍

| 形态              | 做法                                                                                                                                             | 场景价值 | 本项目    |
| ----------------- | ------------------------------------------------------------------------------------------------------------------------------------------------ | -------- | --------- |
| 子 agent          | 主 agent 派发子任务，子 agent 独立上下文，只交回结论                                                                                             | 高       | M6 起采用 |
| 审查 agent        | 改完后由另一个 agent 只读审查 diff                                                                                                               | 中       | M8 按需   |
| 并行独立 agent    | 多个 agent 各在一个 git worktree 中工作，由用户挑选或合并                                                                                        | 中高     | M8 按需   |
| 调度 + 多主 agent | 调度 agent 与用户对话、派发主 agent 并下达指令；多个主 agent 共用工作区并行处理不同任务；同一工作区同一时刻只有一个主 agent 写入，其余待命或只读 | 中高     | M7        |
| 角色协作          | 规划、执行、审查等角色互相对话（AutoGen、CrewAI 一类）                                                                                           | 低       | 不做      |

调度层与角色协作的区别：调度 agent 与主 agent 之间只有单向的派发、指令与结论汇报，不互相讨论；每个主 agent 独立完成自己的任务。

主流工具（Claude Code、Cursor 等）采用子 agent、审查 agent 与并行独立 agent，基本不采用角色对话式协作；Cognition 的《Don't Build Multi-Agents》与 Anthropic 对其多 agent 研究系统的介绍都指出，角色对话式协作的上下文割裂与 token 成本问题尤为突出。
