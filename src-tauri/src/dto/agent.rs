use serde::{Deserialize, Serialize};
use ts_rs::TS;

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
}

/// 经 Channel 推给前端的运行事件；M1 不会发工具相关变体，但先占好字段
#[derive(Debug, Clone, Serialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase")]
#[ts(export, export_to = "../../src/lib/api/bindings/AgentEventDto.ts")]
pub enum AgentEventDto {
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
    },
    #[serde(rename_all = "camelCase")]
    TurnFinished {
        session_id: String,
        agent_id: String,
        parent_agent_id: Option<String>,
        cancelled: bool,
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
