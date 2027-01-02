//! 会话与库同步：加载、追加条目、写计划与用量。

use super::config::MAIN_AGENT_ID;
use super::persist::{
    decode_payload, encode_payload, item_kind, live_from_row, now_millis, page_turns, LiveItem,
    StoredItem, HISTORY_PAGE_TURNS,
};
use super::plan::PlanRecord;
use crate::db::items::{list_items, replace_agent_items, ItemRow};
use crate::db::manager::DbManager;
use crate::db::plans::{
    get_plan, list_plans_by_session, revert_running_plans, upsert_plan, PlanRow,
};
use crate::db::sessions::{
    get_session, get_session_by_workspace, insert_session_if_absent, update_session_prefs,
    update_session_title, SessionPrefsUpdate, SessionRow,
};
use crate::db::usage::{insert_usage, list_usage, UsageRow};
use crate::dto::agent::{
    AgentItemDto, AgentItemPageDto, AgentSessionDto, AgentUsageDto, OccupancyDto,
    PendingApprovalDto, PendingQuestionDto, PlanStatus, RunMode, UsageTotalsDto,
};
use crate::error::{AppError, AppResult};
use crate::services::llm::Item;

fn mode_to_str(mode: RunMode) -> &'static str {
    match mode {
        RunMode::Execute => "execute",
        RunMode::Ask => "ask",
        RunMode::Plan => "plan",
    }
}

fn mode_from_str(value: &str) -> RunMode {
    match value {
        "ask" => RunMode::Ask,
        "plan" => RunMode::Plan,
        _ => RunMode::Execute,
    }
}

fn status_to_str(status: PlanStatus) -> &'static str {
    match status {
        PlanStatus::Pending => "pending",
        PlanStatus::Running => "running",
        PlanStatus::Completed => "completed",
        PlanStatus::Discarded => "discarded",
    }
}

fn status_from_str(value: &str) -> PlanStatus {
    match value {
        "running" => PlanStatus::Running,
        "completed" => PlanStatus::Completed,
        "discarded" => PlanStatus::Discarded,
        _ => PlanStatus::Pending,
    }
}

/// 取得或创建工作区会话。并发首次打开时靠唯一约束合并成同一行。
pub async fn get_or_create_session(db: &DbManager, workspace_id: &str) -> AppResult<SessionRow> {
    let pool = db.get_pool_or_connect().await?;
    if let Some(row) = get_session_by_workspace(&pool, workspace_id).await? {
        return Ok(row);
    }
    let now = now_millis();
    let row = SessionRow {
        id: uuid::Uuid::new_v4().to_string(),
        workspace_id: workspace_id.to_string(),
        provider_id: None,
        model: None,
        mode: "execute".into(),
        reasoning_enabled: 1,
        reasoning_effort: Some("high".into()),
        title: None,
        created_at: now,
        updated_at: now,
    };
    insert_session_if_absent(&pool, &row).await?;
    get_session_by_workspace(&pool, workspace_id)
        .await?
        .ok_or_else(|| AppError::Config("创建会话后未能读回记录".into()))
}

pub async fn load_session_by_workspace(
    db: &DbManager,
    workspace_id: &str,
) -> AppResult<Option<SessionRow>> {
    let pool = db.get_pool_or_connect().await?;
    Ok(get_session_by_workspace(&pool, workspace_id).await?)
}

pub async fn load_session_row(db: &DbManager, session_id: &str) -> AppResult<Option<SessionRow>> {
    let pool = db.get_pool_or_connect().await?;
    Ok(get_session(&pool, session_id).await?)
}

pub async fn save_session_prefs(
    db: &DbManager,
    session_id: &str,
    provider_id: Option<&str>,
    model: Option<&str>,
    mode: RunMode,
    reasoning_enabled: bool,
    reasoning_effort: Option<&str>,
) -> AppResult<()> {
    let pool = db.get_pool_or_connect().await?;
    update_session_prefs(
        &pool,
        session_id,
        SessionPrefsUpdate {
            provider_id,
            model,
            mode: mode_to_str(mode),
            reasoning_enabled,
            reasoning_effort,
            updated_at: now_millis(),
        },
    )
    .await?;
    Ok(())
}

/// 保存会话页头标题
pub async fn save_session_title(db: &DbManager, session_id: &str, title: &str) -> AppResult<()> {
    let pool = db.get_pool_or_connect().await?;
    update_session_title(&pool, session_id, title, now_millis()).await?;
    Ok(())
}

pub fn session_dto(
    row: &SessionRow,
    current_plan: Option<crate::dto::agent::PlanDto>,
    active_turn: Option<u32>,
    last_turn: u32,
    pending_approval: Option<PendingApprovalDto>,
    pending_question: Option<PendingQuestionDto>,
) -> AgentSessionDto {
    AgentSessionDto {
        id: row.id.clone(),
        workspace_id: row.workspace_id.clone(),
        provider_id: row.provider_id.clone(),
        model: row.model.clone(),
        mode: mode_from_str(&row.mode),
        reasoning_enabled: row.reasoning_enabled != 0,
        reasoning_effort: row.reasoning_effort.clone(),
        title: row.title.clone().filter(|value| !value.trim().is_empty()),
        current_plan,
        active_turn,
        last_turn,
        pending_approval,
        pending_question,
    }
}

/// 进程重启后把仍标成执行中的计划收回待执行
pub async fn revert_idle_running_plans(db: &DbManager, session_id: &str) -> AppResult<()> {
    let pool = db.get_pool_or_connect().await?;
    revert_running_plans(&pool, session_id, now_millis()).await?;
    Ok(())
}

/// 从库重建条目
pub async fn load_live_items(db: &DbManager, session_id: &str) -> AppResult<Vec<LiveItem>> {
    let pool = db.get_pool_or_connect().await?;
    let rows = list_items(&pool, session_id, MAIN_AGENT_ID).await?;
    Ok(rows.iter().filter_map(live_from_row).collect())
}

/// 按内存顺序重写该会话条目，保证 seq、kind、turn_id 与 payload 一致
pub async fn sync_items(
    db: &DbManager,
    session_id: &str,
    items: &[Item],
    flags: &[StoredItem],
    turn_ids: &[u32],
) -> AppResult<Vec<LiveItem>> {
    let pool = db.get_pool_or_connect().await?;
    // 整表重写时按条目身份沿用原写入时间和行 id，避免上下文插入后 seq 错位
    let previous: std::collections::HashMap<String, (i64, String)> =
        list_items(&pool, session_id, MAIN_AGENT_ID)
            .await?
            .into_iter()
            .filter_map(|row| {
                let stored = decode_payload(&row.payload).ok()?;
                let item_id = if stored.item_id.is_empty() {
                    row.id.clone()
                } else {
                    stored.item_id
                };
                Some((item_id, (row.created_at, row.id)))
            })
            .collect();
    let mut rows = Vec::new();
    let mut live = Vec::new();
    for (index, item) in items.iter().enumerate() {
        let stored = flags
            .get(index)
            .cloned()
            .unwrap_or_else(|| StoredItem::from_item(item.clone()));
        let mut stored = stored;
        stored.item = item.clone();
        stored.ensure_item_id("");
        let payload = encode_payload(&stored).map_err(|err| AppError::Config(err.to_string()))?;
        let turn_id = turn_ids.get(index).copied().unwrap_or(0);
        let seq = (index as i64) + 1;
        let (created_at, row_id) = previous
            .get(&stored.item_id)
            .cloned()
            .unwrap_or_else(|| (now_millis(), uuid::Uuid::new_v4().to_string()));
        rows.push(ItemRow {
            id: row_id,
            session_id: session_id.to_string(),
            agent_id: MAIN_AGENT_ID.to_string(),
            parent_agent_id: None,
            seq,
            turn_id: turn_id as i64,
            kind: item_kind(item).to_string(),
            payload,
            created_at,
        });
        live.push(LiveItem {
            seq,
            turn_id,
            stored,
            created_at,
        });
    }
    replace_agent_items(&pool, session_id, MAIN_AGENT_ID, &rows).await?;
    Ok(live)
}

pub fn items_from_live(live: &[LiveItem]) -> Vec<Item> {
    live.iter().map(|item| item.stored.item.clone()).collect()
}

pub async fn list_item_page(
    db: &DbManager,
    session_id: &str,
    before_seq: Option<i64>,
) -> AppResult<AgentItemPageDto> {
    let live = load_live_items(db, session_id).await?;
    let page = page_turns(&live, before_seq, HISTORY_PAGE_TURNS);
    let has_more = page.first().is_some_and(|first| {
        live.iter()
            .any(|item| item.seq < first.seq && item.turn_id > 0)
    });
    Ok(AgentItemPageDto {
        items: page.iter().map(item_dto).collect(),
        has_more,
        history_seq: 0,
        active_turn: None,
        queued_steers: Vec::new(),
    })
}

fn item_dto(live: &LiveItem) -> AgentItemDto {
    let stored = &live.stored;
    let mut dto = AgentItemDto {
        seq: live.seq,
        turn_id: live.turn_id,
        kind: item_kind(&stored.item).to_string(),
        text: None,
        call_id: None,
        name: None,
        arguments: None,
        output: None,
        is_error: None,
        hidden: stored.hidden,
        ends_question: stored.ends_question,
        waiting_approval: stored.waiting_approval,
        steer_id: stored.steer_id.clone(),
        created_at: live.created_at,
        started_at: stored.started_at,
        ended_at: stored.ended_at,
        questions: stored.questions.clone(),
        question_answers: stored.question_answers.clone(),
        question_ended_by_message: Some(stored.question_ended_by_message),
        approval: stored.approval.clone(),
        approval_status: stored.approval_status,
        limit_reached: stored.limit_reached.then_some(true),
    };
    match &stored.item {
        Item::System { text } | Item::User { text } | Item::AssistantText { text } => {
            dto.text = Some(text.clone());
        }
        Item::Reasoning { text, .. } => {
            dto.text = text.clone();
        }
        Item::ToolCall {
            id,
            name,
            arguments,
        } => {
            dto.call_id = Some(id.clone());
            dto.name = Some(name.clone());
            dto.arguments = Some(arguments.clone());
        }
        Item::ToolResult {
            call_id,
            output,
            is_error,
        } => {
            dto.call_id = Some(call_id.clone());
            dto.output = Some(output.clone());
            dto.is_error = Some(*is_error);
        }
    }
    dto
}

pub async fn save_plan(db: &DbManager, record: &PlanRecord) -> AppResult<()> {
    let pool = db.get_pool_or_connect().await?;
    let now = now_millis();
    let existing = get_plan(&pool, &record.id).await?;
    let created_at = existing.map(|row| row.created_at).unwrap_or(now);
    upsert_plan(
        &pool,
        &PlanRow {
            id: record.id.clone(),
            session_id: record.session_id.clone(),
            agent_id: MAIN_AGENT_ID.to_string(),
            workspace_id: record.workspace_id.clone(),
            title: record.title.clone(),
            summary: record.summary.clone(),
            status: status_to_str(record.status).to_string(),
            submitted: if record.submitted { 1 } else { 0 },
            submitted_hash: record.submitted_hash.clone(),
            created_at,
            updated_at: now,
        },
    )
    .await?;
    Ok(())
}

pub async fn load_plan_rows(db: &DbManager, session_id: &str) -> AppResult<Vec<PlanRow>> {
    let pool = db.get_pool_or_connect().await?;
    revert_running_plans(&pool, session_id, now_millis()).await?;
    Ok(list_plans_by_session(&pool, session_id).await?)
}

pub fn plan_status(row: &PlanRow) -> PlanStatus {
    status_from_str(&row.status)
}

/// 一次模型请求的用量与占用
pub struct UsageEvent<'a> {
    pub session_id: &'a str,
    pub turn_id: u32,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cache_hit_tokens: Option<u64>,
    pub cache_miss_tokens: Option<u64>,
    pub occupancy: &'a OccupancyDto,
}

pub async fn save_usage(db: &DbManager, event: UsageEvent<'_>) -> AppResult<()> {
    let pool = db.get_pool_or_connect().await?;
    insert_usage(
        &pool,
        &UsageRow {
            id: uuid::Uuid::new_v4().to_string(),
            session_id: event.session_id.to_string(),
            agent_id: MAIN_AGENT_ID.to_string(),
            turn_id: event.turn_id as i64,
            input_tokens: event.input_tokens as i64,
            output_tokens: event.output_tokens as i64,
            cache_hit_tokens: event.cache_hit_tokens.map(|value| value as i64),
            cache_miss_tokens: event.cache_miss_tokens.map(|value| value as i64),
            occupancy: serde_json::to_string(event.occupancy)
                .map_err(|err| AppError::Config(err.to_string()))?,
            created_at: now_millis(),
        },
    )
    .await?;
    Ok(())
}

pub async fn usage_dto(
    db: &DbManager,
    session_id: &str,
    context_window: Option<u64>,
) -> AppResult<AgentUsageDto> {
    let pool = db.get_pool_or_connect().await?;
    let rows = list_usage(&pool, session_id, MAIN_AGENT_ID).await?;
    let mut totals = UsageTotalsDto {
        input_tokens: 0,
        output_tokens: 0,
        cache_hit_tokens: None,
        cache_miss_tokens: None,
    };
    let mut saw_cache = false;
    let mut hit = 0u64;
    let mut miss = 0u64;
    for row in &rows {
        totals.input_tokens += row.input_tokens as u64;
        totals.output_tokens += row.output_tokens as u64;
        if let (Some(cache_hit), Some(cache_miss)) = (row.cache_hit_tokens, row.cache_miss_tokens) {
            saw_cache = true;
            hit += cache_hit as u64;
            miss += cache_miss as u64;
        }
    }
    if saw_cache {
        totals.cache_hit_tokens = Some(hit);
        totals.cache_miss_tokens = Some(miss);
    }
    let last = rows.last();
    let occupancy = last.and_then(|row| serde_json::from_str::<OccupancyDto>(&row.occupancy).ok());
    Ok(AgentUsageDto {
        input_tokens: last.map(|row| row.input_tokens as u64),
        context_window,
        occupancy,
        totals,
    })
}

pub async fn delete_session_data(db: &DbManager, session_id: &str) -> AppResult<()> {
    let pool = db.get_pool_or_connect().await?;
    crate::db::usage::delete_usage_by_session(&pool, session_id).await?;
    crate::db::items::delete_items_by_session(&pool, session_id).await?;
    crate::db::plans::delete_plans_by_session(&pool, session_id).await?;
    crate::db::sessions::delete_session(&pool, session_id).await?;
    Ok(())
}

/// 在同一事务里删除会话及其用量、条目与计划
pub async fn delete_session_data_on(
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    session_id: &str,
) -> AppResult<()> {
    crate::db::usage::delete_usage_by_session_on(&mut **tx, session_id).await?;
    crate::db::items::delete_items_by_session_on(&mut **tx, session_id).await?;
    crate::db::plans::delete_plans_by_session_on(&mut **tx, session_id).await?;
    crate::db::sessions::delete_session_on(&mut **tx, session_id).await?;
    Ok(())
}
