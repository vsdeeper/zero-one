use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// 一轮对话的运行模式；默认执行。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "../../src/lib/api/bindings/RunMode.ts")]
pub enum RunMode {
    #[default]
    Execute,
    Ask,
    Plan,
}

/// 计划记录的生命周期状态。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "../../src/lib/api/bindings/PlanStatus.ts")]
pub enum PlanStatus {
    Pending,
    Running,
    Completed,
    Discarded,
}

/// 计划卡需要的元数据；正文只在计划详情命令里返回。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "../../src/lib/api/bindings/PlanDto.ts")]
pub struct PlanDto {
    pub id: String,
    pub workspace_id: String,
    pub title: String,
    pub summary: String,
    pub status: PlanStatus,
    pub body_available: bool,
    pub body_path: Option<String>,
}

/// agent_get_plan 的返回值；正文缺失时 body 为空。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "../../src/lib/api/bindings/PlanDetailDto.ts")]
pub struct PlanDetailDto {
    pub plan: PlanDto,
    pub body: Option<String>,
}

/// 启动一轮对话的入参；供应商元数据由前端传入，密钥仍由 Rust 读凭据库
#[derive(Debug, Clone, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(
    export,
    export_to = "../../src/lib/api/bindings/AgentStartRequestDto.ts"
)]
pub struct AgentStartRequestDto {
    pub session_id: String,
    /// 前端本轮序号；取消必须对上同一轮，避免启动前的停止被丢掉或迟到取消误伤下一轮
    pub turn_id: u32,
    pub input: String,
    pub provider_id: String,
    pub model: String,
    #[serde(default)]
    pub base_url: Option<String>,
    pub reasoning_enabled: bool,
    #[serde(default)]
    pub reasoning_effort: Option<String>,
    /// 当前模型配置的最大输出 token；空则不向上游发送
    #[serde(default)]
    #[ts(type = "number | null")]
    pub max_output_tokens: Option<u64>,
    /// 本轮使用的工作区；会话绑定该工作区
    pub workspace_id: String,
}

/// 执行中插话的入参。本轮已结束时，用其中的模型与工作区参数开始新的一轮
#[derive(Debug, Clone, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(
    export,
    export_to = "../../src/lib/api/bindings/AgentSteerRequestDto.ts"
)]
pub struct AgentSteerRequestDto {
    pub session_id: String,
    /// 前端生成的插话标识，事件用它对应界面上的插话
    pub steer_id: String,
    /// 前端发送插话时认为正在运行的轮次；本轮已结束而开始新一轮时，实际轮次以 TurnStarted 为准
    pub turn_id: u32,
    /// 前端发送时本轮是否仍在运行；运行中的插话若早于启动登记到达，先暂存
    #[serde(default)]
    pub expect_running: bool,
    pub input: String,
    pub provider_id: String,
    pub model: String,
    #[serde(default)]
    pub base_url: Option<String>,
    pub reasoning_enabled: bool,
    #[serde(default)]
    pub reasoning_effort: Option<String>,
    #[serde(default)]
    #[ts(type = "number | null")]
    pub max_output_tokens: Option<u64>,
    pub workspace_id: String,
}

/// 用户显式执行计划；模型与推理参数沿用当前输入区设置。
#[derive(Debug, Clone, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(
    export,
    export_to = "../../src/lib/api/bindings/AgentExecutePlanRequestDto.ts"
)]
pub struct AgentExecutePlanRequestDto {
    pub session_id: String,
    pub plan_id: String,
    pub turn_id: u32,
    pub provider_id: String,
    pub model: String,
    #[serde(default)]
    pub base_url: Option<String>,
    pub reasoning_enabled: bool,
    #[serde(default)]
    pub reasoning_effort: Option<String>,
    #[serde(default)]
    #[ts(type = "number | null")]
    pub max_output_tokens: Option<u64>,
}

/// 插话的处理结果
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "../../src/lib/api/bindings/AgentSteerOutcome.ts")]
pub enum AgentSteerOutcome {
    /// 已进入当前循环的插话队列
    Queued,
    /// 本轮已经结束，作为普通用户消息开始了新的一轮
    Started,
}

/// 经 Channel 推给前端的运行事件；M1 不会发工具相关变体，但先占好字段
#[derive(Debug, Clone, Serialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase")]
#[ts(export, export_to = "../../src/lib/api/bindings/AgentEventDto.ts")]
pub enum AgentEventDto {
    #[serde(rename_all = "camelCase")]
    PlanUpdated {
        session_id: String,
        agent_id: String,
        parent_agent_id: Option<String>,
        plan: PlanDto,
    },
    #[serde(rename_all = "camelCase")]
    TextDelta {
        session_id: String,
        agent_id: String,
        parent_agent_id: Option<String>,
        text: String,
    },
    #[serde(rename_all = "camelCase")]
    ReasoningDelta {
        session_id: String,
        agent_id: String,
        parent_agent_id: Option<String>,
        text: String,
    },
    #[serde(rename_all = "camelCase")]
    ToolStarted {
        session_id: String,
        agent_id: String,
        parent_agent_id: Option<String>,
        call_id: String,
        name: String,
        arguments: String,
        /// 这次工具调用执行时使用的工作区根路径
        workspace_root: String,
    },
    #[serde(rename_all = "camelCase")]
    ToolFinished {
        session_id: String,
        agent_id: String,
        parent_agent_id: Option<String>,
        call_id: String,
        output: String,
        is_error: bool,
    },
    #[serde(rename_all = "camelCase")]
    ApprovalRequired {
        session_id: String,
        agent_id: String,
        parent_agent_id: Option<String>,
        call_id: String,
        name: String,
        arguments: String,
    },
    #[serde(rename_all = "camelCase")]
    Usage {
        session_id: String,
        agent_id: String,
        parent_agent_id: Option<String>,
        #[ts(type = "number")]
        input_tokens: u64,
        #[ts(type = "number")]
        output_tokens: u64,
        #[ts(type = "number | null")]
        cache_hit_tokens: Option<u64>,
        #[ts(type = "number | null")]
        cache_miss_tokens: Option<u64>,
    },
    #[serde(rename_all = "camelCase")]
    TurnFinished {
        session_id: String,
        agent_id: String,
        parent_agent_id: Option<String>,
        cancelled: bool,
    },
    /// 插话开出的新一轮已登记；前端用这个轮次取消和继续插话
    #[serde(rename_all = "camelCase")]
    TurnStarted {
        session_id: String,
        agent_id: String,
        parent_agent_id: Option<String>,
        turn_id: u32,
    },
    #[serde(rename_all = "camelCase")]
    SteerQueued {
        session_id: String,
        agent_id: String,
        parent_agent_id: Option<String>,
        steer_id: String,
        text: String,
    },
    #[serde(rename_all = "camelCase")]
    SteerInjected {
        session_id: String,
        agent_id: String,
        parent_agent_id: Option<String>,
        steer_ids: Vec<String>,
    },
    #[serde(rename_all = "camelCase")]
    SteerDiscarded {
        session_id: String,
        agent_id: String,
        parent_agent_id: Option<String>,
        steer_ids: Vec<String>,
    },
    #[serde(rename_all = "camelCase")]
    LimitReached {
        session_id: String,
        agent_id: String,
        parent_agent_id: Option<String>,
    },
    #[serde(rename_all = "camelCase")]
    Error {
        session_id: String,
        agent_id: String,
        parent_agent_id: Option<String>,
        message: String,
    },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn export_agent_dtos() {
        let _ = AgentStartRequestDto {
            session_id: "s".into(),
            turn_id: 1,
            input: "hi".into(),
            provider_id: "deepseek".into(),
            model: "deepseek-flash".into(),
            base_url: None,
            reasoning_enabled: true,
            reasoning_effort: Some("high".into()),
            max_output_tokens: Some(8192),
            workspace_id: "w".into(),
        };
        let event = AgentEventDto::TextDelta {
            session_id: "s".into(),
            agent_id: "main".into(),
            parent_agent_id: None,
            text: "你好".into(),
        };
        let value = serde_json::to_value(&event).unwrap();
        assert_eq!(value["kind"], "textDelta");
        assert_eq!(value["agentId"], "main");
        assert_eq!(value["text"], "你好");
    }
}
