//! 插话队列：按 agent 维度持有，区分用户插话与后续调度指令。

use std::collections::VecDeque;
use std::sync::Arc;

use tokio::sync::Mutex;

/// 队列条目来源
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SteerSource {
    /// 用户在执行中发送的插话
    User,
    /// M7 调度 agent 下达的指令
    #[allow(dead_code)]
    Dispatcher,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SteerEntry {
    pub id: String,
    pub text: String,
    pub source: SteerSource,
    /// 发出时正在等提问卡作答
    pub ends_question: bool,
    /// 发出时正在等审批
    pub waiting_approval: bool,
}

impl SteerEntry {
    /// 测试或内部调度用的普通插话，不带提问/审批标记
    pub fn user(id: impl Into<String>, text: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            text: text.into(),
            source: SteerSource::User,
            ends_question: false,
            waiting_approval: false,
        }
    }
}

#[derive(Debug, Default)]
pub struct SteerState {
    entries: VecDeque<SteerEntry>,
    /// 循环仍会在注入点读取队列时为 true；结束后为 false，之后到达的插话改为新开一轮
    accepting: bool,
}

/// 一个 agent 的插话队列
pub type SteerQueue = Arc<Mutex<SteerState>>;

#[cfg(test)]
pub fn new_queue() -> SteerQueue {
    Arc::new(Mutex::new(SteerState::default()))
}

impl SteerState {
    pub fn open(&mut self) {
        self.accepting = true;
    }

    pub fn is_accepting(&self) -> bool {
        self.accepting
    }

    pub fn push(&mut self, entry: SteerEntry) {
        self.entries.push_back(entry);
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// 按到达顺序读出仍在排队的插话，不取出
    pub fn snapshot(&self) -> Vec<SteerEntry> {
        self.entries.iter().cloned().collect()
    }

    pub fn drain(&mut self) -> Vec<SteerEntry> {
        self.entries.drain(..).collect()
    }

    /// 循环结束时调用：仍有待注入条目且允许继续时返回这些条目；否则停止接收
    pub fn take_or_close(&mut self, can_continue: bool) -> Vec<SteerEntry> {
        if can_continue && !self.entries.is_empty() {
            return self.drain();
        }
        self.accepting = false;
        Vec::new()
    }

    /// 停止接收并取出尚未注入的条目
    pub fn close_and_discard(&mut self) -> Vec<SteerEntry> {
        self.accepting = false;
        self.drain()
    }
}
