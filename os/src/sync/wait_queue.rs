//! 调度器在检查等待条件和入队时持有同一把队列锁。
use crate::process::TaskStruct;
use alloc::{collections::VecDeque, sync::Arc};

#[derive(Default)]
pub struct WaitQueue {
    queue: VecDeque<Arc<TaskStruct>>,
}

impl WaitQueue {
    pub fn new() -> Self {
        Self {
            queue: VecDeque::new(),
        }
    }
    pub fn push_back(&mut self, task: Arc<TaskStruct>) {
        self.queue.push_back(task);
    }
    pub fn pop_front(&mut self) -> Option<Arc<TaskStruct>> {
        self.queue.pop_front()
    }
    pub fn is_empty(&self) -> bool {
        self.queue.is_empty()
    }
    pub fn remove_by_tid(&mut self, tid: usize) {
        self.queue.retain(|task| task.gettid() != tid);
    }
}
