//! 会话页头标题：按最新用户消息请模型概括，并决定是否沿用旧标题。

use serde::Deserialize;

/// 页头标题最长字数
pub const TITLE_MAX_CHARS: usize = 24;

const TITLE_MAX_TOKENS: u64 = 64;

const TITLE_SYSTEM_PROMPT: &str = "你为对话页头生成短标题。关闭思考，只输出 JSON，不要解释。标题用中文，不超过 24 个字，不要引号。";

/// 模型对本次标题请求的决定
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TitleDecision {
    Keep,
    Replace(String),
}

#[derive(Debug, Deserialize)]
struct TitleModelOutput {
    #[serde(default)]
    keep: Option<bool>,
    #[serde(default)]
    title: Option<String>,
}

/// 组装标题请求的用户内容；有旧标题时让模型判断是否沿用
pub fn title_user_prompt(previous: Option<&str>, message: &str) -> String {
    match previous.map(str::trim).filter(|value| !value.is_empty()) {
        Some(title) => format!(
            "当前标题：{title}\n最新用户消息：\n{message}\n\n若这条消息只是接话、确认，或没有改变当前在做的事，输出 {{\"keep\":true}}。否则输出新的短标题，格式为 {{\"title\":\"...\"}}。"
        ),
        None => format!(
            "最新用户消息：\n{message}\n\n根据这句话概括当前在做的事，输出 {{\"title\":\"...\"}}。"
        ),
    }
}

pub fn title_system_prompt() -> &'static str {
    TITLE_SYSTEM_PROMPT
}

pub fn title_max_tokens() -> u64 {
    TITLE_MAX_TOKENS
}

/// 从模型正文解析 keep 或新标题；无法使用时返回 None
pub fn parse_title_decision(raw: &str, has_previous: bool) -> Option<TitleDecision> {
    let json = extract_json_object(raw)?;
    let parsed: TitleModelOutput = serde_json::from_str(&json).ok()?;
    if has_previous && parsed.keep == Some(true) {
        return Some(TitleDecision::Keep);
    }
    let title = sanitize_title(parsed.title.as_deref()?)?;
    Some(TitleDecision::Replace(title))
}

/// 去掉空白、包裹引号并截到页头可用长度
pub fn sanitize_title(raw: &str) -> Option<String> {
    let mut text = raw.trim().replace(['\r', '\n'], " ");
    text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let trimmed = text
        .trim_matches(|ch| matches!(ch, '"' | '\'' | '“' | '”' | '‘' | '’'))
        .trim();
    if trimmed.is_empty() {
        return None;
    }
    Some(trimmed.chars().take(TITLE_MAX_CHARS).collect())
}

fn extract_json_object(raw: &str) -> Option<String> {
    let text = raw.trim();
    let start = text.find('{')?;
    let end = text.rfind('}')?;
    if end < start {
        return None;
    }
    Some(text[start..=end].to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitizes_quotes_newlines_and_length() {
        assert_eq!(
            sanitize_title("  “页头标题” \n ").as_deref(),
            Some("页头标题")
        );
        let long = "一二三四五六七八九十一二三四五六七八九十一二三四五";
        assert_eq!(
            sanitize_title(long).unwrap().chars().count(),
            TITLE_MAX_CHARS
        );
        assert_eq!(sanitize_title("   "), None);
    }

    #[test]
    fn parses_keep_only_when_previous_title_exists() {
        assert_eq!(
            parse_title_decision(r#"{"keep":true}"#, true),
            Some(TitleDecision::Keep)
        );
        assert_eq!(parse_title_decision(r#"{"keep":true}"#, false), None);
    }

    #[test]
    fn parses_title_from_fenced_json() {
        assert_eq!(
            parse_title_decision("```json\n{\"title\":\"整理同步预览\"}\n```", false),
            Some(TitleDecision::Replace("整理同步预览".into()))
        );
    }
}
