//! 同步闸门：push/pull 会关池与替换库，必须串行执行；退出流程据此等待同步结束。

use std::future::Future;

use tokio::sync::Mutex;

#[derive(Default)]
pub struct SyncGate {
    lock: Mutex<()>,
}

impl SyncGate {
    pub fn new() -> Self {
        Self::default()
    }

    /// 持有闸门执行一次同步操作；已有操作进行中时排队等待
    pub async fn run<T>(&self, task: impl Future<Output = T>) -> T {
        let _guard = self.lock.lock().await;
        task.await
    }

    /// 是否有同步操作正在进行
    pub fn is_busy(&self) -> bool {
        self.lock.try_lock().is_err()
    }

    /// 等到当前同步操作结束；返回前已释放闸门，调用方随后退出不会再被拦截
    pub async fn wait_idle(&self) {
        drop(self.lock.lock().await);
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;
    use std::time::Duration;

    use tokio::sync::oneshot;

    use super::*;

    #[tokio::test]
    async fn runs_tasks_one_at_a_time() {
        let gate = Arc::new(SyncGate::new());
        let active = Arc::new(AtomicUsize::new(0));
        let peak = Arc::new(AtomicUsize::new(0));

        let tasks = (0..4).map(|_| {
            let (gate, active, peak) = (gate.clone(), active.clone(), peak.clone());
            tokio::spawn(async move {
                gate.run(async {
                    let now = active.fetch_add(1, Ordering::SeqCst) + 1;
                    peak.fetch_max(now, Ordering::SeqCst);
                    tokio::time::sleep(Duration::from_millis(10)).await;
                    active.fetch_sub(1, Ordering::SeqCst);
                })
                .await;
            })
        });
        for task in tasks.collect::<Vec<_>>() {
            task.await.unwrap();
        }

        assert_eq!(peak.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn reports_busy_and_waits_until_idle() {
        let gate = Arc::new(SyncGate::new());
        assert!(!gate.is_busy());

        let (release, released) = oneshot::channel::<()>();
        let running = {
            let gate = gate.clone();
            tokio::spawn(async move {
                gate.run(async {
                    released.await.unwrap();
                })
                .await;
            })
        };
        while !gate.is_busy() {
            tokio::task::yield_now().await;
        }

        let waiter = {
            let gate = gate.clone();
            tokio::spawn(async move { gate.wait_idle().await })
        };
        tokio::time::sleep(Duration::from_millis(20)).await;
        assert!(!waiter.is_finished());

        release.send(()).unwrap();
        running.await.unwrap();
        waiter.await.unwrap();
        assert!(!gate.is_busy());
    }
}
