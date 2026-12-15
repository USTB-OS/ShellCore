//! Linux deadline runqueue：按绝对截止时间排序的 cached rbtree。

use super::rbtree::RbRootCached;
use crate::process::TaskStruct;
use alloc::sync::Arc;

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
struct DeadlineKey {
    /// CBS 补充后的任务绝对截止时间，数值越小优先级越高。
    deadline: u64,
    /// 截止时间相同时用于稳定排序的线程 ID。
    tid: usize,
}

/// 每 CPU 的 SCHED_DEADLINE 运行队列，对应 Linux `struct dl_rq`。
pub struct DeadlineRq {
    /// 所有可运行 DL 任务，按绝对截止时间排序并缓存最早任务。
    root: RbRootCached<DeadlineKey, Arc<TaskStruct>>,
    /// 当前可运行的 SCHED_DEADLINE 任务数量。
    pub dl_nr_running: usize,
    /// 本队列下一可运行任务的最早截止时间。
    pub earliest_dl_next: u64,
}

impl DeadlineRq {
    /// 创建空的 deadline 运行队列，最早截止时间初始化为无穷大。
    pub fn new() -> Self {
        Self {
            root: RbRootCached::new(),
            dl_nr_running: 0,
            earliest_dl_next: u64::MAX,
        }
    }

    /// 按绝对截止时间将任务加入本 CPU 的 deadline 红黑树。
    pub fn enqueue(&mut self, task: Arc<TaskStruct>, absolute_deadline: u64) {
        self.root.insert(
            DeadlineKey {
                deadline: absolute_deadline,
                tid: task.gettid(),
            },
            task,
        );
        self.dl_nr_running += 1;
    }

    /// 移除并返回截止时间最早的任务。
    pub fn pop_next(&mut self) -> Option<Arc<TaskStruct>> {
        let task = self.root.pop_first()?;
        self.dl_nr_running = self.dl_nr_running.saturating_sub(1);
        self.earliest_dl_next = self
            .root
            .first_key()
            .map(|key| key.deadline)
            .unwrap_or(u64::MAX);
        Some(task)
    }
}
