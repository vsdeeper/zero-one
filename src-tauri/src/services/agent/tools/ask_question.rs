//! ask_question：主 agent 向用户展示选项卡并挂起等待回答。

use async_trait::async_trait;
use serde_json::{json, Value};

use super::{Access, Tool, ToolContext, ToolOutput};
use crate::dto::agent::{QuestionDto, QuestionOptionDto, ToolResultMetaDto};
use crate::services::agent::interaction::{format_answers, QuestionWait};

pub struct AskQuestion;

#[async_trait]
impl Tool for AskQuestion {
    fn name(&self) -> &'static str {
        "ask_question"
    }

    fn description(&self) -> &'static str {
        "向用户展示一个或几个明确选项的问题并等待回答，回答会作为工具结果交回，本轮不会结束。只在需要用户在几个明确选项中选择时使用；开放式问题或能从工作区、对话中找到答案的问题不要提问。一次 1 到 5 题，每题 2 到 4 个选项，「其他」由界面固定提供；题目和选项写简短，题目尽量不超过 40 字，选项尽量不超过 20 字。选项只写内容，不要带 A、B、C 这类序号。只有某个选项明显更合理时才标推荐。不要与写文件、run_shell 或计划工具放在同一批调用。"
    }

    fn parameters(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "questions": {
                    "type": "array",
                    "minItems": 1,
                    "maxItems": 5,
                    "items": {
                        "type": "object",
                        "properties": {
                            "question": { "type": "string", "description": "题目" },
                            "options": {
                                "type": "array",
                                "minItems": 2,
                                "maxItems": 4,
                                "items": {
                                    "type": "object",
                                    "properties": {
                                        "label": { "type": "string", "description": "选项内容" },
                                        "recommended": { "type": "boolean", "description": "是否推荐，每题最多一个" }
                                    },
                                    "required": ["label"]
                                }
                            },
                            "multi_select": { "type": "boolean", "description": "是否可多选，默认 false" }
                        },
                        "required": ["question", "options"]
                    }
                }
            },
            "required": ["questions"]
        })
    }

    fn access(&self) -> Access {
        Access::Interact
    }

    async fn run(&self, ctx: &ToolContext, args: Value) -> ToolOutput {
        let questions = match parse_questions(&args) {
            Ok(questions) => questions,
            Err(output) => return output,
        };
        ctx.interaction
            .journal()
            .record_questions(&ctx.call_id, questions.clone());
        if ctx.cancel.is_cancelled() {
            return ToolOutput::error("本轮已中断，提问已取消");
        }
        let Some(events) = ctx.events.clone() else {
            return ToolOutput::error("当前界面无法显示提问，请直接用文字询问用户");
        };

        // 持插话队列锁完成登记与事件推送：若已有新消息在等待，提问不能再弹给用户。
        let mut queue_guard = match &ctx.steer {
            Some(queue) => Some(queue.lock().await),
            None => None,
        };
        if queue_guard.as_ref().is_some_and(|queue| !queue.is_empty()) {
            return question_output(
                "提问尚未展示，已有新的用户消息在等待处理；该消息会在当前工具批次结束后交给你。",
                false,
                true,
                Vec::new(),
            );
        }
        let receiver = match ctx
            .interaction
            .begin_question(&ctx.call_id, questions.clone())
        {
            Ok(receiver) => receiver,
            Err(message) => return ToolOutput::error(message),
        };
        events.question_required(ctx.call_id.clone(), questions.clone());
        drop(queue_guard.take());

        match ctx
            .interaction
            .wait_question(&ctx.call_id, receiver, &ctx.cancel)
            .await
        {
            QuestionWait::Answered(answers) => {
                let text = format_answers(&questions, &answers);
                question_output(&text, true, false, answers)
            }
            QuestionWait::EndedByMessage => question_output(
                "用户没有在提问卡上作答，改用消息回复；这条消息会在当前工具批次结束后作为新的用户消息交给你，请按消息内容判断意图。",
                false,
                true,
                Vec::new(),
            ),
            QuestionWait::Cancelled => {
                let mut output = ToolOutput::error("本轮已中断，提问已取消");
                output.meta = Some(ToolResultMetaDto::Question {
                    answered: false,
                    ended_by_message: false,
                });
                output
            }
        }
    }
}

fn question_output(
    text: &str,
    answered: bool,
    ended_by_message: bool,
    answers: Vec<crate::dto::agent::QuestionAnswerDto>,
) -> ToolOutput {
    let mut output = ToolOutput::ok(text.to_string()).with_meta(ToolResultMetaDto::Question {
        answered,
        ended_by_message,
    });
    if !answers.is_empty() {
        output.question_answers = Some(answers);
    }
    output
}

/// 模型有时会把 A/B/C 写进选项，界面还会再标一次，这里先去掉这类前缀。
fn strip_option_prefix(label: &str) -> &str {
    let trimmed = label.trim();
    let mut chars = trimmed.chars();
    let Some(first) = chars.next() else {
        return trimmed;
    };
    if !first.is_ascii_alphabetic() {
        return trimmed;
    }
    let rest = chars.as_str().trim_start();
    let Some(sep) = rest.chars().next() else {
        return trimmed;
    };
    if !matches!(sep, '.' | '．' | ':' | '：' | '、' | ')' | '）') {
        return trimmed;
    }
    let after = rest[sep.len_utf8()..].trim();
    if after.is_empty() {
        trimmed
    } else {
        after
    }
}

fn parse_questions(args: &Value) -> Result<Vec<QuestionDto>, ToolOutput> {
    let items = args
        .get("questions")
        .and_then(Value::as_array)
        .ok_or_else(|| ToolOutput::error("参数 questions 必须是非空数组"))?;
    if !(1..=5).contains(&items.len()) {
        return Err(ToolOutput::error("questions 必须包含 1 到 5 个问题"));
    }
    let mut questions = Vec::new();
    for (index, item) in items.iter().enumerate() {
        let number = index + 1;
        let question = item
            .get("question")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .ok_or_else(|| ToolOutput::error(format!("第 {number} 题缺少题目")))?;
        let options = item
            .get("options")
            .and_then(Value::as_array)
            .ok_or_else(|| ToolOutput::error(format!("第 {number} 题缺少选项")))?;
        if !(2..=4).contains(&options.len()) {
            return Err(ToolOutput::error(format!(
                "第 {number} 题必须有 2 到 4 个选项"
            )));
        }
        let mut parsed = Vec::new();
        for option in options {
            let label = option
                .get("label")
                .and_then(Value::as_str)
                .map(str::trim)
                .map(strip_option_prefix)
                .filter(|value| !value.is_empty())
                .ok_or_else(|| ToolOutput::error(format!("第 {number} 题存在空选项")))?;
            let recommended = match option.get("recommended") {
                None | Some(Value::Null) => false,
                Some(Value::Bool(value)) => *value,
                Some(_) => {
                    return Err(ToolOutput::error(format!(
                        "第 {number} 题的 recommended 必须是布尔值"
                    )));
                }
            };
            if parsed
                .iter()
                .any(|existing: &QuestionOptionDto| existing.label == label)
            {
                return Err(ToolOutput::error(format!(
                    "第 {number} 题有重复选项 {label}"
                )));
            }
            parsed.push(QuestionOptionDto {
                label: label.to_string(),
                recommended,
            });
        }
        let recommended_count = parsed.iter().filter(|option| option.recommended).count();
        if recommended_count > 1 {
            return Err(ToolOutput::error(format!(
                "第 {number} 题只能有一个推荐选项"
            )));
        }
        if let Some(position) = parsed.iter().position(|option| option.recommended) {
            let recommended = parsed.remove(position);
            parsed.insert(0, recommended);
        }
        let multi_select = match item.get("multi_select") {
            None | Some(Value::Null) => false,
            Some(Value::Bool(value)) => *value,
            Some(_) => {
                return Err(ToolOutput::error(format!(
                    "第 {number} 题的 multi_select 必须是布尔值"
                )));
            }
        };
        questions.push(QuestionDto {
            question: question.to_string(),
            options: parsed,
            multi_select,
        });
    }
    Ok(questions)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex as StdMutex};

    use crate::dto::agent::{AgentEventDto, QuestionAnswerDto};
    use crate::services::agent::events::EventSink;
    use crate::services::agent::interaction::InteractionBroker;
    use crate::services::agent::outside::OutsideAccess;
    use crate::services::agent::paths::AgentPaths;
    use crate::services::agent::steer::{new_queue, SteerEntry};
    use tokio_util::sync::CancellationToken;

    fn context(
        broker: Arc<InteractionBroker>,
        emit: Arc<dyn Fn(AgentEventDto) + Send + Sync>,
        steer: Option<crate::services::agent::steer::SteerQueue>,
    ) -> ToolContext {
        ToolContext {
            workspace_root: std::env::temp_dir(),
            extra_read_roots: Vec::new(),
            cancel: CancellationToken::new(),
            mode: crate::dto::agent::RunMode::Execute,
            current_plan: None,
            read_state: Arc::new(crate::services::agent::tools::ReadState::new()),
            plan_turn: Arc::new(crate::services::agent::tools::PlanTurnState::default()),
            events: Some(EventSink::main("s", emit)),
            call_id: "call-1".into(),
            paths: Arc::new(AgentPaths::isolated()),
            outside: Arc::new(OutsideAccess::new()),
            interaction: broker,
            steer,
            workspace_id: "w".into(),
        }
    }

    fn args() -> Value {
        json!({
            "questions": [
                {
                    "question": "选哪个",
                    "options": [{ "label": "a" }, { "label": "b" }]
                },
                {
                    "question": "哪些",
                    "options": [{ "label": "x" }, { "label": "y" }],
                    "multi_select": true
                }
            ]
        })
    }

    #[tokio::test]
    async fn waits_and_returns_answers_to_model() {
        let broker = Arc::new(InteractionBroker::new());
        let emit_broker = broker.clone();
        let seen = Arc::new(StdMutex::new(Vec::new()));
        let seen_clone = seen.clone();
        let emit = Arc::new(move |event: AgentEventDto| {
            seen_clone.lock().unwrap().push(event.clone());
            if let AgentEventDto::QuestionRequired { call_id, .. } = event {
                emit_broker
                    .respond_answer(
                        &call_id,
                        vec![
                            QuestionAnswerDto {
                                question_index: 0,
                                selected: vec![1],
                                other: None,
                                skipped: false,
                            },
                            QuestionAnswerDto {
                                question_index: 1,
                                selected: vec![],
                                other: Some("其他内容".into()),
                                skipped: false,
                            },
                        ],
                    )
                    .unwrap();
            }
        });
        let output = AskQuestion.run(&context(broker, emit, None), args()).await;
        assert!(!output.is_error, "{}", output.output);
        assert!(output.output.contains("B. b"));
        assert!(output.output.contains("其他：其他内容"));
        assert!(matches!(
            output.meta,
            Some(ToolResultMetaDto::Question {
                answered: true,
                ended_by_message: false
            })
        ));
        assert!(seen
            .lock()
            .unwrap()
            .iter()
            .any(|event| matches!(event, AgentEventDto::QuestionRequired { .. })));
    }

    #[tokio::test]
    async fn existing_steer_skips_showing_question() {
        let broker = Arc::new(InteractionBroker::new());
        let queue = new_queue();
        queue
            .lock()
            .await
            .push(SteerEntry::user("st-1", "我有别的问题"));
        let emitted = Arc::new(StdMutex::new(false));
        let emitted_clone = emitted.clone();
        let emit = Arc::new(move |event: AgentEventDto| {
            if matches!(event, AgentEventDto::QuestionRequired { .. }) {
                *emitted_clone.lock().unwrap() = true;
            }
        });
        let output = AskQuestion
            .run(&context(broker.clone(), emit, Some(queue)), args())
            .await;
        assert!(!output.is_error, "{}", output.output);
        assert!(output.output.contains("尚未展示"));
        assert!(!*emitted.lock().unwrap());
        assert!(!broker.has_pending_question());
    }

    #[tokio::test]
    async fn message_ends_question_without_submitting_selection() {
        let broker = Arc::new(InteractionBroker::new());
        let emit_broker = broker.clone();
        let emit = Arc::new(move |event: AgentEventDto| {
            if matches!(event, AgentEventDto::QuestionRequired { .. }) {
                emit_broker.end_question_by_message();
            }
        });
        let output = AskQuestion.run(&context(broker, emit, None), args()).await;
        assert!(!output.is_error, "{}", output.output);
        assert!(output.output.contains("没有在提问卡上作答"));
        assert!(matches!(
            output.meta,
            Some(ToolResultMetaDto::Question {
                answered: false,
                ended_by_message: true
            })
        ));
    }

    #[test]
    fn validates_question_count_options_and_recommendation() {
        let output = parse_questions(&json!({ "questions": [] })).unwrap_err();
        assert!(output.is_error);
        let output = parse_questions(&json!({
            "questions": [{
                "question": "选哪个",
                "options": [
                    { "label": "a" },
                    { "label": "b" },
                    { "label": "c" },
                    { "label": "d" },
                    { "label": "e" }
                ]
            }]
        }))
        .unwrap_err();
        assert!(output.output.contains("2 到 4"));
        let questions = parse_questions(&json!({
            "questions": [{
                "question": "选哪个",
                "options": [{ "label": "a" }, { "label": "b" }, { "label": "c" }, { "label": "d" }]
            }]
        }))
        .unwrap();
        assert_eq!(questions[0].options.len(), 4);
        let output = parse_questions(&json!({
            "questions": [{
                "question": "选哪个",
                "options": [{ "label": " a " }, { "label": "a" }]
            }]
        }))
        .unwrap_err();
        assert!(output.output.contains("重复"));
        let output = parse_questions(&json!({
            "questions": [{
                "question": "选哪个",
                "options": [
                    { "label": "a", "recommended": true },
                    { "label": "b", "recommended": true }
                ]
            }]
        }))
        .unwrap_err();
        assert!(output.output.contains("推荐"));
        let questions = parse_questions(&json!({
            "questions": [{
                "question": "选哪个",
                "options": [{ "label": "a" }, { "label": "b", "recommended": true }]
            }]
        }))
        .unwrap();
        assert_eq!(questions[0].options[0].label, "b");
        assert!(questions[0].options[0].recommended);
        assert!(!questions[0].options[1].recommended);
        let questions = parse_questions(&json!({
            "questions": [{
                "question": "选哪个",
                "options": [{ "label": "A: 简历模板" }, { "label": "B. 简历样本" }]
            }]
        }))
        .unwrap();
        assert_eq!(questions[0].options[0].label, "简历模板");
        assert_eq!(questions[0].options[1].label, "简历样本");
    }
}
