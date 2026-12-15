//! Linux RT runqueue：优先级位图、每优先级 FIFO。

use crate::process::TaskStruct;
use alloc::{collections::VecDeque, sync::Arc};

/// Linux 支持的实时优先级数量，对应优先级范围 `[0, 99]`。
pub const MAX_RT_PRIO: usize = 100;
/// 覆盖全部实时优先级所需的 64 位位图字数。
const RT_BITMAP_WORDS: usize = (MAX_RT_PRIO + 63) / 64;

/// 对应 Linux `struct rt_prio_array`：优先级位图加每优先级 FIFO。
pub struct RtPrioArray {
    /// 标记哪些实时优先级存在可运行任务；最低置位代表最高优先级。
    bitmap: [u64; RT_BITMAP_WORDS],
    /// 每个实时优先级对应的 FIFO/RR 任务队列。
    queue: [VecDeque<Arc<TaskStruct>>; MAX_RT_PRIO],
}

impl RtPrioArray {
    /// 创建位图清空、所有优先级队列为空的实时优先级数组。
    pub fn new() -> Self {
        Self {
            bitmap: [0; RT_BITMAP_WORDS],
            queue: core::array::from_fn(|_| VecDeque::new()),
        }
    }

    /// 标记指定实时优先级为非空。
    fn set_bit(&mut self, priority: usize) {
        self.bitmap[priority / 64] |= 1u64 << (priority % 64);
    }

    /// 清除指定实时优先级的非空标记。
    fn clear_bit(&mut self, priority: usize) {
        self.bitmap[priority / 64] &= !(1u64 << (priority % 64));
    }

    /// 通过位图查找数值最小、即优先级最高的非空队列。
    fn highest_priority(&self) -> Option<usize> {
        self.bitmap
            .iter()
            .enumerate()
            .find_map(|(word_index, word)| {
                (*word != 0).then_some(word_index * 64 + word.trailing_zeros() as usize)
            })
    }
}

/// 每 CPU 的实时运行队列，对应 Linux `struct rt_rq` 的核心字段。
pub struct RtRq {
    /// 活跃实时任务的优先级数组。
    active: RtPrioArray,
    /// 所有可运行实时任务数量。
    pub rt_nr_running: usize,
    /// 其中采用 SCHED_RR 策略的任务数量。
    pub rr_nr_running: usize,
    /// 实时带宽耗尽后置位，置位期间不再选择 RT 任务。
    pub rt_throttled: bool,
}

impl RtRq {
    /// 创建一个未限流且没有可运行任务的实时队列。
    pub fn new() -> Self {
        Self {
            active: RtPrioArray::new(),
            rt_nr_running: 0,
            rr_nr_running: 0,
            rt_throttled: false,
        }
    }

    /// 将实时任务加入指定优先级的队尾，并更新 FIFO/RR 统计。
    pub fn enqueue(&mut self, task: Arc<TaskStruct>, priority: usize, round_robin: bool) {
        assert!(priority < MAX_RT_PRIO);
        self.active.queue[priority].push_back(task);
        self.active.set_bit(priority);
        self.rt_nr_running += 1;
        if round_robin {
            self.rr_nr_running += 1;
        }
    }

    /// 移除并返回最高优先级实时任务。
    pub fn pop_next(&mut self) -> Option<Arc<TaskStruct>> {
        if self.rt_throttled {
            return None;
        }
        let priority = self.active.highest_priority()?;
        let task = self.active.queue[priority].pop_front()?;
        if self.active.queue[priority].is_empty() {
            self.active.clear_bit(priority);
        }
        self.rt_nr_running = self.rt_nr_running.saturating_sub(1);
        if task.inner_exclusive_access().sched.sched_policy == crate::process::scheduler::SCHED_RR {
            self.rr_nr_running = self.rr_nr_running.saturating_sub(1);
        }
        Some(task)
    }
}
