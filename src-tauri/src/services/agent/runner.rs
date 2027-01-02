//! 可重入 agent 循环：主 agent 与后续子 agent 走同一入口，差异全部由参数传入。

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use futures_util::future::join_all;
use futures_util::FutureExt;
use futures_util::StreamExt;
use serde_json::Value;
use tokio_util::sync::CancellationToken;

use super::config::AgentConfig;
use super::context::{
    build_current_mode, build_environment_context, build_plan_context, build_plan_update_notice,
    build_workspace_context, ENVIRONMENT_CONTEXT_PREFIX, PLAN_CONTEXT_PREFIX,
    WORKSPACE_CONTEXT_PREFIX,
};
use super::events::EventSink;
use super::interaction::InteractionBroker;
use super::outside::OutsideAccess;
use super::paths::AgentPaths;
use super::permission::{self, Decision, RunState};
use super::persist::{self, StoredItem};
use super::plan;
use super::request_log::ModelRequestLog;
pub use super::steer::{SteerEntry, SteerQueue, SteerSource};
use super::tool_journal::ToolJournalEntry;
use super::tools::{PlanContext, PlanTurnState, ReadState, ToolContext, ToolOutput, ToolSet};
use crate::dto::agent::{AgentUsageDto, OccupancyDto, PlanStatus, RunMode, ToolResultMetaDto};
use crate::error::AppError;
use crate::services::llm::{Item, ModelAdapter, ModelRequest, StopReason, StreamEvent};

/// 运行中条目变更后回调，供会话把当前历史落库
pub type HistorySink = Arc<
    dyn Fn(Vec<Item>, Vec<StoredItem>, Vec<u32>) -> futures_util::future::BoxFuture<'static, ()>
        + Send
        + Sync,
>;

/// 模型请求带回用量后的回调；落库后返回与查询接口相同的快照
pub type UsageSink = Arc<
    dyn Fn(
            u64,
            u64,
            Option<u64>,
            Option<u64>,
            OccupancyDto,
        ) -> futures_util::future::BoxFuture<'static, AgentUsageDto>
        + Send
        + Sync,
>;

/// 循环运行时需要的共享资源：工作区根目录、生成阶段标记与生成中断通知
#[derive(Clone)]
pub struct RunContext {
    pub workspace_root: PathBuf,
    pub workspace_id: String,
    pub paths: Arc<AgentPaths>,
    pub outside: Arc<OutsideAccess>,
    pub interaction: Arc<InteractionBroker>,
    pub read_state: Arc<ReadState>,
    pub current_plan: Option<PlanContext>,
    pub plan_turn: Arc<PlanTurnState>,
    /// 工具开始执行前收到插话时，用来中断当前模型请求
    pub generation_interrupt: Arc<tokio::sync::Notify>,
    generating: Arc<AtomicBool>,
    /// 当前生成结束后还能再发起模型请求时，插话才允许打断本轮生成
    steer_interruptible: Arc<AtomicBool>,
    /// 每次模型请求带回用量后回调，供会话落库
    pub on_usage: Option<UsageSink>,
    /// 本轮轮次，写入新增条目
    pub persist_turn: u32,
    /// 进入循环前与 items 对齐的落库标记
    pub initial_flags: Option<Vec<StoredItem>>,
    /// 进入循环前与 items 对齐的轮次
    pub initial_turns: Option<Vec<u32>>,
    /// 条目增删后通知会话落库
    pub on_items: Option<HistorySink>,
    /// 插话被丢弃后通知会话作废对应标题
    pub on_steer_discarded: Option<SteerDiscardSink>,
}

/// 插话丢弃后的回调；会话据此作废尚未写入的标题
pub type SteerDiscardSink =
    Arc<dyn Fn(Vec<String>) -> futures_util::future::BoxFuture<'static, ()> + Send + Sync>;

impl RunContext {
    pub fn new(workspace_root: PathBuf) -> Self {
        Self::with_read_state(workspace_root, Arc::new(ReadState::new()))
    }

    pub fn with_read_state(workspace_root: PathBuf, read_state: Arc<ReadState>) -> Self {
        Self {
            workspace_root,
            workspace_id: String::new(),
            paths: Arc::new(AgentPaths::isolated()),
            outside: Arc::new(OutsideAccess::new()),
            interaction: Arc::new(InteractionBroker::new()),
            read_state,
            current_plan: None,
            plan_turn: Arc::new(PlanTurnState::default()),
            generation_interrupt: Arc::new(tokio::sync::Notify::new()),
            generating: Arc::new(AtomicBool::new(false)),
            steer_interruptible: Arc::new(AtomicBool::new(false)),
            on_usage: None,
            persist_turn: 1,
            initial_flags: None,
            initial_turns: None,
            on_items: None,
            on_steer_discarded: None,
        }
    }

    pub fn with_on_usage(mut self, on_usage: UsageSink) -> Self {
        self.on_usage = Some(on_usage);
        self
    }

    pub fn with_history_persist(
        mut self,
        persist_turn: u32,
        flags: Vec<StoredItem>,
        turns: Vec<u32>,
        on_items: HistorySink,
    ) -> Self {
        self.persist_turn = persist_turn;
        self.initial_flags = Some(flags);
        self.initial_turns = Some(turns);
        self.on_items = Some(on_items);
        self
    }

    pub fn with_on_steer_discarded(mut self, on_steer_discarded: SteerDiscardSink) -> Self {
        self.on_steer_discarded = Some(on_steer_discarded);
        self
    }

    pub fn with_workspace(mut self, id: String) -> Self {
        self.workspace_id = id;
        self
    }

    pub fn with_paths(mut self, paths: Arc<AgentPaths>) -> Self {
        self.paths = paths;
        self
    }

    pub fn with_outside(mut self, outside: Arc<OutsideAccess>) -> Self {
        self.outside = outside;
        self
    }

    pub fn with_interaction(mut self, interaction: Arc<InteractionBroker>) -> Self {
        self.interaction = interaction;
        self
    }

    pub fn with_plan(mut self, plan: Option<PlanContext>) -> Self {
        self.current_plan = plan;
        self
    }

    pub fn with_plan_turn(mut self, plan_turn: Arc<PlanTurnState>) -> Self {
        self.plan_turn = plan_turn;
        self
    }

    /// 当前是否处于可被插话打断的生成阶段（含请求已发出、工具尚未开始）
    pub fn is_generating(&self) -> bool {
        self.generating.load(Ordering::SeqCst)
    }

    /// 生成中且本轮之后还能继续时，插话才中断当前模型请求
    pub fn allows_steer_interrupt(&self) -> bool {
        self.is_generating() && self.steer_interruptible.load(Ordering::SeqCst)
    }

    fn set_generating(&self, value: bool) {
        self.generating.store(value, Ordering::SeqCst);
    }

    fn set_steer_interruptible(&self, value: bool) {
        self.steer_interruptible.store(value, Ordering::SeqCst);
    }
}

/// 清掉上一阶段残留的中断通知，避免下一次生成被立刻掐掉
fn clear_generation_interrupt(notify: &tokio::sync::Notify) {
    let _ = notify.notified().now_or_never();
}

/// 队列里还有未写入当前请求的插话时，才接受这次生成中断
async fn pending_steer_interrupt(steer: &SteerQueue, cancel: &CancellationToken) -> bool {
    !cancel.is_cancelled() && !steer.lock().await.is_empty()
}

/// 一轮 run 的结果，含更新后的内部条目
#[derive(Debug, Clone)]
pub struct RunOutcome {
    pub items: Vec<Item>,
    pub flags: Vec<StoredItem>,
    pub turns: Vec<u32>,
    pub cancelled: bool,
    pub hit_max_turns: bool,
}

/// 循环失败时仍带回已写入的条目，便于会话保留半截回复
#[derive(Debug)]
pub struct RunFailure {
    pub error: AppError,
    pub items: Vec<Item>,
    pub flags: Vec<StoredItem>,
    pub turns: Vec<u32>,
}

/// 可重入循环。调用方负责把用户输入追加为 User 条目。
pub async fn run(
    config: AgentConfig,
    mut items: Vec<Item>,
    adapter: Arc<dyn ModelAdapter>,
    cancel: CancellationToken,
    events: EventSink,
    steer: SteerQueue,
    runtime: RunContext,
) -> Result<RunOutcome, Box<RunFailure>> {
    steer.lock().await.open();
    let mut flags = aligned_flags(&items, runtime.initial_flags.clone());
    let mut turns = aligned_turns(&items, runtime.initial_turns.clone());
    let agents_md = persist::load_agents_md(&runtime.workspace_root, &runtime.paths);
    let system_prompt =
        persist::system_prompt_with_agents(&config.system_prompt, agents_md.as_deref());
    ensure_base_system_prompt(&mut items, &mut flags, &mut turns, &system_prompt);
    publish_history(&runtime, &items, &flags, &turns).await;

    let tool_context = ToolContext {
        workspace_root: runtime.workspace_root.clone(),
        extra_read_roots: Vec::new(),
        cancel: cancel.clone(),
        mode: config.mode,
        current_plan: runtime.current_plan.clone(),
        read_state: runtime.read_state.clone(),
        plan_turn: runtime.plan_turn.clone(),
        events: Some(events.clone()),
        call_id: String::new(),
        paths: runtime.paths.clone(),
        outside: runtime.outside.clone(),
        interaction: runtime.interaction.clone(),
        steer: Some(steer.clone()),
        workspace_id: runtime.workspace_id.clone(),
    };
    let mut hit_max_turns = false;
    let mut cancelled = false;
    let mut turn = 0u32;
    let mut first_model_request = true;

    'turns: loop {
        if cancel.is_cancelled() {
            cancelled = true;
            break;
        }
        if turn >= config.max_turns {
            hit_max_turns = true;
            break;
        }
        turn += 1;
        // 先进入可被插话打断的生成阶段，再把已入队插话写入本次请求
        clear_generation_interrupt(&runtime.generation_interrupt);
        runtime.set_steer_interruptible(turn < config.max_turns);
        runtime.set_generating(true);
        if cancel.is_cancelled() {
            runtime.set_generating(false);
            runtime.set_steer_interruptible(false);
            cancelled = true;
            break;
        }
        let pending = steer.lock().await.drain();
        if cancel.is_cancelled() {
            runtime.set_generating(false);
            runtime.set_steer_interruptible(false);
            if !pending.is_empty() {
                notify_steer_discarded(
                    &runtime,
                    &events,
                    pending.into_iter().map(|entry| entry.id).collect(),
                )
                .await;
            }
            cancelled = true;
            break;
        }
        if !pending.is_empty() {
            push_steer(
                &mut items,
                &mut flags,
                &mut turns,
                runtime.persist_turn,
                pending,
                &events,
            );
        }
        let turn_state = prepare_turn_context(
            &mut items,
            &mut flags,
            &mut turns,
            runtime.persist_turn,
            &config,
            &tool_context,
            first_model_request,
        )
        .await;
        publish_history(&runtime, &items, &flags, &turns).await;
        first_model_request = false;
        let tool_set = turn_tool_set(&config, turn_state);
        let definitions = tool_set.definitions();

        let request = ModelRequest {
            items: items.clone(),
            tools: definitions.clone(),
            model: config.model.clone(),
            reasoning_enabled: config.reasoning_enabled,
            reasoning_effort: config.reasoning_effort.clone(),
            max_output_tokens: config.max_output_tokens,
        };
        let generation = cancel.child_token();
        let mut assistant_text = String::new();
        let mut reasoning_text = String::new();
        let mut tool_calls = Vec::new();
        let mut stop_reason = StopReason::Stop;
        let mut interrupted = false;
        let mut times = StreamTimes::default();

        let mut request_log = ModelRequestLog::start(&events, turn, &config.model);
        let stream_fut = adapter.stream(request, generation.clone());
        tokio::pin!(stream_fut);
        let stream_started = loop {
            tokio::select! {
                biased;
                _ = cancel.cancelled() => {
                    runtime.set_generating(false);
                    runtime.set_steer_interruptible(false);
                    request_log.stopped("用户取消");
                    cancelled = true;
                    break 'turns;
                }
                // 先接住已经返回的流，避免与中断同时就绪时丢掉整段响应
                result = &mut stream_fut => break Some(result),
                _ = runtime.generation_interrupt.notified(), if runtime.allows_steer_interrupt() => {
                    if pending_steer_interrupt(&steer, &cancel).await {
                        interrupted = true;
                        generation.cancel();
                        break None;
                    }
                }
            }
        };

        if let Some(result) = stream_started {
            let mut stream = match result {
                Ok(stream) => stream,
                Err(error) => {
                    request_log.failed(&error);
                    runtime.set_generating(false);
                    runtime.set_steer_interruptible(false);
                    discard_steer(&steer, &events, &runtime).await;
                    return Err(Box::new(RunFailure {
                        error,
                        items,
                        flags,
                        turns,
                    }));
                }
            };

            loop {
                // 已取出的增量先收下；中断放到流暂时读不到数据之后，避免同时就绪时丢内容
                let next = if cancel.is_cancelled() {
                    None
                } else {
                    match stream.next().now_or_never() {
                        Some(event) => event,
                        None => {
                            if runtime.allows_steer_interrupt()
                                && runtime
                                    .generation_interrupt
                                    .notified()
                                    .now_or_never()
                                    .is_some()
                            {
                                if pending_steer_interrupt(&steer, &cancel).await {
                                    interrupted = true;
                                    generation.cancel();
                                    None
                                } else {
                                    continue;
                                }
                            } else {
                                tokio::select! {
                                    biased;
                                    _ = cancel.cancelled() => None,
                                    event = stream.next() => event,
                                    _ = runtime.generation_interrupt.notified(), if runtime.allows_steer_interrupt() => {
                                        if pending_steer_interrupt(&steer, &cancel).await {
                                            interrupted = true;
                                            generation.cancel();
                                            None
                                        } else {
                                            continue;
                                        }
                                    }
                                }
                            }
                        }
                    }
                };
                let Some(event) = next else {
                    break;
                };
                if matches!(
                    event,
                    Ok(StreamEvent::TextDelta(_)
                        | StreamEvent::ReasoningDelta(_)
                        | StreamEvent::ToolCall { .. })
                ) {
                    request_log.output();
                }
                match event {
                    Ok(StreamEvent::TextDelta(text)) => {
                        times.note_text();
                        assistant_text.push_str(&text);
                        events.text_delta(text);
                    }
                    Ok(StreamEvent::ReasoningDelta(text)) => {
                        times.note_reasoning();
                        reasoning_text.push_str(&text);
                        events.reasoning_delta(text);
                    }
                    Ok(StreamEvent::ToolCall {
                        id,
                        name,
                        arguments,
                    }) => {
                        tool_calls.push(Item::ToolCall {
                            id,
                            name,
                            arguments,
                        });
                    }
                    Ok(StreamEvent::Usage {
                        input_tokens,
                        output_tokens,
                        cache_hit_tokens,
                        cache_miss_tokens,
                    }) => {
                        let occupancy = crate::services::agent::persist::estimate_occupancy(
                            &system_prompt,
                            &definitions,
                            &items,
                            input_tokens,
                        );
                        let usage = if let Some(on_usage) = &runtime.on_usage {
                            on_usage(
                                input_tokens,
                                output_tokens,
                                cache_hit_tokens,
                                cache_miss_tokens,
                                occupancy,
                            )
                            .await
                        } else {
                            AgentUsageDto {
                                input_tokens: Some(input_tokens),
                                context_window: None,
                                occupancy: Some(occupancy),
                                totals: crate::dto::agent::UsageTotalsDto {
                                    input_tokens,
                                    output_tokens,
                                    cache_hit_tokens,
                                    cache_miss_tokens,
                                },
                            }
                        };
                        events.usage(usage);
                    }
                    Ok(StreamEvent::Done {
                        stop_reason: reason,
                    }) => {
                        stop_reason = reason;
                        break;
                    }
                    Err(error) => {
                        request_log.failed(&error);
                        runtime.set_generating(false);
                        runtime.set_steer_interruptible(false);
                        times.close();
                        let stamped_reasoning = !reasoning_text.is_empty();
                        let stamped_text = !assistant_text.is_empty();
                        append_assistant_turn(
                            &mut items,
                            &mut flags,
                            &mut turns,
                            runtime.persist_turn,
                            reasoning_text,
                            assistant_text,
                            tool_calls.clone(),
                        );
                        stamp_stream_times(
                            &items,
                            &mut flags,
                            times,
                            stamped_reasoning,
                            stamped_text,
                        );
                        pair_tool_results(
                            &mut items,
                            &mut flags,
                            &mut turns,
                            runtime.persist_turn,
                            &tool_calls,
                            "本轮已中断，未执行该工具",
                            false,
                        );
                        publish_history(&runtime, &items, &flags, &turns).await;
                        discard_steer(&steer, &events, &runtime).await;
                        return Err(Box::new(RunFailure {
                            error,
                            items,
                            flags,
                            turns,
                        }));
                    }
                }
            }
        }
        // 流已结束但工具尚未开始：生成标记保持到确认执行本批工具，期间插话仍按生成中处理
        if cancel.is_cancelled() {
            interrupted = false;
            stop_reason = StopReason::Cancelled;
        }

        times.close();
        let stamped_reasoning = !reasoning_text.is_empty();
        let stamped_text = !assistant_text.is_empty();
        append_assistant_turn(
            &mut items,
            &mut flags,
            &mut turns,
            runtime.persist_turn,
            reasoning_text,
            assistant_text,
            tool_calls.clone(),
        );
        stamp_stream_times(&items, &mut flags, times, stamped_reasoning, stamped_text);
        publish_history(&runtime, &items, &flags, &turns).await;

        if cancel.is_cancelled() || (stop_reason == StopReason::Cancelled && !interrupted) {
            request_log.stopped(if cancel.is_cancelled() {
                "用户取消"
            } else {
                "上游中断"
            });
            runtime.set_generating(false);
            runtime.set_steer_interruptible(false);
            pair_tool_results(
                &mut items,
                &mut flags,
                &mut turns,
                runtime.persist_turn,
                &tool_calls,
                "本轮已中断，未执行该工具",
                false,
            );
            publish_history(&runtime, &items, &flags, &turns).await;
            cancelled = true;
            break;
        }

        if interrupted {
            request_log.stopped("插话打断");
            runtime.set_generating(false);
            runtime.set_steer_interruptible(false);
            // 中断前的思考与正文保留；尚未执行的工具调用补齐结果，再注入插话发起新请求
            if inject_steer_after_interrupt(
                HistoryMut {
                    items: &mut items,
                    flags: &mut flags,
                    turns: &mut turns,
                    persist_turn: runtime.persist_turn,
                },
                &tool_calls,
                &steer,
                &events,
                &runtime,
                turn < config.max_turns,
                &cancel,
            )
            .await
            {
                publish_history(&runtime, &items, &flags, &turns).await;
                continue;
            }
            publish_history(&runtime, &items, &flags, &turns).await;
            if cancel.is_cancelled() {
                cancelled = true;
                break;
            }
            hit_max_turns = true;
            break;
        }

        if let Some(error) = incomplete_stop_error(stop_reason) {
            request_log.failed(&error);
            runtime.set_generating(false);
            runtime.set_steer_interruptible(false);
            pair_tool_results(
                &mut items,
                &mut flags,
                &mut turns,
                runtime.persist_turn,
                &tool_calls,
                "本轮已中断，未执行该工具",
                false,
            );
            publish_history(&runtime, &items, &flags, &turns).await;
            discard_steer(&steer, &events, &runtime).await;
            return Err(Box::new(RunFailure {
                error,
                items,
                flags,
                turns,
            }));
        }

        if tool_calls.is_empty() {
            runtime.set_generating(false);
            runtime.set_steer_interruptible(false);
            if cancel.is_cancelled() {
                cancelled = true;
                break;
            }
            // 最终答复时若还有插话，不结束本轮，注入后再继续
            let pending = {
                let mut queue = steer.lock().await;
                queue.take_or_close(turn < config.max_turns)
            };
            if cancel.is_cancelled() {
                if !pending.is_empty() {
                    notify_steer_discarded(
                        &runtime,
                        &events,
                        pending.into_iter().map(|entry| entry.id).collect(),
                    )
                    .await;
                }
                cancelled = true;
                break;
            }
            if pending.is_empty() {
                if turn >= config.max_turns && !steer.lock().await.is_empty() {
                    hit_max_turns = true;
                    break 'turns;
                }
                return Ok(RunOutcome {
                    items,
                    flags,
                    turns,
                    cancelled: false,
                    hit_max_turns: false,
                });
            }
            push_steer(
                &mut items,
                &mut flags,
                &mut turns,
                runtime.persist_turn,
                pending,
                &events,
            );
            publish_history(&runtime, &items, &flags, &turns).await;
            continue;
        }

        if tool_set.is_empty() {
            runtime.set_generating(false);
            runtime.set_steer_interruptible(false);
            pair_tool_results(
                &mut items,
                &mut flags,
                &mut turns,
                runtime.persist_turn,
                &tool_calls,
                "当前没有可用工具",
                false,
            );
            publish_history(&runtime, &items, &flags, &turns).await;
            let pending = steer.lock().await.close_and_discard();
            notify_steer_discarded(
                &runtime,
                &events,
                pending.iter().map(|entry| entry.id.clone()).collect(),
            )
            .await;
            return Ok(RunOutcome {
                items,
                flags,
                turns,
                cancelled: false,
                hit_max_turns: false,
            });
        }

        if turn >= config.max_turns {
            runtime.set_generating(false);
            runtime.set_steer_interruptible(false);
            pair_and_report(
                HistoryMut {
                    items: &mut items,
                    flags: &mut flags,
                    turns: &mut turns,
                    persist_turn: runtime.persist_turn,
                },
                &tool_calls,
                "已达轮数上限，未执行该工具",
                &events,
                &runtime.workspace_root,
            );
            publish_history(&runtime, &items, &flags, &turns).await;
            hit_max_turns = true;
            break;
        }

        // 流已结束但工具尚未开始时若已有插话，不执行本批工具
        if skip_tools_for_steer(&steer).await {
            runtime.set_generating(false);
            runtime.set_steer_interruptible(false);
            if cancel.is_cancelled() {
                pair_tool_results(
                    &mut items,
                    &mut flags,
                    &mut turns,
                    runtime.persist_turn,
                    &tool_calls,
                    "本轮已中断，未执行该工具",
                    false,
                );
                cancelled = true;
                break;
            }
            if inject_steer_after_interrupt(
                HistoryMut {
                    items: &mut items,
                    flags: &mut flags,
                    turns: &mut turns,
                    persist_turn: runtime.persist_turn,
                },
                &tool_calls,
                &steer,
                &events,
                &runtime,
                turn < config.max_turns,
                &cancel,
            )
            .await
            {
                publish_history(&runtime, &items, &flags, &turns).await;
                continue;
            }
            publish_history(&runtime, &items, &flags, &turns).await;
            if cancel.is_cancelled() {
                cancelled = true;
                break;
            }
            hit_max_turns = true;
            break;
        }

        // 先结束生成阶段，再确认队列仍空；窗口内到达的插话仍视为工具尚未开始
        runtime.set_generating(false);
        runtime.set_steer_interruptible(false);
        if skip_tools_for_steer(&steer).await {
            if cancel.is_cancelled() {
                pair_tool_results(
                    &mut items,
                    &mut flags,
                    &mut turns,
                    runtime.persist_turn,
                    &tool_calls,
                    "本轮已中断，未执行该工具",
                    false,
                );
                cancelled = true;
                break;
            }
            if inject_steer_after_interrupt(
                HistoryMut {
                    items: &mut items,
                    flags: &mut flags,
                    turns: &mut turns,
                    persist_turn: runtime.persist_turn,
                },
                &tool_calls,
                &steer,
                &events,
                &runtime,
                turn < config.max_turns,
                &cancel,
            )
            .await
            {
                publish_history(&runtime, &items, &flags, &turns).await;
                continue;
            }
            publish_history(&runtime, &items, &flags, &turns).await;
            if cancel.is_cancelled() {
                cancelled = true;
                break;
            }
            hit_max_turns = true;
            break;
        }

        let outputs = execute_batch(&tool_context, &tool_set, &tool_calls, &events).await;
        for (call, output) in tool_calls.iter().zip(outputs) {
            if let Item::ToolCall { id, .. } = call {
                push_item(
                    &mut items,
                    &mut flags,
                    &mut turns,
                    Item::ToolResult {
                        call_id: id.clone(),
                        output: output.output,
                        is_error: output.is_error,
                    },
                    runtime.persist_turn,
                    output.hidden,
                    None,
                );
                if let Some(stored) = flags.last_mut() {
                    stored.question_answers = output.question_answers;
                    stored.question_ended_by_message = matches!(
                        output.meta,
                        Some(ToolResultMetaDto::Question {
                            ended_by_message: true,
                            ..
                        })
                    );
                }
                if let Some(record) = tool_context.interaction.tool_record(id) {
                    apply_tool_record(&items, &mut flags, id, &record);
                }
            }
        }
        publish_history(&runtime, &items, &flags, &turns).await;
        if cancel.is_cancelled() {
            cancelled = true;
            break;
        }

        // 当前这批工具跑完并写回结果后，再注入插话
        let pending = steer.lock().await.drain();
        if cancel.is_cancelled() {
            if !pending.is_empty() {
                notify_steer_discarded(
                    &runtime,
                    &events,
                    pending.into_iter().map(|entry| entry.id).collect(),
                )
                .await;
            }
            cancelled = true;
            break;
        }
        push_steer(
            &mut items,
            &mut flags,
            &mut turns,
            runtime.persist_turn,
            pending,
            &events,
        );
        publish_history(&runtime, &items, &flags, &turns).await;
    }

    runtime.set_generating(false);
    runtime.set_steer_interruptible(false);
    if hit_max_turns {
        mark_limit_reached(&items, &mut flags, &turns, runtime.persist_turn);
        events.limit_reached();
    }
    discard_steer(&steer, &events, &runtime).await;
    Ok(RunOutcome {
        items,
        flags,
        turns,
        cancelled,
        hit_max_turns,
    })
}

/// 从当前计划记录推导本轮放行状态；已完成、已撤销的计划按没有计划处理。
async fn run_state(mode: RunMode, ctx: &ToolContext) -> RunState {
    let (plan_active, refresh_required) = match &ctx.current_plan {
        Some(plan) => {
            let record = plan.record.lock().await;
            let active = matches!(record.status, PlanStatus::Pending | PlanStatus::Running);
            (active, active && record.refresh_required)
        }
        None => (false, false),
    };
    RunState {
        mode,
        plan_active,
        refresh_required,
    }
}

/// 按变化频率补齐当前运行上下文，并返回本轮放行状态。
async fn prepare_turn_context(
    items: &mut Vec<Item>,
    flags: &mut Vec<StoredItem>,
    turns: &mut Vec<u32>,
    persist_turn: u32,
    config: &AgentConfig,
    ctx: &ToolContext,
    before_latest_user: bool,
) -> RunState {
    let state = run_state(config.mode, ctx).await;
    let RunState {
        plan_active,
        refresh_required,
        ..
    } = state;
    let external_plan_updated = if !plan_active || refresh_required {
        false
    } else if let Some(plan) = &ctx.current_plan {
        plan::take_external_update(&plan.record).await
    } else {
        false
    };

    ensure_context_block(
        items,
        flags,
        turns,
        persist_turn,
        &build_environment_context(),
        ENVIRONMENT_CONTEXT_PREFIX,
        before_latest_user,
    );
    ensure_context_block(
        items,
        flags,
        turns,
        persist_turn,
        &build_workspace_context(&ctx.workspace_root),
        WORKSPACE_CONTEXT_PREFIX,
        before_latest_user,
    );
    if let Some(plan) = &ctx.current_plan {
        let record = plan.record.lock().await;
        let plan_text = build_plan_context(&record);
        drop(record);
        ensure_context_block(
            items,
            flags,
            turns,
            persist_turn,
            &plan_text,
            PLAN_CONTEXT_PREFIX,
            before_latest_user,
        );
    }
    if external_plan_updated {
        insert_context_block(
            items,
            flags,
            turns,
            persist_turn,
            &build_plan_update_notice(),
            before_latest_user,
        );
    }
    if before_latest_user {
        insert_context_block(
            items,
            flags,
            turns,
            persist_turn,
            &build_current_mode(config.mode),
            true,
        );
    }
    state
}

/// 本轮允许执行的工具集：从配置的工具集中去掉当前状态不放行的工具，校验和执行共用这份列表。
fn turn_tool_set(config: &AgentConfig, state: RunState) -> ToolSet {
    config
        .tool_set
        .filter(|name| permission::tool_allowed(state, name))
}

/// 工具尚未开始时队列里已有插话，则本批不执行
async fn skip_tools_for_steer(steer: &SteerQueue) -> bool {
    !steer.lock().await.is_empty()
}

fn parse_tool_arguments(arguments: &str) -> Result<Value, ToolOutput> {
    if arguments.trim().is_empty() {
        return Ok(Value::Object(Default::default()));
    }
    serde_json::from_str::<Value>(arguments)
        .map_err(|err| ToolOutput::error(format!("工具参数不是合法的 JSON: {err}")))
}

/// 先按调用顺序逐个做前置检查；只读批次先按顺序完成审批再并发执行，串行批次轮到调用时才审批。
/// 被拒绝的调用只把错误作为工具结果交回模型，不在界面展示成已尝试的工具调用。
async fn execute_batch(
    ctx: &ToolContext,
    tool_set: &ToolSet,
    tool_calls: &[Item],
    events: &EventSink,
) -> Vec<ToolOutput> {
    let calls: Vec<(&String, &String, &String)> = tool_calls
        .iter()
        .filter_map(|call| match call {
            Item::ToolCall {
                id,
                name,
                arguments,
            } => Some((id, name, arguments)),
            _ => None,
        })
        .collect();
    let all_readonly = calls.iter().all(|(_, name, _)| {
        tool_set
            .get(name)
            .is_some_and(|tool| tool.access() == super::tools::Access::ReadOnly)
    });
    let mut outputs: Vec<Option<ToolOutput>> = Vec::with_capacity(calls.len());
    for (_, name, arguments) in &calls {
        outputs.push(
            match permission::check_call(ctx, tool_set, name, arguments).await {
                Decision::Allow => None,
                Decision::Deny(message) => Some(ToolOutput::hidden_error(message)),
            },
        );
    }

    let start = |id: &String, name: &String, arguments: &String| {
        ctx.interaction.journal().mark_started(id);
        events.tool_started(
            id.clone(),
            name.clone(),
            arguments.clone(),
            ctx.workspace_root.to_string_lossy().into_owned(),
        );
    };
    if all_readonly {
        let mut pending: Vec<(usize, ToolContext, String, String, Value)> = Vec::new();
        for (index, (id, name, arguments)) in calls.iter().enumerate() {
            if outputs[index].is_some() {
                continue;
            }
            if ctx.cancel.is_cancelled() {
                outputs[index] = Some(ToolOutput::hidden_error("本轮已中断，未执行该工具"));
                continue;
            }
            let Some(tool) = tool_set.get(name) else {
                outputs[index] = Some(ToolOutput::hidden_error(format!("未知工具 {name}")));
                continue;
            };
            let call_ctx = ctx.for_call(id);
            start(id, name, arguments);
            let value = match parse_tool_arguments(arguments) {
                Ok(value) => value,
                Err(output) => {
                    call_ctx.interaction.journal().mark_ended(id);
                    events.tool_finished(
                        (*id).clone(),
                        output.output.clone(),
                        output.is_error,
                        output.meta.clone(),
                    );
                    outputs[index] = Some(output);
                    continue;
                }
            };
            match tool.preauthorize(&call_ctx, &value).await {
                Ok(()) => {
                    pending.push((
                        index,
                        call_ctx,
                        (*name).clone(),
                        (*arguments).clone(),
                        value,
                    ));
                }
                Err(output) => {
                    call_ctx.interaction.journal().mark_ended(id);
                    if !output.hidden {
                        events.tool_finished(
                            (*id).clone(),
                            output.output.clone(),
                            output.is_error,
                            output.meta.clone(),
                        );
                    }
                    outputs[index] = Some(output);
                }
            }
        }
        let mut indices = Vec::new();
        let mut tasks = Vec::new();
        for (index, call_ctx, name, arguments, _value) in pending {
            let tools = (*tool_set).clone();
            let id = calls[index].0.clone();
            let events = events.clone();
            indices.push(index);
            tasks.push(async move {
                let output = tools.execute(&call_ctx, &name, &arguments).await;
                call_ctx.interaction.journal().mark_ended(&id);
                if !output.hidden {
                    events.tool_finished(
                        id,
                        output.output.clone(),
                        output.is_error,
                        output.meta.clone(),
                    );
                }
                output
            });
        }
        for (index, output) in indices.into_iter().zip(join_all(tasks).await) {
            outputs[index] = Some(output);
        }
    } else {
        let mut skip_reason: Option<String> = None;
        for (index, (id, name, arguments)) in calls.iter().enumerate() {
            if outputs[index].is_some() {
                continue;
            }
            if let Some(reason) = &skip_reason {
                outputs[index] = Some(ToolOutput::hidden_error(reason.clone()));
                continue;
            }
            if ctx.cancel.is_cancelled() {
                outputs[index] = Some(ToolOutput::hidden_error("本轮已中断，未执行该工具"));
                continue;
            }
            start(id, name, arguments);
            let call_ctx = ctx.for_call(id);
            let output = tool_set.execute(&call_ctx, name, arguments).await;
            call_ctx.interaction.journal().mark_ended(id);
            let timed_out = matches!(
                output.meta,
                Some(ToolResultMetaDto::Shell {
                    timed_out: true,
                    ..
                })
            );
            if !output.hidden {
                events.tool_finished(
                    (*id).clone(),
                    output.output.clone(),
                    output.is_error,
                    output.meta.clone(),
                );
            }
            outputs[index] = Some(output);
            if timed_out {
                skip_reason = Some("因前面的命令超时，未执行该工具".to_string());
            }
        }
    }
    outputs
        .into_iter()
        .map(|output| {
            output.unwrap_or_else(|| ToolOutput::hidden_error("本轮已中断，未执行该工具"))
        })
        .collect()
}

fn aligned_flags(items: &[Item], flags: Option<Vec<StoredItem>>) -> Vec<StoredItem> {
    match flags {
        Some(flags) if flags.len() == items.len() => flags,
        _ => items.iter().cloned().map(StoredItem::from_item).collect(),
    }
}

fn aligned_turns(items: &[Item], turns: Option<Vec<u32>>) -> Vec<u32> {
    match turns {
        Some(turns) if turns.len() == items.len() => turns,
        _ => vec![0; items.len()],
    }
}

async fn publish_history(
    runtime: &RunContext,
    items: &[Item],
    flags: &[StoredItem],
    turns: &[u32],
) {
    if let Some(on_items) = &runtime.on_items {
        on_items(items.to_vec(), flags.to_vec(), turns.to_vec()).await;
    }
}

/// 把上限标记写到本轮最后一条未隐藏的思考、正文或工具条目上
fn mark_limit_reached(items: &[Item], flags: &mut [StoredItem], turns: &[u32], persist_turn: u32) {
    for index in (0..items.len()).rev() {
        if turns.get(index).copied() != Some(persist_turn) {
            continue;
        }
        if flags.get(index).is_some_and(|stored| stored.hidden) {
            continue;
        }
        match &items[index] {
            Item::Reasoning { .. }
            | Item::AssistantText { .. }
            | Item::ToolCall { .. }
            | Item::ToolResult { .. } => {
                if let Some(stored) = flags.get_mut(index) {
                    stored.limit_reached = true;
                }
                return;
            }
            _ => {}
        }
    }
}

/// 把工具展示记录写到对应的调用和结果条目上
fn apply_tool_record(
    items: &[Item],
    flags: &mut [StoredItem],
    call_id: &str,
    record: &ToolJournalEntry,
) {
    for (item, stored) in items.iter().zip(flags.iter_mut()) {
        let matched = match item {
            Item::ToolCall { id, .. } => id == call_id,
            Item::ToolResult { call_id: id, .. } => id == call_id,
            _ => false,
        };
        if !matched {
            continue;
        }
        stored.questions = record.questions.clone();
        stored.approval = record.approval.clone();
        stored.approval_status = record.approval_status;
        stored.started_at = record.started_at;
        stored.ended_at = record.ended_at;
    }
}

fn push_item(
    items: &mut Vec<Item>,
    flags: &mut Vec<StoredItem>,
    turns: &mut Vec<u32>,
    item: Item,
    turn_id: u32,
    hidden: bool,
    steer_id: Option<String>,
) {
    let mut stored = StoredItem::from_item(item.clone());
    stored.hidden = hidden;
    stored.steer_id = steer_id;
    items.push(item);
    flags.push(stored);
    turns.push(turn_id);
}

fn insert_item(
    items: &mut Vec<Item>,
    flags: &mut Vec<StoredItem>,
    turns: &mut Vec<u32>,
    index: usize,
    item: Item,
    turn_id: u32,
) {
    flags.insert(index, StoredItem::from_item(item.clone()));
    turns.insert(index, turn_id);
    items.insert(index, item);
}

/// 基础提示固定放在首位，后续运行上下文只追加，保证历史前缀可复用。
fn ensure_base_system_prompt(
    items: &mut Vec<Item>,
    flags: &mut Vec<StoredItem>,
    turns: &mut Vec<u32>,
    prompt: &str,
) {
    if let Some(Item::System { text }) = items.first_mut() {
        if !text.starts_with('<') {
            *text = prompt.to_string();
            if let Some(stored) = flags.first_mut() {
                stored.item = items[0].clone();
            }
            return;
        }
    }
    insert_item(
        items,
        flags,
        turns,
        0,
        Item::System {
            text: prompt.to_string(),
        },
        0,
    );
}

fn latest_context_text<'a>(items: &'a [Item], prefix: &str) -> Option<&'a str> {
    items.iter().rev().find_map(|item| match item {
        Item::System { text } if text.starts_with(prefix) => Some(text.as_str()),
        _ => None,
    })
}

/// 同类上下文只在内容变化时追加；旧块保留，由新块声明覆盖。
fn ensure_context_block(
    items: &mut Vec<Item>,
    flags: &mut Vec<StoredItem>,
    turns: &mut Vec<u32>,
    persist_turn: u32,
    text: &str,
    prefix: &str,
    before_latest_user: bool,
) {
    if latest_context_text(items, prefix) == Some(text) {
        return;
    }
    insert_context_block(items, flags, turns, persist_turn, text, before_latest_user);
}

fn insert_context_block(
    items: &mut Vec<Item>,
    flags: &mut Vec<StoredItem>,
    turns: &mut Vec<u32>,
    persist_turn: u32,
    text: &str,
    before_latest_user: bool,
) {
    let index = if before_latest_user {
        items
            .iter()
            .rposition(|item| matches!(item, Item::User { .. }))
            .unwrap_or(items.len())
    } else {
        items.len()
    };
    insert_item(
        items,
        flags,
        turns,
        index,
        Item::System {
            text: text.to_string(),
        },
        persist_turn,
    );
}

fn append_assistant_turn(
    items: &mut Vec<Item>,
    flags: &mut Vec<StoredItem>,
    turns: &mut Vec<u32>,
    persist_turn: u32,
    reasoning_text: String,
    assistant_text: String,
    tool_calls: Vec<Item>,
) {
    if !reasoning_text.is_empty() {
        push_item(
            items,
            flags,
            turns,
            Item::Reasoning {
                text: Some(reasoning_text),
                opaque: None,
            },
            persist_turn,
            false,
            None,
        );
    }
    if !assistant_text.is_empty() {
        push_item(
            items,
            flags,
            turns,
            Item::AssistantText {
                text: assistant_text,
            },
            persist_turn,
            false,
            None,
        );
    }
    for call in tool_calls {
        push_item(items, flags, turns, call, persist_turn, false, None);
    }
}

/// 把本次流式思考和正文的起止时间写回刚落下的条目
fn stamp_stream_times(
    items: &[Item],
    flags: &mut [StoredItem],
    times: StreamTimes,
    stamped_reasoning: bool,
    stamped_text: bool,
) {
    if stamped_reasoning {
        if let Some(index) = items
            .iter()
            .rposition(|item| matches!(item, Item::Reasoning { .. }))
        {
            if let Some(stored) = flags.get_mut(index) {
                stored.started_at = times.reasoning_started_at;
                stored.ended_at = times.reasoning_ended_at;
            }
        }
    }
    if stamped_text {
        if let Some(index) = items
            .iter()
            .rposition(|item| matches!(item, Item::AssistantText { .. }))
        {
            if let Some(stored) = flags.get_mut(index) {
                stored.started_at = times.text_started_at;
                stored.ended_at = times.text_ended_at;
            }
        }
    }
}

/// 一次模型流里思考和正文的起止时刻
#[derive(Debug, Clone, Copy, Default)]
struct StreamTimes {
    reasoning_started_at: Option<i64>,
    reasoning_ended_at: Option<i64>,
    text_started_at: Option<i64>,
    text_ended_at: Option<i64>,
}

impl StreamTimes {
    fn note_reasoning(&mut self) {
        if self.reasoning_started_at.is_none() {
            self.reasoning_started_at = Some(persist::now_millis());
        }
    }

    fn note_text(&mut self) {
        let now = persist::now_millis();
        if self.reasoning_started_at.is_some() && self.reasoning_ended_at.is_none() {
            self.reasoning_ended_at = Some(now);
        }
        if self.text_started_at.is_none() {
            self.text_started_at = Some(now);
        }
    }

    fn close(&mut self) {
        let now = persist::now_millis();
        if self.reasoning_started_at.is_some() && self.reasoning_ended_at.is_none() {
            self.reasoning_ended_at = Some(now);
        }
        if self.text_started_at.is_some() && self.text_ended_at.is_none() {
            self.text_ended_at = Some(now);
        }
    }
}

/// 扫描整段历史，给没有结果的 tool_call 补错误结果，使落库历史可回放
pub(crate) fn close_unpaired_tool_calls(
    items: &mut Vec<Item>,
    flags: &mut Vec<StoredItem>,
    turns: &mut Vec<u32>,
) -> bool {
    if flags.len() > items.len() {
        flags.truncate(items.len());
    }
    if turns.len() > items.len() {
        turns.truncate(items.len());
    }
    while flags.len() < items.len() {
        flags.push(StoredItem::from_item(items[flags.len()].clone()));
    }
    while turns.len() < items.len() {
        turns.push(0);
    }
    let mut pending: Vec<(String, u32)> = Vec::new();
    for (index, item) in items.iter().enumerate() {
        match item {
            Item::ToolCall { id, .. } => pending.push((id.clone(), turns[index])),
            Item::ToolResult { call_id, .. } => pending.retain(|(id, _)| id != call_id),
            _ => {}
        }
    }
    if pending.is_empty() {
        return false;
    }
    for (id, turn) in pending {
        push_item(
            items,
            flags,
            turns,
            Item::ToolResult {
                call_id: id,
                output: "本轮已中断，未执行该工具".into(),
                is_error: true,
            },
            turn,
            false,
            None,
        );
    }
    true
}

/// 为本轮每个 tool_call 补一条错误结果，避免下一轮请求因缺少 tool 消息被上游拒绝
fn pair_tool_results(
    items: &mut Vec<Item>,
    flags: &mut Vec<StoredItem>,
    turns: &mut Vec<u32>,
    persist_turn: u32,
    tool_calls: &[Item],
    output: &str,
    hidden: bool,
) {
    for call in tool_calls {
        if let Item::ToolCall { id, .. } = call {
            push_item(
                items,
                flags,
                turns,
                Item::ToolResult {
                    call_id: id.clone(),
                    output: output.into(),
                    is_error: true,
                },
                persist_turn,
                hidden,
                None,
            );
        }
    }
}

struct HistoryMut<'a> {
    items: &'a mut Vec<Item>,
    flags: &'a mut Vec<StoredItem>,
    turns: &'a mut Vec<u32>,
    persist_turn: u32,
}

fn pair_and_report(
    history: HistoryMut<'_>,
    tool_calls: &[Item],
    output: &str,
    events: &EventSink,
    workspace_root: &std::path::Path,
) {
    for call in tool_calls {
        if let Item::ToolCall {
            id,
            name,
            arguments,
        } = call
        {
            events.tool_started(
                id.clone(),
                name.clone(),
                arguments.clone(),
                workspace_root.to_string_lossy().into_owned(),
            );
            events.tool_finished(id.clone(), output.to_string(), true, None);
        }
    }
    pair_tool_results(
        history.items,
        history.flags,
        history.turns,
        history.persist_turn,
        tool_calls,
        output,
        false,
    );
}

fn incomplete_stop_error(stop_reason: StopReason) -> Option<AppError> {
    match stop_reason {
        StopReason::Length => Some(AppError::Config("回复达到长度上限，内容可能被截断".into())),
        StopReason::Other => Some(AppError::Config("模型未正常结束本次生成".into())),
        StopReason::Stop | StopReason::ToolCalls | StopReason::Cancelled => None,
    }
}

/// 工具尚未执行时注入插话；若已到轮数上限且无法继续则返回 false
async fn inject_steer_after_interrupt(
    history: HistoryMut<'_>,
    tool_calls: &[Item],
    steer: &SteerQueue,
    events: &EventSink,
    runtime: &RunContext,
    can_continue: bool,
    cancel: &CancellationToken,
) -> bool {
    pair_and_report(
        HistoryMut {
            items: history.items,
            flags: history.flags,
            turns: history.turns,
            persist_turn: history.persist_turn,
        },
        tool_calls,
        "因插话中断，未执行该工具",
        events,
        &runtime.workspace_root,
    );
    if cancel.is_cancelled() {
        discard_steer(steer, events, runtime).await;
        return false;
    }
    let pending = {
        let mut queue = steer.lock().await;
        queue.take_or_close(can_continue)
    };
    if cancel.is_cancelled() {
        if !pending.is_empty() {
            notify_steer_discarded(
                runtime,
                events,
                pending.into_iter().map(|entry| entry.id).collect(),
            )
            .await;
        }
        discard_steer(steer, events, runtime).await;
        return false;
    }
    if pending.is_empty() && !can_continue {
        return false;
    }
    push_steer(
        history.items,
        history.flags,
        history.turns,
        history.persist_turn,
        pending,
        events,
    );
    true
}

fn push_steer(
    items: &mut Vec<Item>,
    flags: &mut Vec<StoredItem>,
    turns: &mut Vec<u32>,
    persist_turn: u32,
    pending: Vec<SteerEntry>,
    events: &EventSink,
) {
    if pending.is_empty() {
        return;
    }
    let ids = pending.iter().map(|entry| entry.id.clone()).collect();
    for entry in pending {
        push_item(
            items,
            flags,
            turns,
            Item::User { text: entry.text },
            persist_turn,
            false,
            Some(entry.id),
        );
        if let Some(stored) = flags.last_mut() {
            stored.ends_question = entry.ends_question;
            stored.waiting_approval = entry.waiting_approval;
        }
    }
    events.steer_injected(ids);
}

async fn discard_steer(steer: &SteerQueue, events: &EventSink, runtime: &RunContext) {
    let pending = steer.lock().await.close_and_discard();
    notify_steer_discarded(
        runtime,
        events,
        pending.iter().map(|entry| entry.id.clone()).collect(),
    )
    .await;
}

/// 先作废这些插话的未写入标题，再通知界面丢弃
async fn notify_steer_discarded(runtime: &RunContext, events: &EventSink, steer_ids: Vec<String>) {
    if steer_ids.is_empty() {
        return;
    }
    if let Some(callback) = &runtime.on_steer_discarded {
        callback(steer_ids.clone()).await;
    }
    events.steer_discarded(steer_ids);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::{AppError, AppResult};
    use crate::services::llm::{ModelAdapter, ModelRequest, StreamEvent};
    use async_trait::async_trait;
    use futures_util::stream::{self, BoxStream};
    use futures_util::StreamExt;
    use std::sync::Mutex as StdMutex;

    struct ScriptedAdapter {
        rounds: StdMutex<Vec<Vec<StreamEvent>>>,
        seen_users: StdMutex<Vec<String>>,
    }

    #[async_trait]
    impl ModelAdapter for ScriptedAdapter {
        async fn stream(
            &self,
            req: ModelRequest,
            _cancel: CancellationToken,
        ) -> AppResult<BoxStream<'static, AppResult<StreamEvent>>> {
            let users = req
                .items
                .iter()
                .filter_map(|item| match item {
                    Item::User { text } => Some(text.clone()),
                    _ => None,
                })
                .collect::<Vec<_>>();
            self.seen_users.lock().unwrap().push(users.join("|"));
            let events = self.rounds.lock().unwrap().remove(0);
            Ok(stream::iter(events.into_iter().map(Ok)).boxed())
        }
    }

    fn sink() -> (EventSink, Arc<StdMutex<Vec<String>>>) {
        let log = Arc::new(StdMutex::new(Vec::new()));
        let log_clone = log.clone();
        let events = EventSink::main(
            "s1",
            Arc::new(move |event| {
                let line = match event {
                    crate::dto::agent::AgentEventDto::TextDelta { text, agent_id, .. } => {
                        format!("text:{agent_id}:{text}")
                    }
                    crate::dto::agent::AgentEventDto::ReasoningDelta { text, .. } => {
                        format!("reason:{text}")
                    }
                    crate::dto::agent::AgentEventDto::TurnFinished { cancelled, .. } => {
                        format!("done:{cancelled}")
                    }
                    other => format!("{other:?}"),
                };
                log_clone.lock().unwrap().push(line);
            }),
        );
        (events, log)
    }

    #[tokio::test]
    async fn discarded_plan_removes_plan_tools_for_the_next_request() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("plan.md");
        let mut record = plan::PlanRecord::new(
            "p1".into(),
            "s1".into(),
            "w1".into(),
            dir.path().to_path_buf(),
            path.clone(),
        );
        record.status = PlanStatus::Discarded;
        let ctx = ToolContext {
            call_id: String::new(),
            workspace_id: String::new(),
            paths: std::sync::Arc::new(crate::services::agent::paths::AgentPaths::isolated()),
            outside: std::sync::Arc::new(crate::services::agent::outside::OutsideAccess::new()),
            interaction: std::sync::Arc::new(
                crate::services::agent::interaction::InteractionBroker::new(),
            ),
            steer: None,
            workspace_root: dir.path().to_path_buf(),
            extra_read_roots: Vec::new(),
            cancel: CancellationToken::new(),
            mode: RunMode::Plan,
            current_plan: Some(PlanContext {
                path,
                record: Arc::new(tokio::sync::Mutex::new(record)),
            }),
            read_state: Arc::new(ReadState::new()),
            plan_turn: Arc::new(PlanTurnState::default()),
            events: None,
        };
        let config =
            AgentConfig::main_agent("deepseek", "deepseek-flash", false, None, RunMode::Plan);

        let names: Vec<_> = turn_tool_set(&config, run_state(config.mode, &ctx).await)
            .definitions()
            .into_iter()
            .map(|tool| tool.name)
            .collect();

        assert_eq!(
            names,
            vec!["read_file", "list_dir", "glob", "grep", "ask_question"]
        );
    }

    #[tokio::test]
    async fn streams_text_and_finishes_without_tools() {
        let adapter = Arc::new(ScriptedAdapter {
            rounds: StdMutex::new(vec![vec![
                StreamEvent::ReasoningDelta("想".into()),
                StreamEvent::TextDelta("答".into()),
                StreamEvent::Done {
                    stop_reason: StopReason::Stop,
                },
            ]]),
            seen_users: StdMutex::new(Vec::new()),
        });
        let (events, log) = sink();
        let outcome = run(
            AgentConfig::readonly_main_agent("deepseek", "deepseek-flash", true, None),
            vec![Item::User { text: "问".into() }],
            adapter,
            CancellationToken::new(),
            events,
            super::super::steer::new_queue(),
            RunContext::new(std::path::PathBuf::from(".")),
        )
        .await
        .unwrap();

        assert!(!outcome.cancelled);
        assert!(outcome
            .items
            .iter()
            .any(|item| matches!(item, Item::AssistantText { text } if text == "答")));
        let log = log.lock().unwrap().clone();
        assert!(log.iter().any(|line| line == "reason:想"));
        assert!(log.iter().any(|line| line == "text:main:答"));
    }

    #[tokio::test]
    async fn queued_steer_is_included_in_first_model_request() {
        let adapter = Arc::new(ScriptedAdapter {
            rounds: StdMutex::new(vec![vec![
                StreamEvent::TextDelta("按新意图答".into()),
                StreamEvent::Done {
                    stop_reason: StopReason::Stop,
                },
            ]]),
            seen_users: StdMutex::new(Vec::new()),
        });
        let steer = {
            let queue = super::super::steer::new_queue();
            queue
                .try_lock()
                .unwrap()
                .push(SteerEntry::user("st1", "改方向"));
            queue
        };
        let mut config =
            AgentConfig::readonly_main_agent("deepseek", "deepseek-flash", false, None);
        config.max_turns = 4;
        let (events, _) = sink();
        let outcome = run(
            config,
            vec![Item::User { text: "问".into() }],
            adapter.clone(),
            CancellationToken::new(),
            events,
            steer,
            RunContext::new(std::path::PathBuf::from(".")),
        )
        .await
        .unwrap();

        let seen = adapter.seen_users.lock().unwrap().clone();
        assert_eq!(seen, vec!["问|改方向".to_string()]);
        assert!(has_assistant_text(&outcome.items, "按新意图答"));
    }

    #[tokio::test]
    async fn cancel_marks_run_cancelled() {
        let adapter = Arc::new(ScriptedAdapter {
            rounds: StdMutex::new(vec![vec![StreamEvent::Done {
                stop_reason: StopReason::Cancelled,
            }]]),
            seen_users: StdMutex::new(Vec::new()),
        });
        let cancel = CancellationToken::new();
        cancel.cancel();
        let (events, _) = sink();
        let outcome = run(
            AgentConfig::readonly_main_agent("deepseek", "deepseek-flash", false, None),
            vec![Item::User { text: "问".into() }],
            adapter,
            cancel,
            events,
            super::super::steer::new_queue(),
            RunContext::new(std::path::PathBuf::from(".")),
        )
        .await
        .unwrap();
        assert!(outcome.cancelled);
    }

    #[tokio::test]
    async fn empty_tools_pair_tool_calls_with_error_results() {
        let adapter = Arc::new(ScriptedAdapter {
            rounds: StdMutex::new(vec![vec![
                StreamEvent::ToolCall {
                    id: "c1".into(),
                    name: "read_file".into(),
                    arguments: "{\"path\":\"a.rs\"}".into(),
                },
                StreamEvent::Done {
                    stop_reason: StopReason::ToolCalls,
                },
            ]]),
            seen_users: StdMutex::new(Vec::new()),
        });
        let (events, _) = sink();
        let mut config =
            AgentConfig::readonly_main_agent("deepseek", "deepseek-flash", false, None);
        config.tool_set = Default::default();
        let outcome = run(
            config,
            vec![Item::User { text: "问".into() }],
            adapter,
            CancellationToken::new(),
            events,
            super::super::steer::new_queue(),
            RunContext::new(std::path::PathBuf::from(".")),
        )
        .await
        .unwrap();

        let call_ids: Vec<_> = outcome
            .items
            .iter()
            .filter_map(|item| match item {
                Item::ToolCall { id, .. } => Some(id.as_str()),
                _ => None,
            })
            .collect();
        let result_ids: Vec<_> = outcome
            .items
            .iter()
            .filter_map(|item| match item {
                Item::ToolResult {
                    call_id,
                    output,
                    is_error,
                } if output == "当前没有可用工具" && *is_error => Some(call_id.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(call_ids, vec!["c1"]);
        assert_eq!(result_ids, vec!["c1"]);

        let messages = crate::services::llm::openai_chat::items_to_messages(&outcome.items);
        let assistant = messages
            .iter()
            .find(|message| message["role"] == "assistant")
            .unwrap();
        assert_eq!(assistant["tool_calls"][0]["id"], "c1");
        let tool = messages
            .iter()
            .find(|message| message["role"] == "tool")
            .unwrap();
        assert_eq!(tool["tool_call_id"], "c1");
        assert!(tool["content"]
            .as_str()
            .unwrap()
            .contains("当前没有可用工具"));
    }

    fn has_assistant_text(items: &[Item], expected: &str) -> bool {
        items
            .iter()
            .any(|item| matches!(item, Item::AssistantText { text } if text == expected))
    }

    #[tokio::test]
    async fn length_stop_keeps_text_then_fails() {
        let adapter = Arc::new(ScriptedAdapter {
            rounds: StdMutex::new(vec![vec![
                StreamEvent::TextDelta("半截".into()),
                StreamEvent::Done {
                    stop_reason: StopReason::Length,
                },
            ]]),
            seen_users: StdMutex::new(Vec::new()),
        });
        let (events, _) = sink();
        let failure = run(
            AgentConfig::readonly_main_agent("deepseek", "deepseek-flash", false, None),
            vec![Item::User { text: "问".into() }],
            adapter,
            CancellationToken::new(),
            events,
            super::super::steer::new_queue(),
            RunContext::new(std::path::PathBuf::from(".")),
        )
        .await
        .unwrap_err();

        assert!(matches!(failure.error, AppError::Config(ref msg) if msg.contains("长度上限")));
        assert!(has_assistant_text(&failure.items, "半截"));
    }

    #[tokio::test]
    async fn other_stop_keeps_text_then_fails() {
        let adapter = Arc::new(ScriptedAdapter {
            rounds: StdMutex::new(vec![vec![
                StreamEvent::TextDelta("半截".into()),
                StreamEvent::Done {
                    stop_reason: StopReason::Other,
                },
            ]]),
            seen_users: StdMutex::new(Vec::new()),
        });
        let (events, _) = sink();
        let failure = run(
            AgentConfig::readonly_main_agent("deepseek", "deepseek-flash", false, None),
            vec![Item::User { text: "问".into() }],
            adapter,
            CancellationToken::new(),
            events,
            super::super::steer::new_queue(),
            RunContext::new(std::path::PathBuf::from(".")),
        )
        .await
        .unwrap_err();

        assert!(matches!(failure.error, AppError::Config(ref msg) if msg.contains("未正常结束")));
        assert!(has_assistant_text(&failure.items, "半截"));
    }

    struct MidFailAdapter;

    #[async_trait]
    impl ModelAdapter for MidFailAdapter {
        async fn stream(
            &self,
            _req: ModelRequest,
            _cancel: CancellationToken,
        ) -> AppResult<BoxStream<'static, AppResult<StreamEvent>>> {
            Ok(stream::iter(vec![
                Ok(StreamEvent::TextDelta("半截".into())),
                Err(AppError::Config("解析模型流失败".into())),
            ])
            .boxed())
        }
    }

    #[tokio::test]
    async fn stream_error_keeps_partial_assistant_text() {
        let (events, _) = sink();
        let failure = run(
            AgentConfig::readonly_main_agent("deepseek", "deepseek-flash", false, None),
            vec![Item::User { text: "问".into() }],
            Arc::new(MidFailAdapter),
            CancellationToken::new(),
            events,
            super::super::steer::new_queue(),
            RunContext::new(std::path::PathBuf::from(".")),
        )
        .await
        .unwrap_err();

        assert!(has_assistant_text(&failure.items, "半截"));
    }

    fn tool_call_event() -> StreamEvent {
        StreamEvent::ToolCall {
            id: "c1".into(),
            name: "read_file".into(),
            arguments: "{\"path\":\"a.rs\"}".into(),
        }
    }

    fn interrupted_result_ids(items: &[Item]) -> Vec<&str> {
        items
            .iter()
            .filter_map(|item| match item {
                Item::ToolResult {
                    call_id,
                    output,
                    is_error,
                } if output == "本轮已中断，未执行该工具" && *is_error => {
                    Some(call_id.as_str())
                }
                _ => None,
            })
            .collect()
    }

    fn assert_messages_pair_tool_call(items: &[Item]) {
        let messages = crate::services::llm::openai_chat::items_to_messages(items);
        let assistant = messages
            .iter()
            .find(|message| message["role"] == "assistant")
            .unwrap();
        assert_eq!(assistant["tool_calls"][0]["id"], "c1");
        let tool = messages
            .iter()
            .find(|message| message["role"] == "tool")
            .unwrap();
        assert_eq!(tool["tool_call_id"], "c1");
        assert!(tool["content"]
            .as_str()
            .unwrap()
            .contains("本轮已中断，未执行该工具"));
    }

    #[tokio::test]
    async fn length_stop_pairs_tool_calls() {
        let adapter = Arc::new(ScriptedAdapter {
            rounds: StdMutex::new(vec![vec![
                tool_call_event(),
                StreamEvent::Done {
                    stop_reason: StopReason::Length,
                },
            ]]),
            seen_users: StdMutex::new(Vec::new()),
        });
        let (events, _) = sink();
        let failure = run(
            AgentConfig::readonly_main_agent("deepseek", "deepseek-flash", false, None),
            vec![Item::User { text: "问".into() }],
            adapter,
            CancellationToken::new(),
            events,
            super::super::steer::new_queue(),
            RunContext::new(std::path::PathBuf::from(".")),
        )
        .await
        .unwrap_err();

        assert_eq!(interrupted_result_ids(&failure.items), vec!["c1"]);
        assert_messages_pair_tool_call(&failure.items);
    }

    #[tokio::test]
    async fn cancel_pairs_tool_calls() {
        let adapter = Arc::new(ScriptedAdapter {
            rounds: StdMutex::new(vec![vec![
                tool_call_event(),
                StreamEvent::Done {
                    stop_reason: StopReason::Cancelled,
                },
            ]]),
            seen_users: StdMutex::new(Vec::new()),
        });
        let (events, _) = sink();
        let outcome = run(
            AgentConfig::readonly_main_agent("deepseek", "deepseek-flash", false, None),
            vec![Item::User { text: "问".into() }],
            adapter,
            CancellationToken::new(),
            events,
            super::super::steer::new_queue(),
            RunContext::new(std::path::PathBuf::from(".")),
        )
        .await
        .unwrap();

        assert!(outcome.cancelled);
        assert_eq!(interrupted_result_ids(&outcome.items), vec!["c1"]);
        assert_messages_pair_tool_call(&outcome.items);
    }

    #[test]
    fn close_unpaired_tool_calls_fills_missing_results() {
        let mut items = vec![
            Item::User { text: "问".into() },
            Item::ToolCall {
                id: "c1".into(),
                name: "read_file".into(),
                arguments: "{}".into(),
            },
            Item::ToolCall {
                id: "c2".into(),
                name: "list_dir".into(),
                arguments: "{}".into(),
            },
            Item::ToolResult {
                call_id: "c1".into(),
                output: "ok".into(),
                is_error: false,
            },
        ];
        let mut flags: Vec<_> = items.iter().cloned().map(StoredItem::from_item).collect();
        let mut turns = vec![1, 1, 1, 1];
        assert!(close_unpaired_tool_calls(
            &mut items, &mut flags, &mut turns
        ));
        assert!(matches!(
            items.last(),
            Some(Item::ToolResult {
                call_id,
                output,
                is_error: true,
            }) if call_id == "c2" && output == "本轮已中断，未执行该工具"
        ));
        assert!(!close_unpaired_tool_calls(
            &mut items, &mut flags, &mut turns
        ));
        let messages = crate::services::llm::openai_chat::items_to_messages(&items);
        let tool_ids: Vec<_> = messages
            .iter()
            .filter(|message| message["role"] == "tool")
            .filter_map(|message| message["tool_call_id"].as_str())
            .collect();
        assert_eq!(tool_ids, vec!["c1", "c2"]);
    }

    struct ToolThenFailAdapter;

    #[async_trait]
    impl ModelAdapter for ToolThenFailAdapter {
        async fn stream(
            &self,
            _req: ModelRequest,
            _cancel: CancellationToken,
        ) -> AppResult<BoxStream<'static, AppResult<StreamEvent>>> {
            Ok(stream::iter(vec![
                Ok(tool_call_event()),
                Err(AppError::Config("解析模型流失败".into())),
            ])
            .boxed())
        }
    }

    #[tokio::test]
    async fn stream_error_pairs_tool_calls() {
        let (events, _) = sink();
        let failure = run(
            AgentConfig::readonly_main_agent("deepseek", "deepseek-flash", false, None),
            vec![Item::User { text: "问".into() }],
            Arc::new(ToolThenFailAdapter),
            CancellationToken::new(),
            events,
            super::super::steer::new_queue(),
            RunContext::new(std::path::PathBuf::from(".")),
        )
        .await
        .unwrap_err();

        assert_eq!(interrupted_result_ids(&failure.items), vec!["c1"]);
        assert_messages_pair_tool_call(&failure.items);
    }

    struct HangAfterTextAdapter {
        started: Arc<tokio::sync::Notify>,
        rounds: StdMutex<u32>,
        seen_users: StdMutex<Vec<String>>,
    }

    #[async_trait]
    impl ModelAdapter for HangAfterTextAdapter {
        async fn stream(
            &self,
            req: ModelRequest,
            cancel: CancellationToken,
        ) -> AppResult<BoxStream<'static, AppResult<StreamEvent>>> {
            let users = req
                .items
                .iter()
                .filter_map(|item| match item {
                    Item::User { text } => Some(text.clone()),
                    _ => None,
                })
                .collect::<Vec<_>>();
            self.seen_users.lock().unwrap().push(users.join("|"));
            let round = {
                let mut current = self.rounds.lock().unwrap();
                *current += 1;
                *current
            };
            if round == 1 {
                let started = self.started.clone();
                Ok(stream::once(async move {
                    started.notify_one();
                    Ok(StreamEvent::TextDelta("先答".into()))
                })
                .chain(stream::once(async move {
                    cancel.cancelled().await;
                    Ok(StreamEvent::Done {
                        stop_reason: StopReason::Cancelled,
                    })
                }))
                .boxed())
            } else {
                Ok(stream::iter(vec![
                    Ok(StreamEvent::TextDelta("再答".into())),
                    Ok(StreamEvent::Done {
                        stop_reason: StopReason::Stop,
                    }),
                ])
                .boxed())
            }
        }
    }

    #[tokio::test]
    async fn steer_during_generation_interrupts_and_keeps_partial_text() {
        let adapter = Arc::new(HangAfterTextAdapter {
            started: Arc::new(tokio::sync::Notify::new()),
            rounds: StdMutex::new(0),
            seen_users: StdMutex::new(Vec::new()),
        });
        let steer = super::super::steer::new_queue();
        let runtime = RunContext::new(std::path::PathBuf::from("."));
        let (events, _) = sink();
        let run_adapter = adapter.clone();
        let run_steer = steer.clone();
        let run_runtime = runtime.clone();
        let handle = tokio::spawn(async move {
            run(
                AgentConfig::readonly_main_agent("deepseek", "deepseek-flash", false, None),
                vec![Item::User { text: "问".into() }],
                run_adapter,
                CancellationToken::new(),
                events,
                run_steer,
                run_runtime,
            )
            .await
        });

        adapter.started.notified().await;
        {
            let mut queue = steer.lock().await;
            queue.push(SteerEntry::user("st1", "改方向"));
        }
        runtime.generation_interrupt.notify_one();
        let outcome = handle.await.unwrap().unwrap();

        assert!(has_assistant_text(&outcome.items, "先答"));
        assert!(has_assistant_text(&outcome.items, "再答"));
        let seen = adapter.seen_users.lock().unwrap().clone();
        assert_eq!(seen, vec!["问".to_string(), "问|改方向".to_string()]);
    }

    #[tokio::test]
    async fn steer_before_tools_start_skips_tool_batch() {
        struct ToolThenHangAdapter {
            started: Arc<tokio::sync::Notify>,
            rounds: StdMutex<u32>,
            seen_users: StdMutex<Vec<String>>,
        }

        #[async_trait]
        impl ModelAdapter for ToolThenHangAdapter {
            async fn stream(
                &self,
                req: ModelRequest,
                cancel: CancellationToken,
            ) -> AppResult<BoxStream<'static, AppResult<StreamEvent>>> {
                let users = req
                    .items
                    .iter()
                    .filter_map(|item| match item {
                        Item::User { text } => Some(text.clone()),
                        _ => None,
                    })
                    .collect::<Vec<_>>();
                self.seen_users.lock().unwrap().push(users.join("|"));
                let round = {
                    let mut current = self.rounds.lock().unwrap();
                    *current += 1;
                    *current
                };
                if round == 1 {
                    let started = self.started.clone();
                    Ok(stream::once(async move {
                        started.notify_one();
                        Ok(tool_call_event())
                    })
                    .chain(stream::once(async move {
                        cancel.cancelled().await;
                        Ok(StreamEvent::Done {
                            stop_reason: StopReason::Cancelled,
                        })
                    }))
                    .boxed())
                } else {
                    Ok(stream::iter(vec![
                        Ok(StreamEvent::TextDelta("改完".into())),
                        Ok(StreamEvent::Done {
                            stop_reason: StopReason::Stop,
                        }),
                    ])
                    .boxed())
                }
            }
        }

        let adapter = Arc::new(ToolThenHangAdapter {
            started: Arc::new(tokio::sync::Notify::new()),
            rounds: StdMutex::new(0),
            seen_users: StdMutex::new(Vec::new()),
        });
        let steer = super::super::steer::new_queue();
        let runtime = RunContext::new(std::path::PathBuf::from("."));
        let (events, log) = sink();
        let run_adapter = adapter.clone();
        let run_steer = steer.clone();
        let run_runtime = runtime.clone();
        let handle = tokio::spawn(async move {
            run(
                AgentConfig::readonly_main_agent("deepseek", "deepseek-flash", false, None),
                vec![Item::User { text: "问".into() }],
                run_adapter,
                CancellationToken::new(),
                events,
                run_steer,
                run_runtime,
            )
            .await
        });

        adapter.started.notified().await;
        {
            let mut queue = steer.lock().await;
            queue.push(SteerEntry::user("st1", "先别读"));
        }
        runtime.generation_interrupt.notify_one();
        let outcome = handle.await.unwrap().unwrap();

        assert!(outcome.items.iter().any(|item| matches!(
            item,
            Item::ToolResult { output, is_error, .. }
                if output == "因插话中断，未执行该工具" && *is_error
        )));
        let seen = adapter.seen_users.lock().unwrap().clone();
        assert_eq!(seen, vec!["问".to_string(), "问|先别读".to_string()]);
        assert!(has_assistant_text(&outcome.items, "改完"));
        assert!(log
            .lock()
            .unwrap()
            .iter()
            .any(|line| line.contains("因插话中断，未执行该工具")));
    }

    struct SlowTool {
        started: Arc<tokio::sync::Notify>,
    }

    #[async_trait]
    impl crate::services::agent::tools::Tool for SlowTool {
        fn name(&self) -> &'static str {
            "slow_tool"
        }

        fn description(&self) -> &'static str {
            "测试用慢工具"
        }

        fn parameters(&self) -> serde_json::Value {
            serde_json::json!({ "type": "object", "properties": {} })
        }

        fn access(&self) -> crate::services::agent::tools::Access {
            crate::services::agent::tools::Access::ReadOnly
        }

        async fn run(
            &self,
            ctx: &crate::services::agent::tools::ToolContext,
            _args: serde_json::Value,
        ) -> crate::services::agent::tools::ToolOutput {
            self.started.notify_one();
            tokio::time::sleep(std::time::Duration::from_millis(250)).await;
            if ctx.cancel.is_cancelled() {
                return crate::services::agent::tools::ToolOutput::error(
                    "本轮已中断，工具执行已停止",
                );
            }
            crate::services::agent::tools::ToolOutput::ok("slow-done")
        }
    }

    #[tokio::test]
    async fn steer_during_tools_waits_for_batch() {
        let adapter = Arc::new(ScriptedAdapter {
            rounds: StdMutex::new(vec![
                vec![
                    StreamEvent::ToolCall {
                        id: "c1".into(),
                        name: "slow_tool".into(),
                        arguments: "{}".into(),
                    },
                    StreamEvent::Done {
                        stop_reason: StopReason::ToolCalls,
                    },
                ],
                vec![
                    StreamEvent::TextDelta("继续".into()),
                    StreamEvent::Done {
                        stop_reason: StopReason::Stop,
                    },
                ],
            ]),
            seen_users: StdMutex::new(Vec::new()),
        });
        let started = Arc::new(tokio::sync::Notify::new());
        let mut config =
            AgentConfig::readonly_main_agent("deepseek", "deepseek-flash", false, None);
        config.tool_set =
            crate::services::agent::tools::ToolSet::from_tools(vec![Arc::new(SlowTool {
                started: started.clone(),
            })]);
        let steer = super::super::steer::new_queue();
        let (events, _) = sink();
        let run_steer = steer.clone();
        let handle = tokio::spawn(async move {
            run(
                config,
                vec![Item::User { text: "问".into() }],
                adapter,
                CancellationToken::new(),
                events,
                run_steer,
                RunContext::new(std::path::PathBuf::from(".")),
            )
            .await
        });

        started.notified().await;
        {
            let mut queue = steer.lock().await;
            queue.push(SteerEntry::user("st1", "补充"));
        }
        let outcome = handle.await.unwrap().unwrap();
        assert!(outcome.items.iter().any(|item| matches!(
            item,
            Item::ToolResult { output, is_error, .. } if output == "slow-done" && !*is_error
        )));
        assert!(has_assistant_text(&outcome.items, "继续"));
        assert!(outcome
            .items
            .iter()
            .any(|item| matches!(item, Item::User { text } if text == "补充")));
    }

    #[tokio::test]
    async fn cancel_discards_queued_steer() {
        let adapter = Arc::new(HangAfterTextAdapter {
            started: Arc::new(tokio::sync::Notify::new()),
            rounds: StdMutex::new(0),
            seen_users: StdMutex::new(Vec::new()),
        });
        let steer = super::super::steer::new_queue();
        let cancel = CancellationToken::new();
        let runtime = RunContext::new(std::path::PathBuf::from("."));
        let (events, log) = sink();
        let run_adapter = adapter.clone();
        let run_steer = steer.clone();
        let run_cancel = cancel.clone();
        let handle = tokio::spawn(async move {
            run(
                AgentConfig::readonly_main_agent("deepseek", "deepseek-flash", false, None),
                vec![Item::User { text: "问".into() }],
                run_adapter,
                run_cancel,
                events,
                run_steer,
                runtime,
            )
            .await
        });

        adapter.started.notified().await;
        {
            let mut queue = steer.lock().await;
            queue.push(SteerEntry::user("st1", "不要带入"));
        }
        cancel.cancel();
        let outcome = handle.await.unwrap().unwrap();
        assert!(outcome.cancelled);
        assert!(!outcome
            .items
            .iter()
            .any(|item| matches!(item, Item::User { text } if text == "不要带入")));
        assert!(log
            .lock()
            .unwrap()
            .iter()
            .any(|line| line.contains("SteerDiscarded")));
    }

    #[tokio::test]
    async fn cancel_after_tool_batch_discards_queued_steer() {
        let adapter = Arc::new(ScriptedAdapter {
            rounds: StdMutex::new(vec![vec![
                StreamEvent::ToolCall {
                    id: "c1".into(),
                    name: "slow_tool".into(),
                    arguments: "{}".into(),
                },
                StreamEvent::Done {
                    stop_reason: StopReason::ToolCalls,
                },
            ]]),
            seen_users: StdMutex::new(Vec::new()),
        });
        let started = Arc::new(tokio::sync::Notify::new());
        let mut config =
            AgentConfig::readonly_main_agent("deepseek", "deepseek-flash", false, None);
        config.tool_set =
            crate::services::agent::tools::ToolSet::from_tools(vec![Arc::new(SlowTool {
                started: started.clone(),
            })]);
        let steer = super::super::steer::new_queue();
        let cancel = CancellationToken::new();
        let (events, log) = sink();
        let run_steer = steer.clone();
        let run_cancel = cancel.clone();
        let handle = tokio::spawn(async move {
            run(
                config,
                vec![Item::User { text: "问".into() }],
                adapter,
                run_cancel,
                events,
                run_steer,
                RunContext::new(std::path::PathBuf::from(".")),
            )
            .await
        });

        started.notified().await;
        {
            let mut queue = steer.lock().await;
            queue.push(SteerEntry::user("st1", "不要带入"));
        }
        cancel.cancel();
        let outcome = handle.await.unwrap().unwrap();
        assert!(outcome.cancelled);
        assert!(!outcome
            .items
            .iter()
            .any(|item| matches!(item, Item::User { text } if text == "不要带入")));
        assert!(log
            .lock()
            .unwrap()
            .iter()
            .any(|line| line.contains("SteerDiscarded")));
    }

    #[tokio::test]
    async fn cancel_before_final_inject_discards_queued_steer() {
        struct GateAfterStartAdapter {
            started: Arc<tokio::sync::Notify>,
            release: Arc<tokio::sync::Notify>,
        }

        #[async_trait]
        impl ModelAdapter for GateAfterStartAdapter {
            async fn stream(
                &self,
                _req: ModelRequest,
                _cancel: CancellationToken,
            ) -> AppResult<BoxStream<'static, AppResult<StreamEvent>>> {
                self.started.notify_one();
                self.release.notified().await;
                Ok(stream::iter(vec![
                    Ok(StreamEvent::TextDelta("先答".into())),
                    Ok(StreamEvent::Done {
                        stop_reason: StopReason::Stop,
                    }),
                ])
                .boxed())
            }
        }

        let started = Arc::new(tokio::sync::Notify::new());
        let release = Arc::new(tokio::sync::Notify::new());
        let adapter = Arc::new(GateAfterStartAdapter {
            started: started.clone(),
            release: release.clone(),
        });
        let steer = super::super::steer::new_queue();
        let cancel = CancellationToken::new();
        let (events, log) = sink();
        let run_steer = steer.clone();
        let run_cancel = cancel.clone();
        let handle = tokio::spawn(async move {
            run(
                AgentConfig::readonly_main_agent("deepseek", "deepseek-flash", false, None),
                vec![Item::User { text: "问".into() }],
                adapter,
                run_cancel,
                events,
                run_steer,
                RunContext::new(std::path::PathBuf::from(".")),
            )
            .await
        });

        started.notified().await;
        let mut held = steer.clone().lock_owned().await;
        release.notify_one();
        tokio::task::yield_now().await;
        cancel.cancel();
        held.push(SteerEntry::user("st1", "不要带入"));
        drop(held);
        let outcome = handle.await.unwrap().unwrap();
        assert!(outcome.cancelled);
        assert!(!outcome
            .items
            .iter()
            .any(|item| matches!(item, Item::User { text } if text == "不要带入")));
        assert!(log
            .lock()
            .unwrap()
            .iter()
            .any(|line| line.contains("SteerDiscarded")));
    }

    struct GateAfterStartAdapter {
        started: Arc<tokio::sync::Notify>,
        release: Arc<tokio::sync::Notify>,
        events: Vec<StreamEvent>,
        rounds: StdMutex<u32>,
        seen_users: StdMutex<Vec<String>>,
    }

    #[async_trait]
    impl ModelAdapter for GateAfterStartAdapter {
        async fn stream(
            &self,
            req: ModelRequest,
            _cancel: CancellationToken,
        ) -> AppResult<BoxStream<'static, AppResult<StreamEvent>>> {
            let users = req
                .items
                .iter()
                .filter_map(|item| match item {
                    Item::User { text } => Some(text.clone()),
                    _ => None,
                })
                .collect::<Vec<_>>();
            self.seen_users.lock().unwrap().push(users.join("|"));
            let round = {
                let mut current = self.rounds.lock().unwrap();
                *current += 1;
                *current
            };
            if round == 1 {
                self.started.notify_one();
                self.release.notified().await;
                Ok(stream::iter(self.events.clone().into_iter().map(Ok)).boxed())
            } else {
                Ok(stream::iter(vec![
                    Ok(StreamEvent::TextDelta("再答".into())),
                    Ok(StreamEvent::Done {
                        stop_reason: StopReason::Stop,
                    }),
                ])
                .boxed())
            }
        }
    }

    #[tokio::test]
    async fn last_turn_steer_does_not_truncate_final_answer() {
        let started = Arc::new(tokio::sync::Notify::new());
        let release = Arc::new(tokio::sync::Notify::new());
        let adapter = Arc::new(GateAfterStartAdapter {
            started: started.clone(),
            release: release.clone(),
            events: vec![
                StreamEvent::TextDelta("完整答复".into()),
                StreamEvent::Done {
                    stop_reason: StopReason::Stop,
                },
            ],
            rounds: StdMutex::new(0),
            seen_users: StdMutex::new(Vec::new()),
        });
        let mut config =
            AgentConfig::readonly_main_agent("deepseek", "deepseek-flash", false, None);
        config.max_turns = 1;
        let steer = super::super::steer::new_queue();
        let runtime = RunContext::new(std::path::PathBuf::from("."));
        let (events, log) = sink();
        let run_adapter = adapter.clone();
        let run_steer = steer.clone();
        let run_runtime = runtime.clone();
        let handle = tokio::spawn(async move {
            run(
                config,
                vec![Item::User { text: "问".into() }],
                run_adapter,
                CancellationToken::new(),
                events,
                run_steer,
                run_runtime,
            )
            .await
        });

        started.notified().await;
        {
            let mut queue = steer.lock().await;
            queue.push(SteerEntry::user("st-last", "不要截断"));
        }
        runtime.generation_interrupt.notify_one();
        release.notify_one();
        let outcome = handle.await.unwrap().unwrap();

        assert!(outcome.hit_max_turns);
        assert!(has_assistant_text(&outcome.items, "完整答复"));
        assert!(!outcome
            .items
            .iter()
            .any(|item| matches!(item, Item::User { text } if text == "不要截断")));
        assert_eq!(adapter.seen_users.lock().unwrap().len(), 1);
        let log = log.lock().unwrap().clone();
        assert!(log.iter().any(|line| line.contains("LimitReached")));
        assert!(log.iter().any(|line| line.contains("SteerDiscarded")));
    }

    struct RecordingTool {
        ran: Arc<AtomicBool>,
    }

    #[async_trait]
    impl crate::services::agent::tools::Tool for RecordingTool {
        fn name(&self) -> &'static str {
            "read_file"
        }

        fn description(&self) -> &'static str {
            "测试用记录工具"
        }

        fn parameters(&self) -> serde_json::Value {
            serde_json::json!({ "type": "object", "properties": {} })
        }

        fn access(&self) -> crate::services::agent::tools::Access {
            crate::services::agent::tools::Access::ReadOnly
        }

        async fn run(
            &self,
            _ctx: &crate::services::agent::tools::ToolContext,
            _args: serde_json::Value,
        ) -> crate::services::agent::tools::ToolOutput {
            self.ran.store(true, Ordering::SeqCst);
            crate::services::agent::tools::ToolOutput::ok("should-not-run")
        }
    }

    #[tokio::test]
    async fn steer_after_stream_before_tools_skips_batch() {
        let started = Arc::new(tokio::sync::Notify::new());
        let release = Arc::new(tokio::sync::Notify::new());
        let adapter = Arc::new(GateAfterStartAdapter {
            started: started.clone(),
            release: release.clone(),
            events: vec![
                tool_call_event(),
                StreamEvent::Done {
                    stop_reason: StopReason::ToolCalls,
                },
            ],
            rounds: StdMutex::new(0),
            seen_users: StdMutex::new(Vec::new()),
        });
        let ran = Arc::new(AtomicBool::new(false));
        let mut config =
            AgentConfig::readonly_main_agent("deepseek", "deepseek-flash", false, None);
        config.tool_set =
            crate::services::agent::tools::ToolSet::from_tools(vec![Arc::new(RecordingTool {
                ran: ran.clone(),
            })]);
        let steer = super::super::steer::new_queue();
        let (events, log) = sink();
        let run_steer = steer.clone();
        let handle = tokio::spawn(async move {
            run(
                config,
                vec![Item::User { text: "问".into() }],
                adapter.clone(),
                CancellationToken::new(),
                events,
                run_steer,
                RunContext::new(std::path::PathBuf::from(".")),
            )
            .await
        });

        started.notified().await;
        let mut held = steer.clone().lock_owned().await;
        release.notify_one();
        // 流已返回后循环会卡在队列检查上；此时入队的插话仍算工具尚未开始
        tokio::time::sleep(std::time::Duration::from_millis(30)).await;
        held.push(SteerEntry::user("st-gap", "先别读"));
        drop(held);
        let outcome = handle.await.unwrap().unwrap();

        assert!(!ran.load(Ordering::SeqCst));
        assert!(outcome.items.iter().any(|item| matches!(
            item,
            Item::ToolResult { output, is_error, .. }
                if output == "因插话中断，未执行该工具" && *is_error
        )));
        assert!(has_assistant_text(&outcome.items, "再答"));
        assert!(outcome
            .items
            .iter()
            .any(|item| matches!(item, Item::User { text } if text == "先别读")));
        assert!(log
            .lock()
            .unwrap()
            .iter()
            .any(|line| line.contains("因插话中断，未执行该工具")));
    }

    #[tokio::test]
    async fn steer_interrupt_keeps_delta_ready_together_with_interrupt() {
        struct BothReadyAdapter {
            started: Arc<tokio::sync::Notify>,
            armed: Arc<AtomicBool>,
            waker: Arc<StdMutex<Option<std::task::Waker>>>,
            rounds: StdMutex<u32>,
            seen_users: StdMutex<Vec<String>>,
        }

        #[async_trait]
        impl ModelAdapter for BothReadyAdapter {
            async fn stream(
                &self,
                req: ModelRequest,
                cancel: CancellationToken,
            ) -> AppResult<BoxStream<'static, AppResult<StreamEvent>>> {
                let users = req
                    .items
                    .iter()
                    .filter_map(|item| match item {
                        Item::User { text } => Some(text.clone()),
                        _ => None,
                    })
                    .collect::<Vec<_>>();
                self.seen_users.lock().unwrap().push(users.join("|"));
                let round = {
                    let mut current = self.rounds.lock().unwrap();
                    *current += 1;
                    *current
                };
                if round == 1 {
                    let started = self.started.clone();
                    let armed = self.armed.clone();
                    let waker = self.waker.clone();
                    let mut emitted = false;
                    Ok(stream::poll_fn(move |cx| {
                        if emitted {
                            return std::task::Poll::Ready(None);
                        }
                        if !armed.load(Ordering::SeqCst) {
                            *waker.lock().unwrap() = Some(cx.waker().clone());
                            started.notify_one();
                            return std::task::Poll::Pending;
                        }
                        emitted = true;
                        std::task::Poll::Ready(Some(Ok(StreamEvent::TextDelta("先答".into()))))
                    })
                    .chain(stream::once(async move {
                        cancel.cancelled().await;
                        Ok(StreamEvent::Done {
                            stop_reason: StopReason::Cancelled,
                        })
                    }))
                    .boxed())
                } else {
                    Ok(stream::iter(vec![
                        Ok(StreamEvent::TextDelta("再答".into())),
                        Ok(StreamEvent::Done {
                            stop_reason: StopReason::Stop,
                        }),
                    ])
                    .boxed())
                }
            }
        }

        let adapter = Arc::new(BothReadyAdapter {
            started: Arc::new(tokio::sync::Notify::new()),
            armed: Arc::new(AtomicBool::new(false)),
            waker: Arc::new(StdMutex::new(None)),
            rounds: StdMutex::new(0),
            seen_users: StdMutex::new(Vec::new()),
        });
        let steer = super::super::steer::new_queue();
        let runtime = RunContext::new(std::path::PathBuf::from("."));
        let (events, _) = sink();
        let run_adapter = adapter.clone();
        let run_steer = steer.clone();
        let run_runtime = runtime.clone();
        let handle = tokio::spawn(async move {
            run(
                AgentConfig::readonly_main_agent("deepseek", "deepseek-flash", false, None),
                vec![Item::User { text: "问".into() }],
                run_adapter,
                CancellationToken::new(),
                events,
                run_steer,
                run_runtime,
            )
            .await
        });

        adapter.started.notified().await;
        {
            let mut queue = steer.lock().await;
            queue.push(SteerEntry::user("st1", "改方向"));
        }
        runtime.generation_interrupt.notify_one();
        adapter.armed.store(true, Ordering::SeqCst);
        if let Some(waker) = adapter.waker.lock().unwrap().take() {
            waker.wake();
        }
        let outcome = handle.await.unwrap().unwrap();

        assert!(has_assistant_text(&outcome.items, "先答"));
        assert!(has_assistant_text(&outcome.items, "再答"));
        let seen = adapter.seen_users.lock().unwrap().clone();
        assert_eq!(seen, vec!["问".to_string(), "问|改方向".to_string()]);
    }

    #[tokio::test]
    async fn late_interrupt_after_steer_already_in_request_does_not_restart() {
        let started = Arc::new(tokio::sync::Notify::new());
        let release = Arc::new(tokio::sync::Notify::new());
        let adapter = Arc::new(GateAfterStartAdapter {
            started: started.clone(),
            release: release.clone(),
            events: vec![
                StreamEvent::TextDelta("已带上插话".into()),
                StreamEvent::Done {
                    stop_reason: StopReason::Stop,
                },
            ],
            rounds: StdMutex::new(0),
            seen_users: StdMutex::new(Vec::new()),
        });
        let steer = super::super::steer::new_queue();
        let held = steer.clone().lock_owned().await;
        let runtime = RunContext::new(std::path::PathBuf::from("."));
        let (events, _) = sink();
        let run_adapter = adapter.clone();
        let run_steer = steer.clone();
        let run_runtime = runtime.clone();
        let handle = tokio::spawn(async move {
            run(
                AgentConfig::readonly_main_agent("deepseek", "deepseek-flash", false, None),
                vec![Item::User { text: "问".into() }],
                run_adapter,
                CancellationToken::new(),
                events,
                run_steer,
                run_runtime,
            )
            .await
        });

        // 卡住 open/drain 之前入队，保证第一条请求已经带上插话
        let mut held = held;
        held.push(SteerEntry::user("st1", "改方向"));
        drop(held);
        started.notified().await;
        runtime.generation_interrupt.notify_one();
        release.notify_one();
        let outcome = handle.await.unwrap().unwrap();

        let seen = adapter.seen_users.lock().unwrap().clone();
        assert_eq!(seen, vec!["问|改方向".to_string()]);
        assert!(has_assistant_text(&outcome.items, "已带上插话"));
        assert!(!outcome.hit_max_turns);
    }

    #[tokio::test]
    async fn steer_arriving_after_drain_still_interrupts_generation() {
        let started = Arc::new(tokio::sync::Notify::new());
        let release = Arc::new(tokio::sync::Notify::new());
        let adapter = Arc::new(GateAfterStartAdapter {
            started: started.clone(),
            release: release.clone(),
            events: vec![
                StreamEvent::TextDelta("先答".into()),
                StreamEvent::Done {
                    stop_reason: StopReason::Stop,
                },
            ],
            rounds: StdMutex::new(0),
            seen_users: StdMutex::new(Vec::new()),
        });
        let steer = super::super::steer::new_queue();
        let held = steer.clone().lock_owned().await;
        let runtime = RunContext::new(std::path::PathBuf::from("."));
        let (events, _) = sink();
        let run_adapter = adapter.clone();
        let run_steer = steer.clone();
        let run_runtime = runtime.clone();
        let handle = tokio::spawn(async move {
            run(
                AgentConfig::readonly_main_agent("deepseek", "deepseek-flash", false, None),
                vec![Item::User { text: "问".into() }],
                run_adapter,
                CancellationToken::new(),
                events,
                run_steer,
                run_runtime,
            )
            .await
        });

        let mut held = held;
        held.push(SteerEntry::user("st1", "先补充"));
        drop(held);
        started.notified().await;
        {
            let mut queue = steer.lock().await;
            queue.push(SteerEntry::user("st2", "再纠正"));
        }
        runtime.generation_interrupt.notify_one();
        release.notify_one();
        let outcome = handle.await.unwrap().unwrap();

        let seen = adapter.seen_users.lock().unwrap().clone();
        assert_eq!(
            seen,
            vec!["问|先补充".to_string(), "问|先补充|再纠正".to_string()]
        );
        assert!(has_assistant_text(&outcome.items, "再答"));
    }

    #[tokio::test]
    async fn outside_read_emits_tool_started_before_approval_and_resumes() {
        use crate::dto::agent::{AgentEventDto, ApprovalDecision};
        let workspace = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        let outside_file = outside.path().join("note.txt");
        std::fs::write(&outside_file, "outside-ok").unwrap();

        let adapter = Arc::new(ScriptedAdapter {
            rounds: StdMutex::new(vec![
                vec![StreamEvent::ToolCall {
                    id: "c1".into(),
                    name: "read_file".into(),
                    arguments: serde_json::json!({ "path": outside_file.to_string_lossy() })
                        .to_string(),
                }],
                vec![
                    StreamEvent::TextDelta("读完".into()),
                    StreamEvent::Done {
                        stop_reason: StopReason::Stop,
                    },
                ],
            ]),
            seen_users: StdMutex::new(Vec::new()),
        });
        let broker = Arc::new(InteractionBroker::new());
        let broker_emit = broker.clone();
        let log = Arc::new(StdMutex::new(Vec::<String>::new()));
        let log_clone = log.clone();
        let events = EventSink::main(
            "s1",
            Arc::new(move |event| match &event {
                AgentEventDto::ToolStarted { call_id, .. } => {
                    log_clone.lock().unwrap().push(format!("started:{call_id}"));
                }
                AgentEventDto::ApprovalRequired { call_id, .. } => {
                    log_clone
                        .lock()
                        .unwrap()
                        .push(format!("approval:{call_id}"));
                    broker_emit
                        .respond_approval(call_id, ApprovalDecision::Allow)
                        .unwrap();
                }
                AgentEventDto::ToolFinished { call_id, .. } => {
                    log_clone
                        .lock()
                        .unwrap()
                        .push(format!("finished:{call_id}"));
                }
                _ => {}
            }),
        );
        let mut config =
            AgentConfig::readonly_main_agent("deepseek", "deepseek-flash", false, None);
        config.max_turns = 4;
        let runtime = RunContext::new(workspace.path().to_path_buf())
            .with_workspace("w".into())
            .with_paths(Arc::new(AgentPaths::isolated()))
            .with_outside(Arc::new(OutsideAccess::new()))
            .with_interaction(broker);
        let outcome = run(
            config,
            vec![Item::User {
                text: "读区外文件".into(),
            }],
            adapter,
            CancellationToken::new(),
            events,
            super::super::steer::new_queue(),
            runtime,
        )
        .await
        .unwrap();
        assert!(has_assistant_text(&outcome.items, "读完"));
        assert!(outcome.items.iter().any(|item| matches!(
            item,
            Item::ToolResult { output, is_error: false, .. } if output.contains("outside-ok")
        )));
        let log = log.lock().unwrap().clone();
        assert_eq!(
            log,
            vec![
                "started:c1".to_string(),
                "approval:c1".to_string(),
                "finished:c1".to_string()
            ]
        );
        let call = outcome
            .flags
            .iter()
            .find(|flag| matches!(&flag.item, Item::ToolCall { id, .. } if id == "c1"))
            .expect("应留下区外读取调用");
        assert_eq!(
            call.approval_status,
            Some(crate::dto::agent::ApprovalStatusDto::Allowed)
        );
        assert!(call.approval.is_some());
        let started = call.started_at.expect("批准后应记下执行开始");
        let ended = call.ended_at.expect("完成后应记下执行结束");
        assert!(ended >= started);
    }

    #[tokio::test]
    async fn shell_timeout_skips_later_calls_without_tool_events() {
        use crate::dto::agent::{AgentEventDto, ApprovalDecision};
        let workspace = tempfile::tempdir().unwrap();
        std::fs::write(workspace.path().join("a.txt"), "x").unwrap();
        let command = if cfg!(windows) {
            "Start-Sleep -Seconds 5"
        } else {
            "sleep 5"
        };
        let adapter = Arc::new(ScriptedAdapter {
            rounds: StdMutex::new(vec![
                vec![
                    StreamEvent::ToolCall {
                        id: "c1".into(),
                        name: "run_shell".into(),
                        arguments: serde_json::json!({
                            "command": command,
                            "timeout_seconds": 1
                        })
                        .to_string(),
                    },
                    StreamEvent::ToolCall {
                        id: "c2".into(),
                        name: "read_file".into(),
                        arguments: r#"{"path":"a.txt"}"#.into(),
                    },
                ],
                vec![
                    StreamEvent::TextDelta("结束".into()),
                    StreamEvent::Done {
                        stop_reason: StopReason::Stop,
                    },
                ],
            ]),
            seen_users: StdMutex::new(Vec::new()),
        });
        let broker = Arc::new(InteractionBroker::new());
        let broker_emit = broker.clone();
        let log = Arc::new(StdMutex::new(Vec::<String>::new()));
        let log_clone = log.clone();
        let events = EventSink::main(
            "s1",
            Arc::new(move |event| match event {
                AgentEventDto::ToolStarted { call_id, .. } => {
                    log_clone.lock().unwrap().push(format!("started:{call_id}"));
                }
                AgentEventDto::ApprovalRequired { call_id, .. } => {
                    log_clone
                        .lock()
                        .unwrap()
                        .push(format!("approval:{call_id}"));
                    let _ = broker_emit.respond_approval(&call_id, ApprovalDecision::Allow);
                }
                AgentEventDto::ToolFinished { call_id, .. } => {
                    log_clone
                        .lock()
                        .unwrap()
                        .push(format!("finished:{call_id}"));
                }
                _ => {}
            }),
        );
        let mut config =
            AgentConfig::main_agent("deepseek", "deepseek-flash", false, None, RunMode::Execute);
        config.max_turns = 4;
        let runtime = RunContext::new(workspace.path().to_path_buf())
            .with_workspace("w".into())
            .with_paths(Arc::new(AgentPaths::isolated()))
            .with_outside(Arc::new(OutsideAccess::new()))
            .with_interaction(broker);
        let outcome = run(
            config,
            vec![Item::User { text: "跑".into() }],
            adapter,
            CancellationToken::new(),
            events,
            super::super::steer::new_queue(),
            runtime,
        )
        .await
        .unwrap();
        assert!(has_assistant_text(&outcome.items, "结束"));
        let results: Vec<_> = outcome
            .items
            .iter()
            .filter_map(|item| match item {
                Item::ToolResult {
                    call_id,
                    output,
                    is_error,
                } => Some((call_id.as_str(), output.as_str(), *is_error)),
                _ => None,
            })
            .collect();
        assert_eq!(results.len(), 2);
        assert_eq!(results[0].0, "c1");
        assert!(results[0].2 && results[0].1.contains("超时"));
        assert_eq!(results[1].0, "c2");
        assert!(results[1].2 && results[1].1.contains("未执行"));
        let log = log.lock().unwrap().clone();
        assert_eq!(
            log,
            vec![
                "started:c1".to_string(),
                "approval:c1".to_string(),
                "finished:c1".to_string()
            ]
        );
    }

    #[tokio::test]
    async fn steer_during_approval_injects_after_batch_and_continues() {
        use crate::dto::agent::{AgentEventDto, ApprovalDecision};
        let workspace = tempfile::tempdir().unwrap();
        let command = if cfg!(windows) {
            "Write-Output approved"
        } else {
            "printf approved"
        };
        let adapter = Arc::new(ScriptedAdapter {
            rounds: StdMutex::new(vec![
                vec![
                    StreamEvent::ToolCall {
                        id: "c1".into(),
                        name: "run_shell".into(),
                        arguments: serde_json::json!({
                            "command": command,
                            "timeout_seconds": 30
                        })
                        .to_string(),
                    },
                    StreamEvent::Done {
                        stop_reason: StopReason::ToolCalls,
                    },
                ],
                vec![
                    StreamEvent::TextDelta("已停下，等你决定。".into()),
                    StreamEvent::Done {
                        stop_reason: StopReason::Stop,
                    },
                ],
            ]),
            seen_users: StdMutex::new(Vec::new()),
        });
        let broker = Arc::new(InteractionBroker::new());
        let approval_call = Arc::new(StdMutex::new(None::<String>));
        let approval_clone = approval_call.clone();
        let events = EventSink::main(
            "s1",
            Arc::new(move |event| {
                if let AgentEventDto::ApprovalRequired { call_id, .. } = event {
                    *approval_clone.lock().unwrap() = Some(call_id);
                }
            }),
        );
        let mut config =
            AgentConfig::main_agent("deepseek", "deepseek-flash", false, None, RunMode::Execute);
        config.max_turns = 4;
        let runtime = RunContext::new(workspace.path().to_path_buf())
            .with_workspace("w".into())
            .with_paths(Arc::new(AgentPaths::isolated()))
            .with_outside(Arc::new(OutsideAccess::new()))
            .with_interaction(broker.clone());
        let steer = super::super::steer::new_queue();
        let run_steer = steer.clone();
        let handle = tokio::spawn(async move {
            run(
                config,
                vec![Item::User {
                    text: "看一下路径".into(),
                }],
                adapter,
                CancellationToken::new(),
                events,
                run_steer,
                runtime,
            )
            .await
        });

        let call_id = tokio::time::timeout(std::time::Duration::from_secs(5), async {
            loop {
                if let Some(call_id) = approval_call.lock().unwrap().clone() {
                    break call_id;
                }
                tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("应进入审批等待");
        {
            let mut queue = steer.lock().await;
            queue.push(SteerEntry::user("st1", "先停一下，等我决定"));
            queue.push(SteerEntry::user("st2", "先停一下，等我决定"));
        }
        broker
            .respond_approval(&call_id, ApprovalDecision::Allow)
            .unwrap();
        let outcome = handle.await.unwrap().unwrap();
        let users: Vec<_> = outcome
            .items
            .iter()
            .filter_map(|item| match item {
                Item::User { text } => Some(text.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(
            users,
            vec!["看一下路径", "先停一下，等我决定", "先停一下，等我决定"]
        );
        assert!(has_assistant_text(&outcome.items, "已停下，等你决定。"));
    }

    #[tokio::test]
    async fn ask_question_persists_parsed_questions_for_history() {
        use crate::dto::agent::{AgentEventDto, QuestionAnswerDto};
        let workspace = tempfile::tempdir().unwrap();
        let adapter = Arc::new(ScriptedAdapter {
            rounds: StdMutex::new(vec![
                vec![StreamEvent::ToolCall {
                    id: "q1".into(),
                    name: "ask_question".into(),
                    arguments: serde_json::json!({
                        "questions": [{
                            "question": "选哪个",
                            "options": [
                                { "label": "甲", "recommended": false },
                                { "label": "乙", "recommended": true }
                            ]
                        }]
                    })
                    .to_string(),
                }],
                vec![
                    StreamEvent::TextDelta("已记下".into()),
                    StreamEvent::Done {
                        stop_reason: StopReason::Stop,
                    },
                ],
            ]),
            seen_users: StdMutex::new(Vec::new()),
        });
        let broker = Arc::new(InteractionBroker::new());
        let broker_emit = broker.clone();
        let events = EventSink::main(
            "s1",
            Arc::new(move |event| {
                if let AgentEventDto::QuestionRequired { call_id, .. } = event {
                    broker_emit
                        .respond_answer(
                            &call_id,
                            vec![QuestionAnswerDto {
                                question_index: 0,
                                selected: vec![0],
                                other: None,
                                skipped: false,
                            }],
                        )
                        .unwrap();
                }
            }),
        );
        let mut config =
            AgentConfig::main_agent("deepseek", "deepseek-flash", false, None, RunMode::Execute);
        config.max_turns = 4;
        let runtime = RunContext::new(workspace.path().to_path_buf())
            .with_workspace("w".into())
            .with_paths(Arc::new(AgentPaths::isolated()))
            .with_outside(Arc::new(OutsideAccess::new()))
            .with_interaction(broker);
        let outcome = run(
            config,
            vec![Item::User {
                text: "问问".into(),
            }],
            adapter,
            CancellationToken::new(),
            events,
            super::super::steer::new_queue(),
            runtime,
        )
        .await
        .unwrap();
        let call = outcome
            .flags
            .iter()
            .find(|flag| matches!(&flag.item, Item::ToolCall { id, .. } if id == "q1"))
            .expect("应留下提问调用");
        let questions = call.questions.as_ref().expect("应落下解析后的题目");
        assert_eq!(questions[0].options[0].label, "乙");
        assert!(questions[0].options[0].recommended);
        assert_eq!(questions[0].options[1].label, "甲");
    }
}
