//! 任务调度实体定义。
//!
//! 保存嵌入 `TaskStructInner` 的 CFS、实时和 Deadline 调度状态，
//! 具体运行队列及选择算法仍位于 `process::scheduler`。

/// CFS 调度实体，对应 Linux `struct sched_entity` 的基础运行时字段。
#[derive(Clone, Copy, Debug)]
pub struct SchedEntity {
    /// 当前实体的归一化虚拟运行时间。
    pub vruntime: u64,
    /// 最近一次被调度到 CPU 时的调度时钟。
    pub exec_start: u64,
    /// 实体累计执行时间。
    pub sum_exec_runtime: u64,
    /// 上一次调度统计时记录的累计执行时间。
    pub prev_sum_exec_runtime: u64,
    /// CFS 负载权重；普通 nice=0 任务默认使用 1024。
    pub load_weight: u64,
}

impl SchedEntity {
    /// 创建 nice=0、尚未运行的 CFS 调度实体。
    pub const fn new() -> Self {
        Self {
            vruntime: 0,
            exec_start: 0,
            sum_exec_runtime: 0,
            prev_sum_exec_runtime: 0,
            load_weight: 1024,
        }
    }
}

/// 实时调度实体，对应 Linux `struct sched_rt_entity` 的基础字段。
#[derive(Clone, Copy, Debug)]
pub struct SchedRtEntity {
    /// SCHED_RR 当前剩余时间片，单位由调度时钟统一定义。
    pub time_slice: u64,
    /// 任务是否允许加入 SMP 实时迁移队列。
    pub migratable: bool,
}

impl SchedRtEntity {
    /// 创建尚未分配 RR 时间片且允许迁移的实时实体。
    pub const fn new() -> Self {
        Self {
            time_slice: 0,
            migratable: true,
        }
    }
}

/// Deadline 调度实体，对应 Linux `struct sched_dl_entity` 的基础 CBS 参数。
#[derive(Clone, Copy, Debug)]
pub struct SchedDlEntity {
    /// 每个周期允许消耗的运行时间。
    pub runtime: u64,
    /// 相对截止时间。
    pub deadline: u64,
    /// 任务周期。
    pub period: u64,
    /// 当前实例剩余运行时间。
    pub remaining_runtime: u64,
    /// 当前实例的绝对截止时间。
    pub absolute_deadline: u64,
    /// CBS runtime 耗尽后是否被限流。
    pub throttled: bool,
}

impl SchedDlEntity {
    /// 创建尚未配置 CBS 参数的 Deadline 实体。
    pub const fn new() -> Self {
        Self {
            runtime: 0,
            deadline: 0,
            period: 0,
            remaining_runtime: 0,
            absolute_deadline: u64::MAX,
            throttled: false,
        }
    }
}
use super::TaskStatus;
#[derive(Clone)]
pub(in crate::process) struct TaskSched {
    pub(crate) on_main_hart: bool, // 是否在主核上运行
    pub(crate) state: TaskStatus,  // 进程运行状态
    pub(crate) wake_pending: bool,
    pub(crate) wake_source_cpu: Option<usize>,
    pub(crate) sched_policy: isize,
    pub(crate) sched_priority: i32,
    pub(crate) prio: i32,
    pub(crate) static_prio: i32,
    pub(crate) normal_prio: i32,
    pub(crate) se: SchedEntity,
    pub(crate) rt: SchedRtEntity,
    pub(crate) dl: SchedDlEntity,
    pub(crate) on_cpu: bool,
    pub(crate) on_rq: bool,
    pub(crate) cpu: usize,
    pub(crate) cpus_allowed: usize,
    pub(crate) need_resched: bool,
}

use super::TaskStruct;
use crate::{
    errno::Errno,
    process::scheduler::runqueue::{SCHED_BATCH, SCHED_FIFO, SCHED_IDLE, SCHED_OTHER, SCHED_RR},
};
impl TaskSched {
    pub(in crate::process) fn fork(&self) -> Self {
        let mut child = self.clone();
        child.on_main_hart = false;
        child.on_rq = false;
        child.on_cpu = false;
        child.state = TaskStatus::Ready;
        child.need_resched = false;
        child.wake_pending = false;
        child.wake_source_cpu = None;
        child.se.exec_start = 0;
        child.se.sum_exec_runtime = 0;
        child.se.prev_sum_exec_runtime = 0;
        child.rt.time_slice = 0;
        child.dl.remaining_runtime = child.dl.runtime;
        child.dl.absolute_deadline = u64::MAX;
        child.dl.throttled = false;
        child
    }

    pub(in crate::process) fn begin_block(&mut self) {
        self.wake_pending = false;
        self.wake_source_cpu = None;
        self.state = TaskStatus::BlockSaving;
    }

    pub(in crate::process) fn start_running(&mut self, cpu: usize) {
        self.cpu = cpu;
        self.on_rq = false;
        self.on_cpu = true;
        self.state = TaskStatus::Running;
        self.need_resched = false;
    }

    /// Called with the task locked. During context save, the old CPU owns
    /// requeueing. Once fully blocked the waking CPU owns it.
    pub(in crate::process) fn request_wake(&mut self, cpu: usize) -> bool {
        match self.state {
            TaskStatus::Blocked => {
                self.state = TaskStatus::Ready;
                true
            }
            TaskStatus::BlockSaving => {
                self.wake_pending = true;
                self.wake_source_cpu = Some(cpu);
                false
            }
            _ => false,
        }
    }

    pub(in crate::process) fn finish_slice(&mut self, now: u64) -> Option<usize> {
        let delta = now.saturating_sub(self.se.exec_start).max(1);
        self.se.prev_sum_exec_runtime = self.se.sum_exec_runtime;
        self.se.sum_exec_runtime = self.se.sum_exec_runtime.saturating_add(delta);
        let scaled = delta.saturating_mul(1024) / self.se.load_weight.max(1);
        self.se.vruntime = self.se.vruntime.saturating_add(scaled.max(1));
        self.se.exec_start = 0;
        self.on_cpu = false;
        if self.state == TaskStatus::BlockSaving {
            if core::mem::take(&mut self.wake_pending) {
                self.state = TaskStatus::Ready;
                return self.wake_source_cpu.take();
            }
            self.state = TaskStatus::Blocked;
            self.wake_source_cpu = None;
        }
        None
    }
}

impl TaskStruct {
    pub(crate) fn set_scheduling(&self, policy: Option<isize>, priority: i32) -> Result<(), Errno> {
        let mut inner = self.inner_exclusive_access();
        let sched = &mut inner.sched;
        let policy = policy.unwrap_or(sched.sched_policy);
        let prio = match policy {
            SCHED_FIFO | SCHED_RR if (1..=99).contains(&priority) => 99 - priority,
            SCHED_OTHER | SCHED_BATCH | SCHED_IDLE if priority == 0 => 120,
            _ => return Err(Errno::EINVAL),
        };
        sched.sched_policy = policy;
        sched.sched_priority = priority;
        sched.static_prio = prio;
        sched.normal_prio = prio;
        sched.prio = prio;
        Ok(())
    }
    pub(crate) fn affinity(&self) -> usize {
        self.inner_exclusive_access().sched.cpus_allowed
    }
    pub(crate) fn set_affinity(&self, mask: usize) {
        self.inner_exclusive_access().sched.cpus_allowed = mask;
    }
    pub(crate) fn prepare_poll(&self) -> *mut super::TaskContext {
        let mut inner = self.inner_exclusive_access();
        inner.sched.begin_block();
        &mut inner.thread.task_ctx
    }
    pub(crate) fn cancel_poll(&self) {
        let mut inner = self.inner_exclusive_access();
        inner.sched.state = TaskStatus::Running;
        inner.sched.wake_pending = false;
        inner.sched.wake_source_cpu = None;
    }
}
