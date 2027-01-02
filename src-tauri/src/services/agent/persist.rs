//! 会话落库：条目编解码、按轮分页、占用估算与 AGENTS.md 读取。

use std::path::Path;

use chrono::Utc;
use serde::{Deserialize, Serialize};

use super::context::{
    CURRENT_MODE_PREFIX, ENVIRONMENT_CONTEXT_PREFIX, PLAN_CONTEXT_PREFIX,
    PLAN_UPDATE_CONTEXT_PREFIX, WORKSPACE_CONTEXT_PREFIX,
};
use super::tools::sensitive::{check_path, Intent};
use crate::db::items::ItemRow;
use crate::dto::agent::{
    ApprovalDto, ApprovalStatusDto, OccupancyDto, QuestionAnswerDto, QuestionDto,
};
use crate::services::llm::{Item, ToolDefinition};

/// 当前 Unix 毫秒时间戳
pub fn now_millis() -> i64 {
    Utc::now().timestamp_millis()
}

/// 工作区根目录 AGENTS.md 注入上限
pub const AGENTS_MD_LIMIT: usize = 32 * 1024;
/// 历史分页默认轮数
pub const HISTORY_PAGE_TURNS: usize = 20;

/// 落库 payload：内部条目加上界面需要的标记
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StoredItem {
    #[serde(flatten)]
    pub item: Item,
    /// 写入后不变的条目身份；整表重写时靠它对齐创建时间
    #[serde(default)]
    pub item_id: String,
    #[serde(default)]
    pub hidden: bool,
    #[serde(default)]
    pub ends_question: bool,
    #[serde(default)]
    pub waiting_approval: bool,
    #[serde(default)]
    pub steer_id: Option<String>,
    /// 该段开始时间；思考和正文在流式过程中确定，工具条目上是执行开始
    #[serde(default)]
    pub started_at: Option<i64>,
    /// 该段结束时间；工具条目上是执行结束
    #[serde(default)]
    pub ended_at: Option<i64>,
    /// 后端解析后的提问，供历史还原
    #[serde(default)]
    pub questions: Option<Vec<QuestionDto>>,
    /// 提问卡上的结构化作答，供历史还原
    #[serde(default)]
    pub question_answers: Option<Vec<QuestionAnswerDto>>,
    #[serde(default)]
    pub question_ended_by_message: bool,
    /// 完成态审批卡内容
    #[serde(default)]
    pub approval: Option<ApprovalDto>,
    /// 完成态审批结果
    #[serde(default)]
    pub approval_status: Option<ApprovalStatusDto>,
    /// 本轮达到轮数上限；只给界面还原，不进入模型请求
    #[serde(default)]
    pub limit_reached: bool,
}

impl StoredItem {
    pub fn from_item(item: Item) -> Self {
        Self {
            item,
            item_id: uuid::Uuid::new_v4().to_string(),
            hidden: false,
            ends_question: false,
            waiting_approval: false,
            steer_id: None,
            started_at: None,
            ended_at: None,
            questions: None,
            question_answers: None,
            question_ended_by_message: false,
            approval: None,
            approval_status: None,
            limit_reached: false,
        }
    }

    /// 旧 payload 没有身份时，沿用库行 id，避免下次重写被当成新条目
    pub fn ensure_item_id(&mut self, fallback: &str) {
        if self.item_id.is_empty() {
            self.item_id = if fallback.is_empty() {
                uuid::Uuid::new_v4().to_string()
            } else {
                fallback.to_string()
            };
        }
    }
}

/// 内存中的一条已编号条目
#[derive(Debug, Clone)]
pub struct LiveItem {
    pub seq: i64,
    pub turn_id: u32,
    pub stored: StoredItem,
    pub created_at: i64,
}

pub fn item_kind(item: &Item) -> &'static str {
    match item {
        Item::System { .. } => "system",
        Item::User { .. } => "user",
        Item::AssistantText { .. } => "assistantText",
        Item::Reasoning { .. } => "reasoning",
        Item::ToolCall { .. } => "toolCall",
        Item::ToolResult { .. } => "toolResult",
    }
}

pub fn encode_payload(stored: &StoredItem) -> Result<String, serde_json::Error> {
    serde_json::to_string(stored)
}

pub fn decode_payload(payload: &str) -> Result<StoredItem, serde_json::Error> {
    serde_json::from_str(payload)
}

pub fn live_from_row(row: &ItemRow) -> Option<LiveItem> {
    let mut stored = decode_payload(&row.payload).ok()?;
    stored.ensure_item_id(&row.id);
    Some(LiveItem {
        seq: row.seq,
        turn_id: row.turn_id as u32,
        stored,
        created_at: row.created_at,
    })
}

/// 按完整轮次切页。`before_seq` 为空时取最近一页。
pub fn page_turns(items: &[LiveItem], before_seq: Option<i64>, page_turns: usize) -> Vec<LiveItem> {
    let visible: Vec<&LiveItem> = items
        .iter()
        .filter(|item| before_seq.map(|seq| item.seq < seq).unwrap_or(true))
        .collect();
    let mut turns: Vec<u32> = Vec::new();
    for item in &visible {
        if item.turn_id == 0 {
            continue;
        }
        if turns.last().copied() != Some(item.turn_id) {
            turns.push(item.turn_id);
        }
    }
    let start = turns.len().saturating_sub(page_turns);
    let selected: std::collections::HashSet<u32> = turns[start..].iter().copied().collect();
    let min_turn_seq = visible
        .iter()
        .filter(|item| selected.contains(&item.turn_id))
        .map(|item| item.seq)
        .min();
    visible
        .into_iter()
        .filter(|item| {
            if item.turn_id == 0 {
                min_turn_seq.is_some_and(|seq| item.seq < seq) && start == 0
            } else {
                selected.contains(&item.turn_id)
            }
        })
        .cloned()
        .collect()
}

fn estimate_tokens(text: &str) -> u64 {
    let chars = text.chars().count() as u64;
    chars.div_ceil(4).max(if text.is_empty() { 0 } else { 1 })
}

fn is_runtime_context(text: &str) -> bool {
    text.starts_with(ENVIRONMENT_CONTEXT_PREFIX)
        || text.starts_with(WORKSPACE_CONTEXT_PREFIX)
        || text.starts_with(CURRENT_MODE_PREFIX)
        || text.starts_with(PLAN_CONTEXT_PREFIX)
        || text.starts_with(PLAN_UPDATE_CONTEXT_PREFIX)
}

/// 按本次实际送出的内容估算占用，再按比例对齐到 input_tokens
pub fn estimate_occupancy(
    system_prompt: &str,
    tools: &[ToolDefinition],
    items: &[Item],
    input_tokens: u64,
) -> OccupancyDto {
    let mut system = estimate_tokens(system_prompt);
    let mut runtime = 0u64;
    let mut conversation = 0u64;
    let mut reasoning = 0u64;
    let mut tool = 0u64;
    for def in tools {
        tool += estimate_tokens(&def.name)
            + estimate_tokens(&def.description)
            + estimate_tokens(&def.parameters.to_string());
    }
    for item in items {
        match item {
            Item::System { text } if is_runtime_context(text) => {
                runtime += estimate_tokens(text);
            }
            Item::System { text } => {
                system += estimate_tokens(text);
            }
            Item::User { text } | Item::AssistantText { text } => {
                conversation += estimate_tokens(text);
            }
            Item::Reasoning { text, opaque } => {
                reasoning += estimate_tokens(text.as_deref().unwrap_or(""))
                    + estimate_tokens(opaque.as_deref().unwrap_or(""));
            }
            Item::ToolCall {
                name, arguments, ..
            } => {
                tool += estimate_tokens(name) + estimate_tokens(arguments);
            }
            Item::ToolResult { output, .. } => {
                tool += estimate_tokens(output);
            }
        }
    }
    scale_occupancy(
        OccupancyDto {
            system,
            runtime,
            conversation,
            reasoning,
            tool,
            summary: 0,
            task_list: 0,
        },
        input_tokens,
    )
}

fn scale_occupancy(raw: OccupancyDto, input_tokens: u64) -> OccupancyDto {
    let sum = raw.system
        + raw.runtime
        + raw.conversation
        + raw.reasoning
        + raw.tool
        + raw.summary
        + raw.task_list;
    if input_tokens == 0 {
        return OccupancyDto {
            system: 0,
            runtime: 0,
            conversation: 0,
            reasoning: 0,
            tool: 0,
            summary: 0,
            task_list: 0,
        };
    }
    if sum == 0 {
        return OccupancyDto {
            conversation: input_tokens,
            ..raw
        };
    }
    let mut scaled = OccupancyDto {
        system: raw.system * input_tokens / sum,
        runtime: raw.runtime * input_tokens / sum,
        conversation: raw.conversation * input_tokens / sum,
        reasoning: raw.reasoning * input_tokens / sum,
        tool: raw.tool * input_tokens / sum,
        summary: raw.summary * input_tokens / sum,
        task_list: raw.task_list * input_tokens / sum,
    };
    let scaled_sum = scaled.system
        + scaled.runtime
        + scaled.conversation
        + scaled.reasoning
        + scaled.tool
        + scaled.summary
        + scaled.task_list;
    if scaled_sum < input_tokens {
        scaled.conversation += input_tokens - scaled_sum;
    }
    scaled
}

/// 读取工作区根目录 AGENTS.md；不存在、涉密或读失败时返回空
pub fn load_agents_md(workspace_root: &Path, paths: &super::paths::AgentPaths) -> Option<String> {
    let path = workspace_root.join("AGENTS.md");
    if !path.is_file() {
        return None;
    }
    let resolved = std::fs::canonicalize(&path).unwrap_or_else(|_| path.clone());
    if check_path(&path, &resolved, Intent::Read, paths).is_err() {
        return None;
    }
    let mut text = std::fs::read_to_string(&path).ok()?;
    if text.len() > AGENTS_MD_LIMIT {
        let mut end = AGENTS_MD_LIMIT;
        while end > 0 && !text.is_char_boundary(end) {
            end -= 1;
        }
        text.truncate(end);
        text.push_str("\n\n[AGENTS.md 已截断]");
    }
    let trimmed = text.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}

pub fn system_prompt_with_agents(base: &str, agents_md: Option<&str>) -> String {
    match agents_md {
        Some(text) => format!("{base}\n\n工作区规则（AGENTS.md）：\n{text}"),
        None => base.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn live(seq: i64, turn_id: u32, text: &str) -> LiveItem {
        LiveItem {
            seq,
            turn_id,
            stored: StoredItem::from_item(Item::User {
                text: text.to_string(),
            }),
            created_at: 0,
        }
    }

    #[test]
    fn page_keeps_whole_turns() {
        let items = vec![
            live(1, 1, "a"),
            live(2, 1, "a2"),
            live(3, 2, "b"),
            live(4, 3, "c"),
        ];
        let page = page_turns(&items, None, 2);
        assert_eq!(
            page.iter().map(|item| item.seq).collect::<Vec<_>>(),
            vec![3, 4]
        );
        let older = page_turns(&items, Some(3), 2);
        assert_eq!(
            older.iter().map(|item| item.seq).collect::<Vec<_>>(),
            vec![1, 2]
        );
    }

    #[test]
    fn occupancy_sums_to_input_tokens() {
        let occupancy = estimate_occupancy(
            "系统",
            &[],
            &[
                Item::System {
                    text: "<current-mode>\n当前运行模式：执行\n</current-mode>".into(),
                },
                Item::User {
                    text: "你好".into(),
                },
            ],
            100,
        );
        let sum = occupancy.system
            + occupancy.runtime
            + occupancy.conversation
            + occupancy.reasoning
            + occupancy.tool
            + occupancy.summary
            + occupancy.task_list;
        assert_eq!(sum, 100);
        assert!(occupancy.system > 0);
        assert!(occupancy.runtime > 0);
    }
}
