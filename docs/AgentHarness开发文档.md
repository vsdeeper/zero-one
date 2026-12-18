# Agent Harness 开发文档

本文档记录在本应用内实现**编码 agent harness** 的目标、关键决策、模块设计与里程碑。文中 Rust / TS 代码均为接口示意，落地时以实际实现为准。

## 1. 目标与范围

harness 是包在大模型外面的循环：把对话与可用工具发给模型，模型要求调用工具时由本机执行，把结果追加回对话后再次调用模型，直到模型给出最终答复。上下文管理、权限、流式输出、持久化都围绕这个循环展开。

**目标**

- 聚焦代码开发场景：理解代码库、修改代码、执行命令验证。
- 模型能力使用云 API，API Key 沿用现有方案（系统凭据库，请求由 Rust 代发）。
- 全部能力在 Rust 后端实现，前端只负责展示与交互。

**非目标**

- 不建向量索引，不做语义检索（不引入 sqlite-vec / fastembed-rs）。
- 不引入 Python 运行时，不做本地模型推理。
- 不做角色之间自由对话的多 agent 协作（如规划、编码、审查角色互相对话）。多 agent 只采用「主 agent 派发子 agent」一种模式，见 4.8。
- 第一版不做工作区与对话的跨设备同步，不做多根目录工作区，不做对话文件夹与标签，见 4.9。

## 2. 关键决策

| 决策                                                                        | 理由                                                                                                                                                     |
| --------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------- |
| 全部用 Rust 实现，不引入 Python                                             | harness 只涉及 HTTP、工具执行、状态管理与事件推送；Python 生态优势在模型训练与本地推理，打包进桌面应用代价大（包体、跨平台构建、误报）                   |
| 模型走云 API                                                                | 免本地推理与模型分发，质量与上限由供应商保证                                                                                                             |
| 内部消息按「条目」建模，协议各写一个适配器                                  | 条目式模型可无损转换为 Chat Completions / Responses / Anthropic Messages，反向会丢失推理内容等信息                                                       |
| 第一个适配器跟随主力模型，当前为 Chat Completions                           | 现有供应商为 DeepSeek；Chat Completions 是 OpenAI 之外各家通用的兼容标准                                                                                 |
| 代码检索靠主动搜索（grep / glob / read），不建索引                          | 索引会随 agent 编辑而过期；模型自行换关键词、顺着 import 追踪的效果优于一次性召回；与 Claude Code、Codex CLI、Cline 的做法一致                           |
| 编辑采用「精确字符串替换 + 唯一性校验」                                     | 目前最稳的编辑方式；让模型输出 diff / patch 的出错率明显更高                                                                                             |
| 项目知识靠规则文件注入                                                      | `AGENTS.md` 等直接拼进 system prompt，不走检索                                                                                                           |
| 多 agent 只做「主 agent 派发子 agent」                                      | 子 agent 隔离上下文、可并行、可用便宜模型，是主流编码 agent 的共同做法；角色对话式协作会因各自只看到局部上下文而做出互相矛盾的决定，token 消耗也成倍增加 |
| 组织结构只分「工作区 → 对话」两层，默认工作区是应用管理的普通工作区         | 编码 agent 的工具必须有根目录做沙箱，工作区是功能前提；所有对话都有工作区，工具、权限、检查点无需处理「无工作区」分支                                    |
| agent 数据存独立的本机库文件 `agent.db`（应用数据根），不进可同步的 `data/` | 工作区根目录是本机路径，换设备即失效；独立库也不受同步换库时关池的影响，同步期间运行中的 agent 不会中断                                                  |
| 子 agent 用同一个 runner 递归实现，不引入框架                               | 子 agent 只是换一份配置再跑一次循环；流式事件、审批、取消等核心需求都要深度定制，Rust 或 Python 的 agent 框架反而不好控制                                |

## 3. 总体架构

### 3.1 核心循环

```mermaid
flowchart TD
    A[用户输入] --> B[组装上下文：system prompt + 历史 + 工具定义]
    B --> C[调用模型（流式）]
    C --> D{有工具调用？}
    D -- 否 --> E[输出最终答复，结束]
    D -- 是 --> F[权限检查 / 用户审批]
    F --> G[执行工具]
    G --> H[截断结果并追加到历史]
    H --> I{超过轮数上限或已取消？}
    I -- 否 --> B
    I -- 是 --> J[终止并提示]
```

### 3.2 模块落点

遵循现有分层 `commands → services → db`：

```
src-tauri/src/
  services/
    llm/                 模型层：条目模型、协议适配器、SSE 解析
      types.rs           内部条目与流式事件
      openai_chat.rs     Chat Completions 适配器（首个）
      sse.rs
    agent/               harness 主体
      runner.rs          agent 循环（可重入）、取消、轮数上限
      config.rs          AgentConfig：主 agent 与各类子 agent 的提示词、工具集、模型、预算
      subagent.rs        spawn_agent 工具：子 agent 的并发调度与结果收集
      events.rs          带 agent 标识的事件分发
      context.rs         system prompt 组装、截断、（后期）压缩
      permission.rs      权限策略与审批挂起
      checkpoint.rs      编辑前检查点与撤销
      tools/             工具注册表与各工具实现
    workspace.rs         工作区登记、路径规范化与去重、可用性检查、默认工作区
  db/                    本机 agent 库的连接池、migration 与仓储（工作区、会话、条目）
  dto/agent.rs           跨 IPC 的事件与会话 DTO（ts-rs 生成）
  dto/workspace.rs       工作区 DTO
  commands/agent.rs      agent_start / agent_cancel / agent_approve 等，仅转发
  commands/workspace.rs  工作区的登记、移除、重新指定路径，仅转发

src/
  lib/api/agent.ts       类型化 IPC 封装
  lib/api/workspace.ts
  features/agent/        聊天页：按工作区分组的对话侧栏、消息流、工具调用卡片、审批交互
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
    Usage { input_tokens: u64, output_tokens: u64 },
    Done { stop_reason: StopReason },
}

#[async_trait]
pub trait ModelAdapter: Send + Sync {
    async fn stream(
        &self,
        req: ModelRequest, // 条目、工具定义、模型名、推理强度等
        cancel: CancellationToken,
    ) -> AppResult<BoxStream<'static, AppResult<StreamEvent>>>;
}
```

**Chat Completions 适配器要点**

- reqwest 需开启 `stream` feature，用 `bytes_stream()` 读取 SSE；SSE 解析自行实现（约百行），或使用 `eventsource-stream`。
- 流式下 tool call 的 `arguments` 是分片到达的，按 `index` 累积，流结束（`finish_reason`）后再整体解析 JSON。
- 推理模型的 reasoning 字段各家不同，统一映射为 `ReasoningDelta`，不混入正文。
- 一次返回多个 tool call 时，下一轮请求必须为**每个** `tool_call_id` 都带上结果，否则接口直接报错。

**HTTP 客户端**：现有 `http::client::build_http_client` 设置了 15 秒**总超时**，会切断长时间的流式响应。模型请求需单独构建客户端：只设连接超时与读取空闲超时（`read_timeout`），不设总超时，整体时长由取消与轮数上限控制。

**后续适配器**

- Responses：OpenAI 模型专用，使用 `store: false` 无状态模式，每轮发送完整历史，并回传加密推理内容（对应 `Reasoning.opaque`）以保持跨轮推理。
- Anthropic Messages：Claude 模型；部分国内厂商也提供兼容接口。

不使用 Responses 的 `previous_response_id` 有状态模式：harness 需要自行掌控完整历史，才能做截断、压缩、本地持久化与中途切换模型。

### 4.2 Agent 循环（`services/agent/runner.rs`）

runner 从第一版起就按**可重入**设计：所有差异都由参数传入，不依赖全局状态。主 agent 与子 agent 调用的是同一个函数，只是配置不同。

```rust
pub struct AgentConfig {
    pub kind: AgentKind,              // Main / Explore / ……
    pub system_prompt: String,
    pub tools: ToolSet,               // 工具注册表的子集
    pub model: ModelRef,              // 供应商 + 模型名，子 agent 可用便宜模型
    pub max_turns: u32,
    pub token_budget: Option<u64>,
    pub can_spawn: bool,              // 子 agent 为 false，限制嵌套深度为一层
}

/// 递归调用的 async 函数需要经过一层装箱
pub fn run(
    config: AgentConfig,
    input: String,
    ctx: Arc<RunContext>,             // HTTP 客户端、工具注册表、工作区根目录等共享资源
    cancel: CancellationToken,
    events: EventSink,                // 内部携带 agent_id，转发到前端 Channel
) -> BoxFuture<'static, AppResult<RunOutcome>>;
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
    for call in tool_calls {
        let output = match permission.check(&call).await {
            Decision::Allow => tools.run(&call, &cancel).await,
            Decision::Deny(reason) => ToolOutput::error(reason),
        };
        items.push(Item::ToolResult { call_id: call.id, output: truncate(output), .. });
    }
}
Err(AppError::... /* 超过最大轮数 */)
```

- **终止条件**：模型不再调用工具、达到 `max_turns`、用户取消、出现不可恢复的错误（鉴权失败、网络中断）。
- **工具错误不中断循环**：参数解析失败、文件不存在等都作为 `is_error` 结果交回模型，让它自行修正。
- **取消**：用 `tokio_util::sync::CancellationToken` 贯穿模型请求与工具执行；取消时中断 HTTP 流并结束正在运行的进程。
- **并行工具调用**：只读工具（含只读子 agent）可并发执行；写文件与 shell 按顺序执行，避免互相干扰。
- 同一会话同时只允许一个顶层循环，运行句柄挂在 `AppState`；子 agent 在该循环内部运行，不单独占用会话。

**必须从第一版就预留的扩展点**（以后再补改动面很大）：

1. `run` 接收 `AgentConfig`，不写死提示词、工具集与模型。
2. 事件从一开始就带 `agent_id` 与 `parent_agent_id`。
3. 工具注册表支持按访问级别或名称取子集。
4. 工作区根目录放在 `ToolContext` 里传入，不做全局配置，以后可指向 worktree。
5. 取消一律用 `CancellationToken`，不用布尔标志，子任务用 `child_token()`。
6. 持久化的条目带 `agent_id`（见 4.6）。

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

| 工具          | 访问级别 | 要点                                                                            |
| ------------- | -------- | ------------------------------------------------------------------------------- |
| `read_file`   | 只读     | 支持行范围；输出带行号；超长截断并提示剩余行数；拒绝二进制文件                  |
| `list_dir`    | 只读     | 遵守 `.gitignore`；限制深度与条数                                               |
| `glob`        | 只读     | 用 `ignore` crate 遍历，按修改时间排序                                          |
| `grep`        | 只读     | 用 `grep-searcher` + `grep-regex`（ripgrep 底层库）；支持文件过滤；限制结果条数 |
| `edit_file`   | 写       | 精确替换，匹配不唯一或不存在时返回错误并要求补充上下文                          |
| `write_file`  | 写       | 仅用于新建文件或整体重写                                                        |
| `run_shell`   | 执行     | 需审批；带超时；取消时结束整个进程树；输出截断                                  |
| `spawn_agent` | 派发     | 仅 `can_spawn` 的 agent 可见；派发只读子 agent，返回其最终结论（M6，见 4.8）    |

**通用约束**

- **路径沙箱**：所有路径解析后必须位于 `ToolContext` 中工作区根目录之内，处理 `..` 与符号链接逃逸。
- **输出截断**：每个工具结果设字符上限，截断时注明「已截断，可缩小范围重试」。
- **换行符**：Windows 下文件常为 CRLF，而模型给出的文本通常是 LF。`edit_file` 匹配前统一换行符，写回时保留文件原有风格。
- **编码**：非 UTF-8 文件返回可读错误，不静默乱码写回。
- **工具描述**：工具描述的质量对效果的影响往往大于实现本身，需要随评测持续迭代。

### 4.4 权限与撤销（`permission.rs` / `checkpoint.rs`）

- **默认策略**：只读工具自动执行；写类工具与 shell 需要审批，后续再加命令白名单与「本会话内始终允许」。
- **权限记忆按工作区隔离**：「在此工作区始终允许」类授权存在该工作区的 `settings` 中，不跨工作区生效，也没有全局授权。
- **审批挂起**：执行前推送 `ApprovalRequired` 事件，用 `tokio::sync::oneshot` 挂起；前端调用 `agent_approve` 带上决定后唤醒。取消会话时所有挂起的审批视为拒绝。
- **子 agent 的权限**：只能是父 agent 的子集；子 agent 的审批请求走同一套机制冒泡到前端，并标明来自哪个 agent。
- **检查点**：每次写文件前保存原内容（新建文件记为「不存在」），支持按工具调用或按整轮撤销。检查点按工作区归属，存放在应用数据根下的 `checkpoints/`（见 4.6），不进可同步的 `data/` 工作区。

### 4.5 上下文与提示词（`context.rs`）

system prompt 注入：

- 操作系统与 shell（Windows 下为 PowerShell，否则模型会写出 bash 命令）。
- 工作区根路径、当前日期。
- 工作区根目录的 `AGENTS.md`（及按约定引用的规则文件），设长度上限。
- 工具使用准则：先搜索再修改、编辑前必须读过文件、不确定时询问用户。

上下文管理分阶段：

1. 第一版：工具结果截断 + 记录每轮 token 用量，接近上限时提示用户开新会话。
2. 后期：自动压缩，把早期轮次总结为摘要条目，保留最近若干轮原文。

### 4.6 会话持久化（`db/`）

工作区、会话与条目存放在**独立的本机库** `agent.db`：一个与主库同为 SQLite 格式的库文件，放在应用数据根，与 `settings.json`、`sync.json` 同级，有自己的连接池与 migration 目录，**不放进**会同步到云盘的 `data/`。

agent 相关文件在应用数据根中的位置（Windows 下应用数据根一般为 `%APPDATA%\com.zeroone\`）：

```
<应用数据根>/                本机私有，不同步
├── settings.json            界面偏好（现有）
├── sync.json                同步状态（现有）
├── agent.db                 新增：工作区、会话、条目
├── checkpoints/             新增：写文件前保存的原内容，按工作区分目录，用于撤销
├── workspaces/default/      新增：默认工作区的根目录
└── data/                    可同步工作区，镜像到云盘（现有）
    └── app.db               主库（现有）
```

不放进主库 `data/app.db` 的原因：

- **路径换设备即失效**：工作区记录的是本机路径（如 `D:\work\project`），同步到其他设备后大概率不存在。
- **不受同步换库影响**：同步拉取时主库要关池再整体替换；agent 数据独立后，同步期间运行中的 agent 不会被打断。

用 SQLite 库文件而不是 JSON 文件：条目在运行中逐条追加写入，还需要按工作区列出对话、按标题搜索，这些用 SQLite 更合适。代价是多一个连接池与一套 migration，但它不参与同步，没有关池换库、快照与镜像等流程，比主库简单得多。路径常量与解析沿用 `db::paths` 的约定，在 `ResolvedPaths` 中补充对应字段。

示意结构：

- `workspaces`：`id`、`name`、`root_path`（规范化后唯一）、`kind`（`default` / `user`）、`settings`（JSON：权限记忆、默认模型等）、`created_at`、`last_opened_at`。
- `agent_sessions`：`id`、`workspace_id`（非空）、`title`、`provider_id`、`model`、`pinned`、`archived`、`created_at`、`updated_at`。
- `agent_items`：`id`、`session_id`、`agent_id`、`parent_agent_id`、`seq`、`kind`、`payload`（JSON）、`created_at`。

条目按 `seq` 追加写入，恢复会话时按序重建；DB 实体经 `dto` 映射后再跨 IPC 返回。

主 agent 的 `agent_id` 固定为 `main`；子 agent 用派发它的 `spawn_agent` 调用 id 作为 `agent_id`，这样恢复会话时能把子 agent 的过程挂回对应的工具调用卡片。重建主 agent 的模型上下文时只取 `agent_id = main` 的条目，子 agent 的中间过程不进入主上下文。

### 4.7 IPC 与前端

**命令**（`commands/agent.rs`，只做接收与转发）

- `agent_start(session_id, input, channel)`：启动一轮循环，事件经 `tauri::ipc::Channel` 推送。
- `agent_cancel(session_id)`
- `agent_approve(session_id, call_id, decision)`
- `agent_create_session(workspace_id)` / `agent_list_sessions` / `agent_get_session` / `agent_update_session(...)`（重命名、置顶、归档）/ `agent_undo(...)`
- `workspace_list` / `workspace_add(root_path)` / `workspace_remove(id)` / `workspace_relocate(id, root_path)`：`commands/workspace.rs`，添加时经系统目录选择框选取文件夹

**事件 DTO**（`dto/agent.rs`，ts-rs 生成到 `src/lib/api/bindings/`）

`TextDelta`、`ReasoningDelta`、`ToolStarted`、`ApprovalRequired`、`ToolFinished`、`Usage`、`TurnFinished`、`Error`，以及子 agent 的 `AgentSpawned`、`AgentFinished`。

每个事件都带 `agent_id` 与 `parent_agent_id`。

**前端**（`features/agent/`）

- 对话侧栏按工作区分组，组内按置顶与最近更新时间排序；默认工作区固定在最前；不可用的工作区置灰并提供「重新指定路径」。
- 消息流渲染：正文、可折叠的推理内容、工具调用卡片（参数、结果、耗时）。
- 子 agent 的过程按 `agent_id` 折叠展示在对应的 `spawn_agent` 卡片下，默认只显示任务说明、状态与最终结论。
- 写文件审批展示 diff；shell 审批展示完整命令与工作目录。
- 错误一律经 `App.useApp()` 的 `message` 提示，按 `IpcError.code` 分支处理。

### 4.8 子 agent（`services/agent/subagent.rs`）

**定位**：主 agent 通过 `spawn_agent` 工具派发子任务。子 agent 有独立的对话历史，跑完循环后只把最终结论作为工具结果交回。价值在于三点：大量搜索的中间结果不撑爆主上下文；互不依赖的调查可以并行；可以用更便宜、更快的模型。

**执行流程**

1. 主 agent 的模型在某一轮返回一个或多个 `spawn_agent` 调用，参数为自包含的任务说明与子 agent 类型。
2. runner 为每个调用启动一个异步任务，用对应类型的 `AgentConfig` 递归调用 `runner::run`。
3. 子 agent 独立跑完循环，最终答复作为该调用的 `ToolResult` 交回；同一轮的多个结果按调用顺序收集，保证每个 `tool_call_id` 都有结果。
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

**派发决策**：派不派、派几个、交代什么任务，由主 agent 的模型自主决定，harness 不写规则判断。harness 通过以下手段引导并兜底：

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
   - 修改代码（子 agent 只有只读工具）

   子 agent 看不到当前对话，task 必须自包含：写明目标、已知线索、需要返回的内容与格式。
   ```

2. **子 agent 类型说明**：每种类型配一段用途描述，由模型按描述挑选。
3. **system prompt 准则**：如「面对陌生代码库的开放性问题，先派子 agent 搜索，再基于结论行动」。
4. **硬性约束**（在代码中强制，不依赖模型自觉）：
   - 嵌套深度一层：子 agent 的 `can_spawn` 为 false，看不到 `spawn_agent`。
   - 并发上限、每个子 agent 的轮数与 token 预算；超出时强制结束，并交回已有结论与「已达上限」说明。
   - 工具集只能是父 agent 的子集，第一版子 agent 只有只读工具。

此外还有两种触发来源，不经主 agent 判断：

- **用户显式指定**：用户在输入中要求派发，或前端提供入口；仍由模型执行，只是用户替它做了决定。
- **harness 按规则调用**：在固定时机直接调用辅助模型，如上下文压缩时的总结、（后期）每轮改完代码后的只读审查。这些属于流程的一部分，复用同一个 runner 与 `AgentConfig`。

**子 agent 类型**

| 类型      | 工具                                                     | 模型     | 阶段 |
| --------- | -------------------------------------------------------- | -------- | ---- |
| `explore` | `read_file` / `list_dir` / `glob` / `grep`               | 便宜快速 | M6   |
| `verify`  | 只读工具 + `run_shell`（仍需审批），用于跑测试并总结日志 | 便宜快速 | M7   |
| `review`  | 只读工具，审查本轮 diff                                  | 主力模型 | M7   |

**写冲突**：同一目录同一时刻只允许一个 agent 写。第一版子 agent 一律只读；若以后支持写类子 agent，要么串行执行，要么各自用 `git worktree` 建独立目录作为 `ToolContext` 的工作区根目录，由用户挑选或合并结果，harness 不自动合并。

**可观测性**：记录每次派发的任务说明、类型、轮数、token 用量、耗时与是否被取消。常见问题有两类：派发过度（一次 grep 能解决也派子 agent）与任务说明不完整（子 agent 缺少关键线索而搜偏），基本都通过修改工具描述改善；更换主力模型后需重新观察。

### 4.9 工作区与对话（`services/workspace.rs`）

**两层结构**：工作区 → 对话。不另设对话分类，侧栏按工作区分组已足够。

**工作区**是一个登记过的项目文件夹，承载该项目范围内的一切：

- 工具根目录，即路径沙箱的边界（`ToolContext` 的工作区根目录由此而来）。
- 项目规则：根目录下的 `AGENTS.md`。
- 权限记忆（见 4.4）与检查点。
- （后期）项目级默认模型。

一个工作区只对应一个根目录，不做多根目录工作区。

**默认工作区**：应用首次启动时自动创建，根目录为应用数据根下的 `workspaces/default/`，用于不属于任何项目的需求（写临时脚本、解释代码片段等）。它在数据上与普通工作区完全一致，只是 `kind = default`、由应用管理、不可移除、不可重新指定路径。因此所有对话都必然属于某个工作区。

**登记与去重**：`root_path` 规范化后再比较与存储：转为绝对路径、解析符号链接、统一分隔符；Windows 下不区分大小写并统一盘符大小写。同一文件夹不能登记两次。登记时还需校验：路径存在且是目录；不能是应用数据根本身或其子目录（默认工作区除外）。

**可用性**：打开工作区或启动 agent 前检查根目录是否存在。文件夹被移动或删除时标记为不可用：历史对话可查看，不能继续运行 agent，前端提示「重新指定路径」（`workspace_relocate`）。重新指定后对话与权限记忆保留。

**移除**：移除工作区只删除登记、对话与检查点，不触碰项目文件夹本身；需 Popconfirm 二次确认。

**对话管理**：第一版提供新建、重命名、搜索（按标题）、置顶、归档；对话标题可在首轮结束后由模型生成。文件夹与标签等对话数量多到确实难找时再考虑。

**与 worktree 的关系**：子 agent 并行用的 worktree（M7）是某个工作区下的临时子目录，属于该工作区，不登记为新工作区，也不出现在侧栏。

**跨设备同步**：第一版不做。以后如需同步，按「工作区名称 + 在新设备上重新指定路径」映射，而不是同步路径本身。

## 5. 测试策略

- **模型层**：用 `wiremock` 返回预先写好的 SSE 响应，覆盖文本增量、分片 tool call 拼接、多个 tool call、推理内容、上游错误状态。
- **agent 循环**：用 wiremock 编排多轮响应（第一轮返回 tool call，第二轮返回最终答复），断言工具被执行、结果被回传、事件顺序正确；覆盖取消、轮数上限、工具报错不中断。
- **工具**：用 `tempfile` 建临时工作区，覆盖路径逃逸拒绝、CRLF 文件替换、匹配不唯一、输出截断、超时。
- **子 agent**：用 wiremock 按请求内容区分主 agent 与子 agent 的响应，覆盖同一轮多个派发的结果顺序、并发上限、父任务取消连带子任务、子 agent 看不到 `spawn_agent`、预算耗尽时强制结束、事件与条目带正确的 `agent_id`。
- **工作区**：用 `tempfile` 覆盖路径规范化与去重（含 Windows 大小写与分隔符差异）、拒绝不存在的路径与应用数据根内的路径、默认工作区自动创建且不可移除、目录删除后标记不可用、重新指定路径后对话保留。
- 按项目约定，测试不使用真实 API Key，不发起真实模型请求，不读写系统凭据库中的真实条目。

## 6. 里程碑

| 阶段 | 内容                                                                                                                         | 完成标志                                  |
| ---- | ---------------------------------------------------------------------------------------------------------------------------- | ----------------------------------------- |
| M1   | 条目模型、Chat Completions 流式适配器、独立 HTTP 客户端、聊天页（无工具）                                                    | 能与 DeepSeek 流式对话并可取消            |
| M2   | 工作区登记（含默认工作区）、`read_file` / `list_dir` / `glob` / `grep` 与 agent 循环、事件推送                               | 能回答关于代码库的问题                    |
| M3   | `edit_file` / `write_file`、diff 审批、检查点与撤销                                                                          | 能按要求修改代码且可撤销                  |
| M4   | `run_shell`：审批、超时、进程树终止、输出截断                                                                                | 能执行测试、构建等命令验证改动            |
| M5   | 本机 agent 库与会话持久化、按工作区分组的对话侧栏（重命名、搜索、置顶、归档）、`AGENTS.md` 注入、token 用量统计              | 可按工作区浏览并恢复历史会话              |
| M6   | 子 agent：`spawn_agent`、`explore` 类型、并发与预算控制、前端折叠展示                                                        | 主 agent 能并行派发搜索子任务并使用其结论 |
| M7   | 按需增强：符号大纲工具（tree-sitter）、上下文压缩、`verify` / `review` 子 agent、worktree 并行、Responses / Anthropic 适配器 | 按实际使用中的短板逐项推进                |

M2 完成即可看到明显效果，M3、M4 完成后是一个可用的编码 agent。M1、M2 实现 runner 时就要落实 4.2 的扩展点，M6 才能只是新增一个工具的工作量。

## 7. 平台差异

以下能力实现时需要按平台处理，行为不一致的部分落地后写入 `docs/应用平台差异说明.md`，并在功能入口说明：

- `run_shell`：Windows 用 PowerShell，macOS / Linux 用用户默认 shell 或 `sh`。
- 进程树终止：Windows 用 Job Object，macOS / Linux 用进程组。
- worktree 并行（M7）：依赖本机安装 git，检测不到时给出可读提示。

## 8. 待定问题

- **写文件审批模式**：先确认 diff 再应用，还是直接应用但可撤销。
- **首个主力模型**：决定第一个适配器与默认提示词的调优对象。
- **子 agent 默认模型**：用哪家的哪个便宜模型，是否允许用户在设置中指定。
- **子 agent 并发与预算默认值**：并发上限、轮数与 token 预算。

## 附：主流编码 agent 的代码检索方式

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

| 形态           | 做法                                                      | 编码场景价值 | 本项目    |
| -------------- | --------------------------------------------------------- | ------------ | --------- |
| 子 agent       | 主 agent 派发子任务，子 agent 独立上下文，只交回结论      | 高           | M6 起采用 |
| 审查 agent     | 改完后由另一个 agent 只读审查 diff                        | 中           | M7 按需   |
| 并行独立 agent | 多个 agent 各在一个 git worktree 中工作，由用户挑选或合并 | 中高         | M7 按需   |
| 角色协作       | 规划、编码、审查等角色互相对话（AutoGen、CrewAI 一类）    | 低           | 不做      |

主流编码工具（Claude Code、Cursor 等）采用前三种，基本不采用角色对话式协作；Cognition 的《Don't Build Multi-Agents》与 Anthropic 对其多 agent 研究系统的介绍都指出，角色对话式协作的上下文割裂与 token 成本问题在编码场景中尤为突出。
