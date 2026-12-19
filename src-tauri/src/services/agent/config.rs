//! 主 agent 与后续子 agent 共用的运行配置；M1 工具集为空。

use crate::services::llm::ToolDefinition;

/// 主 agent 标识，事件与后续落库都用这个值
pub const MAIN_AGENT_ID: &str = "main";
/// M1 无工具，一轮模型调用即可结束；有纠偏注入时测试里会加大该值
pub const MAIN_MAX_TURNS: u32 = 1;
/// 默认主力模型
pub const DEFAULT_MODEL: &str = "deepseek-flash";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AgentKind {
    Main,
}

/// 一次 run 的静态配置，不从全局读取
#[derive(Debug, Clone)]
pub struct AgentConfig {
    pub kind: AgentKind,
    pub system_prompt: String,
    pub tools: Vec<ToolDefinition>,
    pub provider_id: String,
    pub model: String,
    pub max_turns: u32,
    pub token_budget: Option<u64>,
    pub can_spawn: bool,
    pub reasoning_enabled: bool,
    pub reasoning_effort: Option<String>,
    pub max_output_tokens: Option<u64>,
}

impl AgentConfig {
    /// M1 主 agent：空工具集，提示词只含角色与操作系统
    pub fn main_chat(
        provider_id: impl Into<String>,
        model: impl Into<String>,
        reasoning_enabled: bool,
        reasoning_effort: Option<String>,
    ) -> Self {
        Self {
            kind: AgentKind::Main,
            system_prompt: default_system_prompt(),
            tools: Vec::new(),
            provider_id: provider_id.into(),
            model: model.into(),
            max_turns: MAIN_MAX_TURNS,
            token_budget: None,
            can_spawn: false,
            reasoning_enabled,
            reasoning_effort,
            max_output_tokens: None,
        }
    }
}

/// 默认提示词保持短；工作区路径与 AGENTS.md 留给后续里程碑
pub fn default_system_prompt() -> String {
    format!(
        "你是 Zero One 中的编码助手。当前操作系统是 {}。请用简洁中文回答用户。",
        std::env::consts::OS
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn main_chat_has_empty_tools_and_single_turn() {
        let config = AgentConfig::main_chat("deepseek", DEFAULT_MODEL, true, Some("high".into()));
        assert!(config.tools.is_empty());
        assert_eq!(config.max_turns, 1);
        assert!(!config.can_spawn);
        assert!(config.system_prompt.contains(std::env::consts::OS));
    }
}
