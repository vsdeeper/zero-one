//! 主 agent 与后续子 agent 共用的运行配置。

use super::context::build_system_prompt;
use super::permission::{tool_names, RunState};
use super::tools::{ToolRegistry, ToolSet};
use crate::dto::agent::RunMode;
use crate::services::llm::ToolDefinition;

/// 主 agent 标识，事件与后续落库都用这个值
pub const MAIN_AGENT_ID: &str = "main";
/// 主 agent 的模型调用次数上限
pub const MAIN_MAX_TURNS: u32 = 40;
/// 默认主力模型
pub const DEFAULT_MODEL: &str = "deepseek-flash";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AgentKind {
    Main,
}

/// 一次 run 的静态配置，不从全局读取
#[derive(Clone)]
pub struct AgentConfig {
    pub kind: AgentKind,
    pub system_prompt: String,
    pub tool_set: ToolSet,
    pub provider_id: String,
    pub model: String,
    pub max_turns: u32,
    pub token_budget: Option<u64>,
    pub can_spawn: bool,
    pub reasoning_enabled: bool,
    pub reasoning_effort: Option<String>,
    pub max_output_tokens: Option<u64>,
    pub mode: RunMode,
}

impl AgentConfig {
    /// 测试用的只读主 agent：只带只读工具，运行模式为执行，便于单测 runner 本身的循环行为
    #[cfg(test)]
    pub fn readonly_main_agent(
        provider_id: impl Into<String>,
        model: impl Into<String>,
        reasoning_enabled: bool,
        reasoning_effort: Option<String>,
    ) -> Self {
        Self {
            kind: AgentKind::Main,
            system_prompt: build_system_prompt(),
            tool_set: ToolRegistry::readonly().subset_by_access(super::tools::Access::ReadOnly),
            provider_id: provider_id.into(),
            model: model.into(),
            max_turns: MAIN_MAX_TURNS,
            token_budget: None,
            can_spawn: false,
            reasoning_enabled,
            reasoning_effort,
            max_output_tokens: None,
            mode: RunMode::Execute,
        }
    }

    /// 主 agent：按运行模式与计划状态取工具，执行普通任务时不暴露计划工具。
    /// 工作区路径由运行时说明注入，不写进 system prompt
    pub fn main_agent(
        provider_id: impl Into<String>,
        model: impl Into<String>,
        reasoning_enabled: bool,
        reasoning_effort: Option<String>,
        mode: RunMode,
        has_plan: bool,
    ) -> Self {
        let registry = ToolRegistry::agent();
        let names = tool_names(RunState {
            mode,
            plan_active: has_plan,
            refresh_required: false,
        });
        Self {
            kind: AgentKind::Main,
            system_prompt: build_system_prompt(),
            tool_set: registry.subset_by_names(&names),
            provider_id: provider_id.into(),
            model: model.into(),
            max_turns: MAIN_MAX_TURNS,
            token_budget: None,
            can_spawn: false,
            reasoning_enabled,
            reasoning_effort,
            max_output_tokens: None,
            mode,
        }
    }

    pub fn tool_definitions(&self) -> Vec<ToolDefinition> {
        self.tool_set.definitions()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn readonly_main_agent_has_readonly_tools_and_turn_limit() {
        let config =
            AgentConfig::readonly_main_agent("deepseek", DEFAULT_MODEL, true, Some("high".into()));
        let names: Vec<_> = config
            .tool_definitions()
            .into_iter()
            .map(|tool| tool.name)
            .collect();
        assert_eq!(names, vec!["read_file", "list_dir", "glob", "grep"]);
        assert_eq!(config.max_turns, 40);
        assert!(!config.can_spawn);
        assert!(config.system_prompt.contains("未提供的工具不得调用"));
        assert!(!config.system_prompt.contains("workspace"));
    }

    #[test]
    fn m3_mode_tool_sets_are_minimal() {
        let names = |mode, has_plan| {
            AgentConfig::main_agent("deepseek", DEFAULT_MODEL, false, None, mode, has_plan)
                .tool_definitions()
                .into_iter()
                .map(|tool| tool.name)
                .collect::<Vec<_>>()
        };
        assert_eq!(
            names(RunMode::Ask, true),
            vec!["read_file", "list_dir", "glob", "grep", "ask_question"]
        );
        assert!(names(RunMode::Plan, true).contains(&"ask_question".to_string()));
        assert!(!names(RunMode::Ask, true).contains(&"run_shell".to_string()));
        assert!(names(RunMode::Plan, true).contains(&"submit_plan".to_string()));
        assert!(names(RunMode::Plan, true).contains(&"discard_plan".to_string()));
        assert!(!names(RunMode::Plan, true).contains(&"run_shell".to_string()));
        assert!(!names(RunMode::Execute, false).contains(&"submit_plan".to_string()));
        assert!(!names(RunMode::Execute, false).contains(&"discard_plan".to_string()));
        assert!(!names(RunMode::Execute, false).contains(&"start_plan".to_string()));
        assert!(!names(RunMode::Plan, true).contains(&"start_plan".to_string()));
        assert!(names(RunMode::Execute, true).contains(&"submit_plan".to_string()));
        assert!(names(RunMode::Execute, true).contains(&"discard_plan".to_string()));
        assert!(names(RunMode::Execute, true).contains(&"start_plan".to_string()));
    }
}
