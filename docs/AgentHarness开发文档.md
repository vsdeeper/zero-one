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
- 第一版不做工作区与对话的跨设备同步，不做多根可写工作区，不做对话文件夹与标签，见 4.9。参考工作区外的其他项目用「额外只读根」，见 4.3 / 4.9。
- 第一版不做应用内整轮撤销与检查点；项目工作区可用 git 回撤。整轮撤销作为后期能力，见 4.4。

## 2. 关键决策

| 决策                                                                                         | 理由                                                                                                                                                     |
| -------------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------- |
| 全部用 Rust 实现，不引入 Python                                                              | harness 只涉及 HTTP、工具执行、状态管理与事件推送；Python 生态优势在模型训练与本地推理，打包进桌面应用代价大（包体、跨平台构建、误报）                   |
| 模型走云 API                                                                                 | 免本地推理与模型分发，质量与上限由供应商保证                                                                                                             |
| 内部消息按「条目」建模，协议各写一个适配器                                                   | 条目式模型可无损转换为 Chat Completions / Responses / Anthropic Messages，反向会丢失推理内容等信息                                                       |
| 第一个适配器跟随主力模型，当前为 Chat Completions                                            | 现有供应商为 DeepSeek；Chat Completions 是 OpenAI 之外各家通用的兼容标准                                                                                 |
| 首个主力模型定为 `deepseek-flash`                                                            | 第一个适配器、默认提示词与工具描述都按该模型调优；用户仍可在已配置的供应商模型中改选                                                                     |
| 子 agent 默认模型同为 `deepseek-flash`，可在设置中指定                                       | 先与主力模型共用，减少供应商与适配器分叉；用户可在设置里改成其他已配置模型                                                                               |
| 子 agent 默认并发 4、每子 agent 默认 24 轮；二者均可在设置中改                               | 编码场景有效并行通常 3～6 路；轮数高于通用 SDK 的 10，避免探索中途被掐断。token 先不设独立硬预算，靠轮数、结果截断与模型上下文兜底                       |
| 模型决定调度，设置决定天花板；超限排队或强制收束，不走超限审批                               | 并发与轮数是费用和耗时闸门，不宜由模型自报上限。超并发排队、到轮数交回部分结论，比中途打断用户更合适                                                     |
| 代码检索靠主动搜索（grep / glob / read），不建索引                                           | 索引会随 agent 编辑而过期；模型自行换关键词、顺着 import 追踪的效果优于一次性召回；与 Claude Code、Codex CLI、Cline 的做法一致                           |
| 编辑采用「精确字符串替换 + 唯一性校验」                                                      | 目前最稳的编辑方式；让模型输出 diff / patch 的出错率明显更高                                                                                             |
| 项目知识靠规则文件注入                                                                       | `AGENTS.md` 等直接拼进 system prompt，不走检索                                                                                                           |
| 多 agent 只做「主 agent 派发子 agent」                                                       | 子 agent 隔离上下文、可并行、可用便宜模型，是主流编码 agent 的共同做法；角色对话式协作会因各自只看到局部上下文而做出互相矛盾的决定，token 消耗也成倍增加 |
| 组织结构只分「工作区 → 对话」两层，默认工作区是应用管理的普通工作区                          | 编码 agent 的工具必须有根目录做沙箱，工作区是功能前提；所有对话都有工作区，工具、权限、后期检查点无需处理「无工作区」分支                                |
| agent 数据存独立的本机库文件 `agent.db`（应用数据根），不进可同步的 `data/`                  | 工作区根目录是本机路径，换设备即失效；独立库也不受同步换库时关池的影响，同步期间运行中的 agent 不会中断                                                  |
| 子 agent 用同一个 runner 递归实现，不引入框架                                                | 子 agent 只是换一份配置再跑一次循环；流式事件、审批、取消等核心需求都要深度定制，Rust 或 Python 的 agent 框架反而不好控制                                |
| 运行模式分「默认 / 询问 / 计划」；默认下工作区内写文件自动执行                               | 对齐日常编码习惯：多文件改动不宜每次 diff 审批；写操作先靠 git 兜底，审批留给 shell 等更高风险动作；询问只读、计划先出方案再动手                         |
| 计划模式产出计划正文 + 结构化待办；确认后同一会话续跑                                        | 正文写清约束、步骤与暂缓项；待办可勾选、可增补。确认后不另开执行子流程，按待办推进并回写完成状态                                                         |
| 保留整轮撤销，优先级后移；通过对话指示撤销哪一轮                                             | 按单次工具调用撤销过细且容易和后续改动打架；项目工作区日常用 git 即可。应用内撤销面向「脏工作区 / 非 git 目录 / 只撤某一对话轮」，由用户在对话里指定轮次 |
| 工作区保持单可写根；参考其他项目用用户点名的额外只读根                                       | 编码时常要对照旁边另一个仓库。出界只读满足参考需求；写权限仍锁在当前工作区，避免误改、泄密面和回撤范围失控                                               |
| AI 界面用 Ant Design X：`@ant-design/x` + `@ant-design/x-markdown`；不用 `@ant-design/x-sdk` | 与现有 antd 6 / React 19 对齐。模型请求由 Rust 代发，前端只消费 Channel 事件，不走浏览器直连模型的 SDK                                                   |
| 会话列表放进现有应用侧栏；切页继续用 `MenuKey`，切菜单不卸载聊天、不取消任务                 | 桌面应用不必上路由。列表常驻侧栏，避免再开一列。切到工作台或其他会话时，进行中的循环与流式界面都要保住                                                   |

## 3. 总体架构

### 3.1 核心循环

```mermaid
flowchart TD
    A[用户输入] --> B[组装上下文：system prompt + 历史 + 工具定义]
    B --> C[调用模型（流式）]
    C --> D{有工具调用？}
    D -- 否 --> K{有待注入的纠偏消息？}
    D -- 是 --> F[按运行模式做权限检查]
    F --> G[执行工具]
    G --> H[截断结果并追加到历史]
    H --> I{超过轮数上限或已取消？}
    I -- 否 --> K
    K -- 是 --> L[将纠偏消息追加为 User 条目]
    L --> B
    K -- 否 --> E[输出最终答复，结束]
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
      checkpoint.rs      后期：按对话轮次保存检查点，供整轮撤销
      tools/             工具注册表与各工具实现
    workspace.rs         工作区登记、路径规范化与去重、可用性检查、默认工作区
  db/                    本机 agent 库的连接池、migration 与仓储（工作区、会话、条目）
  dto/agent.rs           跨 IPC 的事件与会话 DTO（ts-rs 生成）
  dto/workspace.rs       工作区 DTO
  commands/agent.rs      agent_start / agent_steer / agent_cancel / agent_approve 等，仅转发
  commands/workspace.rs  工作区的登记、移除、重新指定路径，仅转发

src/
  lib/api/agent.ts       类型化 IPC 封装
  lib/api/workspace.ts
  components/session-list/  应用侧栏的「工作区 / 对话」列表；走 lib/api，不引用 features
  features/agent/        聊天页（Ant Design X）：运行模式、消息流、工具调用、审批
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
    pub model: ModelRef,              // 供应商 + 模型名；子 agent 默认 deepseek-flash，可被设置覆盖
    pub max_turns: u32,               // 子 agent 默认 24，可被设置覆盖；主 agent 另定
    pub token_budget: Option<u64>,    // 第一版子 agent 不设独立硬预算，保持 None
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
// 超过最大轮数：结束循环，交回已有内容并标明「已达上限」（子 agent 作为 ToolResult 回传）
```

- **终止条件**：模型不再调用工具、达到 `max_turns`、用户取消、出现不可恢复的错误（鉴权失败、网络中断）。达到轮数上限时交回已有结论并标明「已达上限」，不当成完整结果，也不因此向用户申请加轮数。
- **工具错误不中断循环**：参数解析失败、文件不存在等都作为 `is_error` 结果交回模型，让它自行修正。
- **取消**：用 `tokio_util::sync::CancellationToken` 贯穿模型请求与工具执行；取消时中断 HTTP 流并结束正在运行的进程。取消是硬停，与插话纠偏不同。
- **并行工具调用**：只读工具（含只读子 agent）可并发执行；写文件与 shell 按顺序执行，避免互相干扰。
- 同一会话同时只允许一个顶层循环，运行句柄挂在 `AppState`；子 agent 在该循环内部运行，不单独占用会话。切前端菜单或切到另一条会话不取消循环，见 4.7。
- **插话纠偏**：任务执行中允许用户再发消息。不新开第二个顶层循环，而是把消息投入当前循环的纠偏队列（`agent_steer`）。
  - 当前这一批工具调用（含写文件、shell、子 agent）先跑完，再把队列中的纠偏消息按到达顺序追加为 `User` 条目，下一轮模型调用即可看到。
  - 若正在流式生成且尚未开始执行工具，可中断当前模型流，注入纠偏后再继续。
  - 多条纠偏按顺序注入，不丢弃。
  - 纠偏不自动批准或拒绝挂起中的审批；用户仍须点允许 / 拒绝，或改用取消。
  - 纠偏只进入主 agent 上下文。主 agent 根据新指示决定是否取消仍在运行的子 agent、改待办或调整后续步骤。
  - 计划模式确认前、确认后执行中，都可以纠偏；确认前纠偏用于改计划 / 待办，确认后纠偏用于改执行方向。
  - 模型给出最终答复时若队列里还有纠偏，不结束本轮，注入后再继续。

**必须从第一版就预留的扩展点**（以后再补改动面很大）：

1. `run` 接收 `AgentConfig`，不写死提示词、工具集与模型。
2. 事件从一开始就带 `agent_id` 与 `parent_agent_id`。
3. 工具注册表支持按访问级别或名称取子集。
4. 可写的工作区根目录、以及本会话已附加的只读根，都放在 `ToolContext` 里传入，不做全局配置；可写根以后可指向 worktree。
5. 取消一律用 `CancellationToken`，不用布尔标志，子任务用 `child_token()`。
6. 持久化的条目带 `agent_id`（见 4.6）。
7. runner 从第一版就接收纠偏队列，执行中可注入 `User` 条目，不另起顶层循环。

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
| `undo_round`  | 写       | 后期工具：按对话轮次还原该轮写过的文件；由用户在对话中指示后调用，见 4.4        |

**通用约束**

- **路径沙箱**：写类工具（`edit_file` / `write_file`，以及后期 `undo_round`）解析后必须位于当前工作区可写根之内。只读工具（`read_file` / `list_dir` / `glob` / `grep`）默认同此；若本会话已附加额外只读根，只读工具还可进入这些根。一律处理 `..` 与符号链接逃逸。未附加的区外路径一律拒绝。
- **额外只读根（参考其他项目）**：用户在对话中给出路径，或经目录选择框挑选后，将该目录加入本会话只读根。模型不得自行把未点名的盘符或目录加成只读根。附加根只开放只读工具；要改那个项目，把它登记为工作区并在该工作区开对话，或另走经批准的 shell。附加根须是已存在的目录，且不能是应用数据根本身或其子目录（与登记工作区的限制同类）；磁盘根目录拒绝。会话结束或用户撤销附加后，只读根失效。
- **输出截断**：每个工具结果设字符上限，截断时注明「已截断，可缩小范围重试」。
- **换行符**：Windows 下文件常为 CRLF，而模型给出的文本通常是 LF。`edit_file` 匹配前统一换行符，写回时保留文件原有风格。
- **编码**：非 UTF-8 文件返回可读错误，不静默乱码写回。
- **工具描述**：工具描述的质量对效果的影响往往大于实现本身，需要随评测持续迭代。

### 4.4 运行模式、权限与撤销（`permission.rs` / `checkpoint.rs`）

对话输入区提供三种**运行模式**（会话级，可随时切换），决定本轮可用工具与是否打断用户：

| 模式     | 工具范围                                                                                | 写文件（工作区内）         | shell / 其他高风险 |
| -------- | --------------------------------------------------------------------------------------- | -------------------------- | ------------------ |
| **默认** | 只读 + 写文件 + shell（及后续派发子 agent）                                             | **自动执行**，不逐文件审批 | 需审批             |
| **询问** | 仅只读（`read_file` / `list_dir` / `glob` / `grep`）                                    | 不可用                     | 不可用             |
| **计划** | 先只读梳理，产出**计划正文 + 结构化待办列表**；用户确认后再按**默认**策略执行改动与命令 | 确认计划前不可写           | 确认计划前不可用   |

**计划模式落地**

- **计划正文**：Markdown，写清目标、约束、做法、验收方式，以及明确暂缓 / 不做的项。
- **待办列表**：结构化条目（标题、可选说明、状态：待办 / 进行中 / 完成）。模型生成初稿；用户确认前可改、可增删。执行中随进度回写状态。
- **确认前**：只读工具可用，不写文件、不跑 shell。
- **确认后**：仍在**同一会话**续跑，不另开执行子流程。随后按默认模式的权限执行；计划正文与待办保留在会话中，便于对照。
- 用户可只确认部分待办，未确认的项不执行。
- 确认前或执行中，用户都可插话纠偏（见 4.2）；确认前用于改计划与待办，执行中用于改方向。

补充约定：

- **不默认「每文件 diff 审批」**：编码任务常改多个文件，逐次确认摩擦过大。默认模式下工作区内的 `edit_file` / `write_file` 直接落盘。审批 UI 仍可为 shell（及危险命令）展示完整命令与工作目录；若用户主动收紧策略，也可对单次写操作展示 diff 再批准，但不作为默认路径。工作区外的参考读取走用户点名的额外只读根，不靠模型自行出界。
- **权限记忆按工作区隔离**：后续可加命令白名单、「本会话内始终允许 shell」「在此工作区始终允许 shell」等，存在该工作区的 `settings` 中，不跨工作区生效，也没有全局一键放行。
- **审批挂起**：需审批的工具执行前推送 `ApprovalRequired`，用 `tokio::sync::oneshot` 挂起；前端调用 `agent_approve` 带上决定后唤醒。取消会话时所有挂起的审批视为拒绝。
- **子 agent 的权限**：只能是父 agent 的子集，且不得超过当前运行模式允许的范围；子 agent 的审批请求走同一套机制冒泡到前端，并标明来自哪个 agent。
- **第一版写文件兜底**：项目工作区优先用 git 回撤。默认工作区往往不是 git 仓，改错需自行恢复，直到后期整轮撤销落地。
- **整轮撤销（后期，见 M7）**：保留，但不进入 M3 主路径。粒度是**对话轮次**：用户发送一条消息，到该次 agent 循环结束（含中间多次模型调用与工具执行）。这与 runner 的 `max_turns`（模型调用次数）不是同一概念。
  - 只撤销该轮 agent 写过的文件：已有文件回到该轮开始前，该轮新建的文件删除。对话记录默认保留。
  - **不做**按单次 `edit_file` / `write_file` 撤销。同一文件常被连续改多次，跳着撤中间某一次会得到半旧半新的内容。
  - **主交互是对话指示**：用户说「撤销上一轮」「撤销第 3 轮」「撤销改登录的那一轮」。模型识别轮次后调用 `undo_round`，由 harness 按检查点还原；禁止模型再用 `edit_file` 把内容改回去冒充撤销。轮次对不上或有歧义时先询问用户。
  - 每轮需要稳定标识（会话内递增的轮次号，外加该轮用户消息摘要），便于对话里指认。
  - 若该轮之后文件又被改过（后续轮次或用户手改），还原前检测冲突并提示，避免静默覆盖。
  - `undo_round` 视为写操作：询问 / 计划确认前不可用；默认模式下因用户已明确要求撤销，直接执行。
- **检查点（与整轮撤销同期落地）**：该轮每次写文件前保存原内容（新建文件记为「不存在」），按对话轮次归档。检查点按工作区归属，存放在应用数据根下的 `checkpoints/`（见 4.6），不进可同步的 `data/` 工作区。没有检查点时，`undo_round` 不可用，提示改用 git。

### 4.5 上下文与提示词（`context.rs`）

默认提示词与工具描述先按主力模型 `deepseek-flash` 调优；更换主力模型后需重看工具调用是否稳定。

system prompt 注入：

- 操作系统与 shell（Windows 下为 PowerShell，否则模型会写出 bash 命令）。
- 工作区根路径、本会话已附加的只读根（若有）、当前日期。
- 工作区根目录的 `AGENTS.md`（及按约定引用的规则文件），设长度上限。
- 工具使用准则：先搜索再修改、编辑前必须读过文件、不确定时询问用户。
- （整轮撤销落地后）撤销某轮改动必须调用 `undo_round`，不得用编辑工具把文件改回去；轮次不明确时先问用户。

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
├── checkpoints/             后期：按对话轮次保存写前原内容，按工作区分目录，用于整轮撤销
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
- `agent_sessions`：`id`、`workspace_id`（非空）、`title`、`provider_id`、`model`、`pinned`、`archived`、`created_at`、`updated_at`；计划模式还保存当前计划正文与待办列表（可进 `settings` 同类 JSON 字段，或独立列，落地时再定表结构）。
- `agent_items`：`id`、`session_id`、`agent_id`、`parent_agent_id`、`seq`、`kind`、`payload`（JSON）、`created_at`。

条目按 `seq` 追加写入，恢复会话时按序重建；DB 实体经 `dto` 映射后再跨 IPC 返回。

主 agent 的 `agent_id` 固定为 `main`；子 agent 用派发它的 `spawn_agent` 调用 id 作为 `agent_id`，这样恢复会话时能把子 agent 的过程挂回对应的工具调用卡片。重建主 agent 的模型上下文时只取 `agent_id = main` 的条目，子 agent 的中间过程不进入主上下文。

### 4.7 IPC 与前端

**命令**（`commands/agent.rs`，只做接收与转发）

- `agent_start(session_id, input, channel)`：启动一轮循环，事件经 `tauri::ipc::Channel` 推送。会话已有循环在跑时拒绝再次 `agent_start`。
- `agent_steer(session_id, input)`：执行中插话纠偏，写入当前循环的纠偏队列。
- `agent_cancel(session_id)`
- `agent_approve(session_id, call_id, decision)`
- `agent_create_session(workspace_id)` / `agent_list_sessions` / `agent_get_session` / `agent_update_session(...)`（重命名、置顶、归档）
- `workspace_list` / `workspace_add(root_path)` / `workspace_remove(id)` / `workspace_relocate(id, root_path)`：`commands/workspace.rs`，添加时经系统目录选择框选取文件夹

**事件 DTO**（`dto/agent.rs`，ts-rs 生成到 `src/lib/api/bindings/`）

`TextDelta`、`ReasoningDelta`、`ToolStarted`、`ApprovalRequired`、`ToolFinished`、`Usage`、`TurnFinished`、`Error`，以及子 agent 的 `AgentSpawned`、`AgentFinished`。

每个事件都带 `agent_id` 与 `parent_agent_id`。

**前端**

界面组件用 Ant Design X，不自绘一套对话壳：

| 用途                | 组件                                                                       |
| ------------------- | -------------------------------------------------------------------------- |
| 会话列表            | `Conversations`                                                            |
| 消息流              | `Bubble.List`；纠偏用 `Bubble.System` 标明「执行中插入」                   |
| 正文                | `@ant-design/x-markdown` 的 `XMarkdown`，代码块用 `CodeHighlighter`        |
| 推理                | `Think`（可折叠）                                                          |
| 工具调用 / 子 agent | `ThoughtChain`（可折叠；子 agent 嵌在对应 `spawn_agent` 节点下）           |
| 输入                | `Sender`                                                                   |
| 空会话              | `Welcome` + `Prompts`                                                      |
| 主题                | 现有 `ThemedConfigProvider` 换成 `XProvider`，合并 antd 与 X 的中文 locale |

不用 `@ant-design/x-sdk`（`useXChat`、DeepSeek Provider 等）：那是前端直连模型，与「请求由 Rust 代发、事件走 Channel」冲突。`@ant-design/x-card` 第一版不用。运行模式切换、计划正文与待办、shell 审批、写后 diff 摘要、额外只读根，X 没有对等组件，继续用 antd 拼。

**布局与切页**

- 沿用现有 `MenuKey` → 页面映射，不引入路由库。点会话只改 React 状态，右侧换成该会话，没有 URL 跳转。
- 会话列表是应用外壳的一部分，落在 `components/session-list/`，不放进 `features/agent/`。`features` 只放功能页；列表常驻侧栏，工作台也能看到、点选，属于跨页复用。它走 `lib/api`，不引用 `features`。
- 列表画进现有应用侧栏（宽 232px，不加宽），不在聊天页再开一列。`AppLayout` 只收插槽，不内置列表实现：由组合根 `App.tsx` 传入，画在菜单与设置之间。
- 侧栏菜单按内容收缩；「示例条目」是骨架占位，agent 落地后删除。
- 点会话后右侧是聊天，页头用会话名，「工作台」取消选中。
- **切菜单不卸载聊天、不中断任务**（含切到工作台、切到另一条会话）：
  - 循环、工具、取消都在 Rust `AppState`。切页不调用 `agent_cancel`。只有用户点取消、归档正在跑的会话、或退出应用时的收尾才停。
  - 会话运行时（当前会话、Channel 订阅、进行中状态）挂在 `App` 层并保持挂载。聊天页仍放 `features/agent/`，由 `App` 保持挂载；工作台显示时把聊天藏起来，不要卸掉。现在按 `MenuKey` 只渲染当前页，切走会卸载，落地时要改掉。
  - 侧栏给正在跑的会话标进行中。回到该会话时接着显示后续输出。
  - 每条会话仍最多一个顶层循环。切到另一条会话不取消上一条。

**会话列表**（`components/session-list/`）

```
工作台

工作区                    🔍
  zero-one                 ⋯
    修同步预览
  other-app                ⋯
    ...

对话
  新对话
  解释这段代码

设置
```

- **工作区**：项目工作区按文件夹分组，组内会话按置顶与最近更新时间排序。分类标题可自定义：右侧放搜索（232px 里用图标，点开再展开输入），匹配工作区名与会话标题；「对话」分类下的标题一并纳入。分类标题下拉可「添加工作区」。各工作区标题右侧下拉：新建对话、重新指定路径、移除（默认工作区不出现在此分类，也没有移除 / 重新指定路径）。不可用的工作区置灰。
- **对话**：默认工作区里的会话直接列在该分类下，不再套一层同名工作区。放在「工作区」下面。分类标题右侧可新建对话。
- 单条会话 `⋯` 菜单：重命名、置顶、归档。归档后从当前列表拿掉，数据保留；第一版不做硬删除。归档正在跑的会话时先取消循环。

**聊天页**（`features/agent/`）

- 输入区可切换运行模式（默认 / 询问 / 计划），见 4.4。计划模式展示计划正文与待办列表，确认前可改待办；确认后同一会话进入执行，并回写待办状态。
- 任务执行中输入区仍可发送：走纠偏，不新开一轮；另提供取消。`Sender` 默认 `loading` 会把发送换成停止，执行中须同时保留发送与取消。纠偏消息出现在消息流中，标明为执行中插入。
- 支持为本会话附加 / 移除额外只读根（对话给出路径，或目录选择框），界面标明当前可写根与只读参考目录。
- 消息流渲染：正文、可折叠的推理内容、工具调用卡片（参数、结果、耗时）；默认模式下写文件卡片可展示已应用的 diff 摘要，便于复查，而不是执行前强制审批。整轮撤销不做成每张工具卡片上的按钮，由用户在对话中指示撤销哪一轮。
- shell 等需审批动作展示完整命令与工作目录。
- 子 agent 的过程按 `agent_id` 折叠展示在对应的 `spawn_agent` 卡片下，默认只显示任务说明、状态与最终结论。
- 设置中可指定子 agent 所用模型，默认 `deepseek-flash`，选项来自已配置的供应商模型。
- 设置中可改子 agent 并发上限（默认 4）与每子 agent 轮数（默认 24）；改动对之后新派发的子 agent 生效，不打断已在运行的任务。
- 错误一律经 `App.useApp()` 的 `message` 提示，按 `IpcError.code` 分支处理。

### 4.8 子 agent（`services/agent/subagent.rs`）

**定位**：主 agent 通过 `spawn_agent` 工具派发子任务。子 agent 有独立的对话历史，跑完循环后只把最终结论作为工具结果交回。价值在于三点：大量搜索的中间结果不撑爆主上下文；互不依赖的调查可以并行；模型可与主 agent 分开配置（默认均为 `deepseek-flash`，设置中可改）。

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
   - 修改代码（子 agent 只有只读工具）

   子 agent 看不到当前对话，task 必须自包含：写明目标、已知线索、需要返回的内容与格式。
   ```

2. **子 agent 类型说明**：每种类型配一段用途描述，由模型按描述挑选。
3. **system prompt 准则**：如「面对陌生代码库的开放性问题，先派子 agent 搜索，再基于结论行动」。
4. **硬性约束**（在代码中强制，不依赖模型自觉）：
   - 嵌套深度一层：子 agent 的 `can_spawn` 为 false，看不到 `spawn_agent`。
   - 并发上限默认 **4**，每个子 agent 轮数默认 **24**；二者均可在设置中修改。建议范围：并发 1～6，轮数 8～48。超出当前上限时，多出的派发排队等待空位；子 agent 达到轮数上限则强制结束，并交回已有结论与「已达上限」说明。主 agent 看不到子 agent 内部过程，只能根据该标记判断结论可能不完整，再决定是否另派更窄的新任务或自行继续；不能给已结束的子 agent 自动加轮数。
   - token 第一版不设独立硬预算，靠轮数上限、工具结果截断与模型上下文窗口兜底。
   - 工具集只能是父 agent 的子集，第一版子 agent 只有只读工具。
   - 子 agent 继承父会话的 `ToolContext`：可写根与已附加的只读根相同，不能自行扩大出界范围。

此外还有两种触发来源，不经主 agent 判断：

- **用户显式指定**：用户在输入中要求派发，或前端提供入口；仍由模型执行，只是用户替它做了决定。
- **harness 按规则调用**：在固定时机直接调用辅助模型，如上下文压缩时的总结、（后期）每轮改完代码后的只读审查。这些属于流程的一部分，复用同一个 runner 与 `AgentConfig`。

**子 agent 类型**

| 类型      | 工具                                                     | 模型                              | 阶段 |
| --------- | -------------------------------------------------------- | --------------------------------- | ---- |
| `explore` | `read_file` / `list_dir` / `glob` / `grep`               | 默认 `deepseek-flash`，设置中可改 | M6   |
| `verify`  | 只读工具 + `run_shell`（仍需审批），用于跑测试并总结日志 | 默认 `deepseek-flash`，设置中可改 | M7   |
| `review`  | 只读工具，审查本轮 diff                                  | 默认 `deepseek-flash`，设置中可改 | M7   |

子 agent 模型在设置中指定，选项来自已配置的供应商模型列表；未改时三类都用 `deepseek-flash`。

**写冲突**：同一目录同一时刻只允许一个 agent 写。第一版子 agent 一律只读；若以后支持写类子 agent，要么串行执行，要么各自用 `git worktree` 建独立目录作为 `ToolContext` 的工作区根目录，由用户挑选或合并结果，harness 不自动合并。

**可观测性**：记录每次派发的任务说明、类型、轮数、token 用量、耗时与是否被取消。常见问题有两类：派发过度（一次 grep 能解决也派子 agent）与任务说明不完整（子 agent 缺少关键线索而搜偏），基本都通过修改工具描述改善；更换主力模型后需重新观察。

### 4.9 工作区与对话（`services/workspace.rs`）

**两层结构**：工作区 → 对话。数据上不另建分类表。侧栏展示分成「工作区」（项目工作区及其会话）和「对话」（默认工作区里的会话），见 4.7。

**工作区**是一个登记过的项目文件夹，承载该项目范围内的一切：

- 工具可写根目录，即写操作的沙箱边界（`ToolContext` 的工作区根目录由此而来）。只读工具默认同此边界；本会话附加的额外只读根只扩大读范围。
- 项目规则：根目录下的 `AGENTS.md`。
- 权限记忆（见 4.4）；后期还有按对话轮次归档的检查点。
- （后期）项目级默认模型。

一个工作区只对应一个可写根目录，不做多根可写工作区。参考其他项目不把对方登记进当前工作区，而是由用户为本会话附加额外只读根（见 4.3）。

**默认工作区**：应用首次启动时自动创建，根目录为应用数据根下的 `workspaces/default/`，用于不属于任何项目的需求（写临时脚本、解释代码片段等）。它在数据上与普通工作区完全一致，只是 `kind = default`、由应用管理、不可移除、不可重新指定路径。因此所有对话都必然属于某个工作区。侧栏不展示该工作区本身，只把它的会话列在「对话」分类下，见 4.7。

**登记与去重**：`root_path` 规范化后再比较与存储：转为绝对路径、解析符号链接、统一分隔符；Windows 下不区分大小写并统一盘符大小写。同一文件夹不能登记两次。登记时还需校验：路径存在且是目录；不能是应用数据根本身或其子目录（默认工作区除外）。

**可用性**：打开工作区或启动 agent 前检查根目录是否存在。文件夹被移动或删除时标记为不可用：历史对话可查看，不能继续运行 agent，前端提示「重新指定路径」（`workspace_relocate`）。重新指定后对话与权限记忆保留。

**移除**：移除工作区只删除登记、对话与（若已有）检查点，不触碰项目文件夹本身；需 Popconfirm 二次确认。

**对话管理**：第一版提供新建、重命名、搜索（按标题）、置顶、归档；对话标题可在首轮结束后由模型生成。文件夹与标签等对话数量多到确实难找时再考虑。

**与 worktree 的关系**：子 agent 并行用的 worktree（M7）是某个工作区下的临时子目录，属于该工作区，不登记为新工作区，也不出现在侧栏。

**跨设备同步**：第一版不做。以后如需同步，按「工作区名称 + 在新设备上重新指定路径」映射，而不是同步路径本身。

## 5. 测试策略

- **模型层**：用 `wiremock` 返回预先写好的 SSE 响应，覆盖文本增量、分片 tool call 拼接、多个 tool call、推理内容、上游错误状态。
- **agent 循环**：用 wiremock 编排多轮响应（第一轮返回 tool call，第二轮返回最终答复），断言工具被执行、结果被回传、事件顺序正确；覆盖取消、轮数上限、工具报错不中断、执行中纠偏在当前工具批次结束后注入且不新开顶层循环。
- **工具**：用 `tempfile` 建临时工作区，覆盖路径逃逸拒绝、CRLF 文件替换、匹配不唯一、输出截断、超时。额外只读根落地后，再覆盖：未附加的区外路径只读也拒绝；附加后只读工具可进入、写类工具仍拒绝；模型未获用户点名不得自行附加。
- **整轮撤销**（后期）：覆盖按对话轮次还原、新建文件删除、后续改动冲突提示；撤销只经 `undo_round` 执行。
- **子 agent**：用 wiremock 按请求内容区分主 agent 与子 agent 的响应，覆盖同一轮多个派发的结果顺序、并发上限、父任务取消连带子任务、子 agent 看不到 `spawn_agent`、预算耗尽时强制结束、事件与条目带正确的 `agent_id`。
- **工作区**：用 `tempfile` 覆盖路径规范化与去重（含 Windows 大小写与分隔符差异）、拒绝不存在的路径与应用数据根内的路径、默认工作区自动创建且不可移除、目录删除后标记不可用、重新指定路径后对话保留。
- 按项目约定，测试不使用真实 API Key，不发起真实模型请求，不读写系统凭据库中的真实条目。
- **切页保活**：切到工作台或其他会话后，进行中的循环仍在；回到该会话能继续看到后续输出。不因切页调用 `agent_cancel`。

## 6. 里程碑

| 阶段 | 内容                                                                                                                                                                                                          | 完成标志                                  |
| ---- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ----------------------------------------- |
| M1   | 条目模型、Chat Completions 流式适配器、独立 HTTP 客户端、Ant Design X 聊天页（无工具）；默认模型 `deepseek-flash`；预留纠偏队列；`MenuKey` 切页且切到工作台不卸载聊天、不取消任务                             | 能与 `deepseek-flash` 流式对话并可取消    |
| M2   | 工作区登记（含默认工作区）、`read_file` / `list_dir` / `glob` / `grep` 与 agent 循环、事件推送、执行中插话纠偏                                                                                                | 能回答关于代码库的问题                    |
| M3   | `edit_file` / `write_file`、运行模式（默认写自动 / 询问 / 计划：正文 + 待办，确认后同会话执行）、写后 diff 摘要                                                                                               | 能按要求修改代码                          |
| M4   | `run_shell`：审批、超时、进程树终止、输出截断                                                                                                                                                                 | 能执行测试、构建等命令验证改动            |
| M5   | 本机 agent 库与会话持久化、应用侧栏「工作区 / 对话」列表（重命名、搜索、置顶、归档）、`AGENTS.md` 注入、token 用量统计                                                                                        | 可按工作区浏览并恢复历史会话              |
| M6   | 子 agent：`spawn_agent`、`explore` 类型、并发默认 4 / 每子 agent 默认 24 轮（设置中可改）、前端折叠展示；子 agent 默认模型 `deepseek-flash`，设置中可改                                                       | 主 agent 能并行派发搜索子任务并使用其结论 |
| M7   | 按需增强：额外只读根（参考工作区外项目）、整轮撤销（检查点 + `undo_round`，对话指示轮次）、符号大纲工具（tree-sitter）、上下文压缩、`verify` / `review` 子 agent、worktree 并行、Responses / Anthropic 适配器 | 按实际使用中的短板逐项推进                |

M2 完成即可看到明显效果，M3、M4 完成后是一个可用的编码 agent；改错回撤在整轮撤销落地前依赖 git。M1、M2 实现 runner 时就要落实 4.2 的扩展点，M6 才能只是新增一个工具的工作量。

## 7. 平台差异

以下能力实现时需要按平台处理，行为不一致的部分落地后写入 `docs/应用平台差异说明.md`，并在功能入口说明：

- `run_shell`：Windows 用 PowerShell，macOS / Linux 用用户默认 shell 或 `sh`。
- 进程树终止：Windows 用 Job Object，macOS / Linux 用进程组。
- worktree 并行（M7）：依赖本机安装 git，检测不到时给出可读提示。

## 8. 待定问题

当前无待定项。计划模式已定为「计划正文 + 结构化待办，确认后同一会话续跑」，见 4.4。AI 界面用 Ant Design X；会话列表落在 `components/session-list/` 并放进现有应用侧栏，分类为「工作区 / 对话」；聊天页在 `features/agent/`；切页用 `MenuKey` 且不卸载聊天，见 4.7。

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
