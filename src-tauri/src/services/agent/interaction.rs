//! 审批与提问共用的挂起机制：按 call_id 用 oneshot 等待用户操作。

use std::sync::Mutex;

use tokio::sync::oneshot;

use crate::dto::agent::{ApprovalDecision, ApprovalDto, QuestionAnswerDto, QuestionDto};
use crate::services::agent::tool_journal::{ToolJournal, ToolJournalEntry};

#[derive(Debug)]
pub enum QuestionOutcome {
    Answered(Vec<QuestionAnswerDto>),
    EndedByMessage,
}

struct PendingApproval {
    call_id: String,
    approval: ApprovalDto,
    sender: oneshot::Sender<ApprovalDecision>,
}

struct PendingQuestion {
    call_id: String,
    questions: Vec<QuestionDto>,
    sender: oneshot::Sender<QuestionOutcome>,
}

#[derive(Default)]
struct Inner {
    approval: Option<PendingApproval>,
    question: Option<PendingQuestion>,
}

/// 一个主 agent 的交互中枢；同一时间只处理一个审批或提问。
#[derive(Default)]
pub struct InteractionBroker {
    inner: Mutex<Inner>,
    journal: ToolJournal,
}

impl std::fmt::Debug for InteractionBroker {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_struct("InteractionBroker").finish()
    }
}

impl InteractionBroker {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn journal(&self) -> &ToolJournal {
        &self.journal
    }

    pub fn tool_record(&self, call_id: &str) -> Option<ToolJournalEntry> {
        self.journal.snapshot(call_id)
    }

    /// 登记一次审批并返回等待端。调用方负责随后发出 ApprovalRequired 事件。
    pub fn begin_approval(
        &self,
        call_id: &str,
        approval: &ApprovalDto,
    ) -> Result<oneshot::Receiver<ApprovalDecision>, String> {
        let mut inner = self.inner.lock().expect("交互锁 poisoned");
        if inner.approval.is_some() || inner.question.is_some() {
            return Err("已有等待用户处理的审批或提问".to_string());
        }
        let (sender, receiver) = oneshot::channel();
        inner.approval = Some(PendingApproval {
            call_id: call_id.to_string(),
            approval: approval.clone(),
            sender,
        });
        Ok(receiver)
    }

    /// 当前挂起的审批，供打开会话时还原界面
    pub fn pending_approval(&self) -> Option<(String, ApprovalDto)> {
        self.inner
            .lock()
            .expect("交互锁 poisoned")
            .approval
            .as_ref()
            .map(|pending| (pending.call_id.clone(), pending.approval.clone()))
    }

    pub fn has_pending_approval(&self) -> bool {
        self.inner
            .lock()
            .expect("交互锁 poisoned")
            .approval
            .is_some()
    }

    pub fn respond_approval(
        &self,
        call_id: &str,
        decision: ApprovalDecision,
    ) -> Result<(), String> {
        let mut inner = self.inner.lock().expect("交互锁 poisoned");
        let matches = inner
            .approval
            .as_ref()
            .is_some_and(|pending| pending.call_id == call_id);
        if !matches {
            return Err("审批请求已失效".to_string());
        }
        let pending = inner.approval.take().expect("已确认存在待审批");
        pending
            .sender
            .send(decision)
            .map_err(|_| "审批请求已失效".to_string())
    }

    /// 取消时只移除挂起，不记入拒绝；等待端会因取消令牌结束。
    pub fn cancel_approval(&self, call_id: &str) {
        let mut inner = self.inner.lock().expect("交互锁 poisoned");
        if inner
            .approval
            .as_ref()
            .is_some_and(|pending| pending.call_id == call_id)
        {
            inner.approval = None;
        }
    }

    /// 登记一次提问。调用方在持有插话队列锁时调用并立即发事件，避免插话插入后仍弹出提问卡。
    pub fn begin_question(
        &self,
        call_id: &str,
        questions: Vec<QuestionDto>,
    ) -> Result<oneshot::Receiver<QuestionOutcome>, String> {
        let mut inner = self.inner.lock().expect("交互锁 poisoned");
        if inner.approval.is_some() || inner.question.is_some() {
            return Err("已有等待用户处理的审批或提问".to_string());
        }
        let (sender, receiver) = oneshot::channel();
        inner.question = Some(PendingQuestion {
            call_id: call_id.to_string(),
            questions,
            sender,
        });
        Ok(receiver)
    }

    pub fn has_pending_question(&self) -> bool {
        self.inner
            .lock()
            .expect("交互锁 poisoned")
            .question
            .is_some()
    }

    /// 当前挂起的提问，供打开会话时还原界面
    pub fn pending_question(&self) -> Option<(String, Vec<QuestionDto>)> {
        self.inner
            .lock()
            .expect("交互锁 poisoned")
            .question
            .as_ref()
            .map(|pending| (pending.call_id.clone(), pending.questions.clone()))
    }

    /// 用户直接发消息时结束提问；消息留在插话队列，稍后按 User 注入。
    pub fn end_question_by_message(&self) -> bool {
        let mut inner = self.inner.lock().expect("交互锁 poisoned");
        let Some(pending) = inner.question.take() else {
            return false;
        };
        let _ = pending.sender.send(QuestionOutcome::EndedByMessage);
        true
    }

    pub fn cancel_question(&self, call_id: &str) {
        let mut inner = self.inner.lock().expect("交互锁 poisoned");
        if inner
            .question
            .as_ref()
            .is_some_and(|pending| pending.call_id == call_id)
        {
            inner.question = None;
        }
    }

    pub fn respond_answer(
        &self,
        call_id: &str,
        answers: Vec<QuestionAnswerDto>,
    ) -> Result<(), String> {
        let mut inner = self.inner.lock().expect("交互锁 poisoned");
        let matches = inner
            .question
            .as_ref()
            .is_some_and(|pending| pending.call_id == call_id);
        if !matches {
            return Err("提问已结束或不存在".to_string());
        }
        let pending = inner.question.as_ref().expect("已确认存在待回答提问");
        let normalized = validate_answers(&pending.questions, answers)?;
        let pending = inner.question.take().expect("已确认存在待回答提问");
        pending
            .sender
            .send(QuestionOutcome::Answered(normalized))
            .map_err(|_| "提问已结束或不存在".to_string())
    }

    /// 回合结束或启动失败时丢弃全部挂起项；等待端会得到取消结果。
    pub fn clear_all(&self) {
        let mut inner = self.inner.lock().expect("交互锁 poisoned");
        inner.approval = None;
        inner.question = None;
    }
}

/// 校验并规范化全部题目的回答；缺题、重复题号、空选项都算未完成。
fn validate_answers(
    questions: &[QuestionDto],
    answers: Vec<QuestionAnswerDto>,
) -> Result<Vec<QuestionAnswerDto>, String> {
    if answers.len() != questions.len() {
        return Err("还有问题未作答".to_string());
    }
    let mut seen = vec![false; questions.len()];
    let mut ordered: Vec<Option<QuestionAnswerDto>> = vec![None; questions.len()];
    for answer in answers {
        let index = answer.question_index as usize;
        let Some(question) = questions.get(index) else {
            return Err("回答包含不存在的题号".to_string());
        };
        if seen[index] {
            return Err("同一道题不能重复作答".to_string());
        }
        seen[index] = true;
        if answer.skipped {
            ordered[index] = Some(QuestionAnswerDto {
                question_index: answer.question_index,
                selected: Vec::new(),
                other: None,
                skipped: true,
            });
            continue;
        }
        let mut selected = Vec::new();
        for option in answer.selected {
            if option as usize >= question.options.len() {
                return Err(format!(
                    "第 {} 题选择了不存在的选项",
                    answer.question_index + 1
                ));
            }
            if selected.contains(&option) {
                return Err("同一选项不能重复选择".to_string());
            }
            selected.push(option);
        }
        if !question.multi_select && selected.len() > 1 {
            return Err(format!(
                "第 {} 题是单选题，只能选择一个选项",
                answer.question_index + 1
            ));
        }
        let other = answer
            .other
            .map(|text| text.trim().to_string())
            .filter(|text| !text.is_empty());
        if selected.is_empty() && other.is_none() {
            return Err("还有问题未作答".to_string());
        }
        ordered[index] = Some(QuestionAnswerDto {
            question_index: answer.question_index,
            selected,
            other,
            skipped: false,
        });
    }
    ordered
        .into_iter()
        .enumerate()
        .map(|(index, answer)| {
            answer.ok_or_else(|| {
                let _ = index;
                "还有问题未作答".to_string()
            })
        })
        .collect()
}

/// 工具等待提问的结果。
pub enum QuestionWait {
    Answered(Vec<QuestionAnswerDto>),
    EndedByMessage,
    Cancelled,
}

impl InteractionBroker {
    /// 等待提问结果；取消时移除挂起项并返回 Cancelled。
    pub async fn wait_question(
        &self,
        call_id: &str,
        receiver: oneshot::Receiver<QuestionOutcome>,
        cancel: &tokio_util::sync::CancellationToken,
    ) -> QuestionWait {
        tokio::select! {
            biased;
            _ = cancel.cancelled() => {
                self.cancel_question(call_id);
                QuestionWait::Cancelled
            }
            result = receiver => match result {
                Ok(QuestionOutcome::Answered(answers)) => QuestionWait::Answered(answers),
                Ok(QuestionOutcome::EndedByMessage) => QuestionWait::EndedByMessage,
                Err(_) => {
                    if cancel.is_cancelled() {
                        QuestionWait::Cancelled
                    } else {
                        QuestionWait::EndedByMessage
                    }
                }
            }
        }
    }

    /// 等待审批；取消时移除挂起项并返回 None。
    pub async fn wait_approval(
        &self,
        call_id: &str,
        receiver: oneshot::Receiver<ApprovalDecision>,
        cancel: &tokio_util::sync::CancellationToken,
    ) -> Option<ApprovalDecision> {
        tokio::select! {
            biased;
            _ = cancel.cancelled() => {
                self.cancel_approval(call_id);
                None
            }
            result = receiver => result.ok(),
        }
    }
}

/// 把作答整理成给模型的逐题结果。
pub fn format_answers(questions: &[QuestionDto], answers: &[QuestionAnswerDto]) -> String {
    let mut lines = Vec::new();
    for (index, question) in questions.iter().enumerate() {
        let answer = answers
            .iter()
            .find(|item| item.question_index == index as u32);
        let text = match answer {
            Some(answer) if answer.skipped => "已跳过".to_string(),
            Some(answer) => {
                let mut parts = Vec::new();
                for option_index in &answer.selected {
                    if let Some(option) = question.options.get(*option_index as usize) {
                        let letter = option_letter(*option_index);
                        parts.push(format!("{letter}. {}", option.label));
                    }
                }
                if let Some(other) = answer.other.as_deref() {
                    parts.push(format!("其他：{other}"));
                }
                if parts.is_empty() {
                    "已跳过".to_string()
                } else {
                    parts.join("；")
                }
            }
            None => "未作答".to_string(),
        };
        lines.push(format!(
            "问题 {}：{}\n回答：{}",
            index + 1,
            question.question,
            text
        ));
    }
    lines.join("\n\n")
}

fn option_letter(index: u32) -> char {
    char::from_u32('A' as u32 + index).unwrap_or('?')
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dto::agent::QuestionOptionDto;

    fn questions() -> Vec<QuestionDto> {
        vec![
            QuestionDto {
                question: "选哪个".into(),
                options: vec![
                    QuestionOptionDto {
                        label: "甲".into(),
                        recommended: true,
                    },
                    QuestionOptionDto {
                        label: "乙".into(),
                        recommended: false,
                    },
                ],
                multi_select: false,
            },
            QuestionDto {
                question: "哪些".into(),
                options: vec![
                    QuestionOptionDto {
                        label: "一".into(),
                        recommended: false,
                    },
                    QuestionOptionDto {
                        label: "二".into(),
                        recommended: false,
                    },
                ],
                multi_select: true,
            },
        ]
    }

    #[test]
    fn answers_require_every_question_and_valid_options() {
        let questions = questions();
        let error = validate_answers(
            &questions,
            vec![QuestionAnswerDto {
                question_index: 0,
                selected: vec![0],
                other: None,
                skipped: false,
            }],
        )
        .unwrap_err();
        assert!(error.contains("未作答"));

        let error = validate_answers(
            &questions,
            vec![
                QuestionAnswerDto {
                    question_index: 0,
                    selected: vec![0, 1],
                    other: None,
                    skipped: false,
                },
                QuestionAnswerDto {
                    question_index: 1,
                    selected: vec![0],
                    other: None,
                    skipped: false,
                },
            ],
        )
        .unwrap_err();
        assert!(error.contains("单选题"));

        let normalized = validate_answers(
            &questions,
            vec![
                QuestionAnswerDto {
                    question_index: 0,
                    selected: vec![],
                    other: Some("  ".into()),
                    skipped: false,
                },
                QuestionAnswerDto {
                    question_index: 1,
                    selected: vec![],
                    other: None,
                    skipped: true,
                },
            ],
        )
        .unwrap_err();
        assert!(normalized.contains("未作答"));
    }

    #[test]
    fn skipped_and_other_answers_format_for_model() {
        let questions = questions();
        let answers = validate_answers(
            &questions,
            vec![
                QuestionAnswerDto {
                    question_index: 0,
                    selected: vec![],
                    other: Some(" 丙 ".into()),
                    skipped: false,
                },
                QuestionAnswerDto {
                    question_index: 1,
                    selected: vec![],
                    other: None,
                    skipped: true,
                },
            ],
        )
        .unwrap();
        let text = format_answers(&questions, &answers);
        assert!(text.contains("其他：丙"));
        assert!(text.contains("回答：已跳过"));
    }
}
