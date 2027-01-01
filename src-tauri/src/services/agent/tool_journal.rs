//! 工具调用的界面还原记录：解析后的提问、审批结果与执行起止。

use std::collections::HashMap;
use std::sync::Mutex;

use crate::dto::agent::{ApprovalDto, ApprovalStatusDto, QuestionDto};
use crate::services::agent::persist::now_millis;

/// 一次工具调用在历史还原时需要的展示事实
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ToolJournalEntry {
    pub questions: Option<Vec<QuestionDto>>,
    pub approval: Option<ApprovalDto>,
    pub approval_status: Option<ApprovalStatusDto>,
    pub started_at: Option<i64>,
    pub ended_at: Option<i64>,
}

/// 按 call_id 记下本轮工具的展示事实，供落库后还原历史
#[derive(Debug, Default)]
pub struct ToolJournal {
    inner: Mutex<HashMap<String, ToolJournalEntry>>,
}

impl ToolJournal {
    pub fn new() -> Self {
        Self::default()
    }

    fn entry<'a>(
        map: &'a mut HashMap<String, ToolJournalEntry>,
        call_id: &str,
    ) -> &'a mut ToolJournalEntry {
        map.entry(call_id.to_string()).or_default()
    }

    /// 工具开始出现在界面上；需审批的调用会在发出审批时清掉这次起点
    pub fn mark_started(&self, call_id: &str) {
        let mut map = self.inner.lock().expect("工具记录锁 poisoned");
        let entry = Self::entry(&mut map, call_id);
        if entry.started_at.is_none() {
            entry.started_at = Some(now_millis());
        }
    }

    /// 用户允许后才开始执行，耗时从这一刻算
    pub fn mark_execution_started(&self, call_id: &str) {
        let mut map = self.inner.lock().expect("工具记录锁 poisoned");
        Self::entry(&mut map, call_id).started_at = Some(now_millis());
    }

    pub fn mark_ended(&self, call_id: &str) {
        let mut map = self.inner.lock().expect("工具记录锁 poisoned");
        let entry = Self::entry(&mut map, call_id);
        if entry.ended_at.is_none() {
            entry.ended_at = Some(now_millis());
        }
    }

    pub fn record_questions(&self, call_id: &str, questions: Vec<QuestionDto>) {
        let mut map = self.inner.lock().expect("工具记录锁 poisoned");
        Self::entry(&mut map, call_id).questions = Some(questions);
    }

    /// 发出审批后，批准前不算执行时间
    pub fn record_approval_required(&self, call_id: &str, approval: ApprovalDto) {
        let mut map = self.inner.lock().expect("工具记录锁 poisoned");
        let entry = Self::entry(&mut map, call_id);
        entry.approval = Some(approval);
        entry.approval_status = Some(ApprovalStatusDto::Pending);
        entry.started_at = None;
    }

    pub fn record_approval_status(&self, call_id: &str, status: ApprovalStatusDto) {
        let mut map = self.inner.lock().expect("工具记录锁 poisoned");
        Self::entry(&mut map, call_id).approval_status = Some(status);
    }

    pub fn snapshot(&self, call_id: &str) -> Option<ToolJournalEntry> {
        self.inner
            .lock()
            .expect("工具记录锁 poisoned")
            .get(call_id)
            .cloned()
    }
}
