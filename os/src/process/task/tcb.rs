//! Task identity, shared resource handles and lock-protected state.

use crate::process::signal::{SigHand, Signal, SignalAltStack, Sigpending};
use crate::process::task::*;
use crate::process::task::{context::ThreadStruct, cred::Cred, fs::FsStruct};
use crate::process::{KernelStack, PidHandle, SignalFlags};
use crate::{
    arch::trap::TrapContext,
    ipc::namespace::NsProxy,
    mm::MemorySet,
    sync::{MPSafeCell, MPSafeGuard},
};
use alloc::{
    string::String,
    sync::{Arc, Weak},
    vec::Vec,
};
use core::sync::atomic::{AtomicBool, Ordering};

#[deny(non_camel_case_types)]
pub struct TaskStruct {
    pub(in crate::process) pid: Arc<PidHandle>, // 全局唯一线程 ID
    pub(in crate::process) tgid: Arc<PidHandle>, // 线程组 ID，主线程 pid=tgid
    pub(in crate::process) group_leader: Weak<TaskStruct>, // 线程组领头进程
    pub(in crate::process) inner: MPSafeCell<TaskStructInner>, // 内部可变结构体
}

impl TaskStruct {
    /// Get the mutable reference of the inner TCB
    pub(in crate::process) fn inner_exclusive_access(&self) -> MPSafeGuard<'_, TaskStructInner> {
        self.inner.exclusive_access()
    }

    pub fn getpid(&self) -> usize {
        self.tgid.0
    }

    pub fn gettid(&self) -> usize {
        self.pid.0
    }

    /// 返回线程组共享的 RLIMIT_NOFILE 软限制。
    pub fn nofile_limit(&self) -> usize {
        let signal = self.signal();
        let limit = signal.exclusive_access().rlimits().nofile.rlim_cur;
        limit
    }

    /// 返回优先级相关
    pub fn get_policy_and_priority(&self) -> (isize, i32) {
        let inner = self.inner_exclusive_access();
        (inner.sched.sched_policy, inner.sched.sched_priority)
    }

    /// 尝试获取线程组 exec 互斥锁
    fn try_lock_exec_update(self: &Arc<Self>) -> Option<ExecUpdateGuard> {
        let inner = self.inner_exclusive_access();
        let lock = inner.lifecycle.exec_update_lock.clone();
        if lock
            .compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed)
            .is_ok()
        {
            Some(ExecUpdateGuard { lock })
        } else {
            None
        }
    }

    /// 等待线程组 exec 互斥锁，等待期间每次挂起前检查 SIGKILL
    pub(in crate::process) fn wait_exec_update_lock(
        self: &Arc<Self>,
    ) -> Result<ExecUpdateGuard, ()> {
        loop {
            if crate::process::signal::has_pending_sigkill(self) {
                return Err(());
            }
            if let Some(guard) = self.try_lock_exec_update() {
                return Ok(guard);
            }
            crate::process::suspend_current_and_run_next();
        }
    }
}

pub(in crate::process) struct ExecUpdateGuard {
    lock: Arc<AtomicBool>,
}

impl Drop for ExecUpdateGuard {
    fn drop(&mut self) {
        self.lock.store(false, Ordering::Release);
    }
}

/// All substructures share the same task lock. Snapshots and scheduler
/// transitions remain atomic across the groups.
pub(in crate::process) struct TaskStructInner {
    pub(in crate::process) thread: ThreadStruct,
    pub(in crate::process) kernel_stack: KernelStack,
    pub(in crate::process) relations: TaskRelations,
    pub(in crate::process) sched: TaskSched,
    pub(in crate::process) resources: TaskResources,
    pub(in crate::process) signals: TaskSignals,
    pub(in crate::process) lifecycle: TaskLifecycle,
}

pub(in crate::process) struct TaskRelations {
    pub(in crate::process) real_parent: Weak<TaskStruct>, // 实际创建当前进程的父进程
    pub(in crate::process) parent: Weak<TaskStruct>,      // 接收 SIGCHLD 信号的父进程
    pub(in crate::process) children: Vec<Arc<TaskStruct>>, // 子进程链表头
    pub(in crate::process) pgid: usize,                   //进程组id
    pub(in crate::process) sid: usize,                    //会话id
}

pub(in crate::process) struct TaskResources {
    pub(in crate::process) mm: Option<Arc<MemorySet>>, // 用户进程内存描述符
    pub(in crate::process) fs: Arc<MPSafeCell<FsStruct>>, // 进程当前目录、根目录信息
    pub(in crate::process) files: Arc<MPSafeCell<FileDescriptorTable>>, // 进程打开的文件描述符表
    pub(in crate::process) exe_path: String,
    pub(in crate::process) nsproxy: Arc<NsProxy>,
    pub(in crate::process) cred: Arc<MPSafeCell<Cred>>, // 进程的凭证信息
    pub(in crate::process) real_cred: Arc<MPSafeCell<Cred>>, // 进程的真实凭证信息
    pub(in crate::process) locked_bytes: usize,         // MAP_LOCKED 映射字节数
}

pub(in crate::process) struct TaskSignals {
    pub(in crate::process) signal: Arc<MPSafeCell<Signal>>, // 信号处理相关信息
    pub(in crate::process) signal_hand: Arc<MPSafeCell<SigHand>>, // 信号处理函数相关信息
    pub(in crate::process) blocked: SignalFlags,            // 当前阻塞（不允许接收）的信号集
    pub(in crate::process) pending: Sigpending,             // 当前挂起（收到但还未处理）的信号集
    pub(in crate::process) signal_interrupted: bool,
    pub(in crate::process) sigsuspend_saved_mask: Option<SignalFlags>,
    pub(in crate::process) signal_mask_backup: Vec<SignalFlags>,
    pub(in crate::process) trap_ctx_backup: Vec<TrapContext>,
    pub(in crate::process) signal_user_context_backup: Vec<usize>,
    pub(in crate::process) signal_alt_stack: SignalAltStack,
    pub(in crate::process) term_signal: Option<i32>,
    pub(in crate::process) frozen: bool,
}

pub(in crate::process) struct TaskLifecycle {
    pub(in crate::process) wait_state: crate::process::child_wait::WaitState, // 进程退出状态
    pub(in crate::process) exit_code: i32,                                    // 进程退出码

    pub(in crate::process) exec_update_lock: Arc<AtomicBool>, // 线程组 exec 互斥锁
    pub(in crate::process) start_time: u64,                   // 进程启动时间
    pub(in crate::process) oom_score_adj: i32,
    pub(in crate::process) robust_list: usize,
    pub(in crate::process) clear_child_tid: usize, // 线程清理指针
    pub(in crate::process) vfork_completion: Option<Arc<VforkCompletion>>, // vfork 同步原语
    pub(in crate::process) personality: usize,     // 进程个性化标志
    pub(in crate::process) comm: [u8; 10],
}

impl TaskStructInner {
    pub fn get_trap_cx(&self) -> &'static mut TrapContext {
        unsafe { (self.thread.trap_ctx as *mut TrapContext).as_mut().unwrap() }
    }

    pub fn get_user_token(&self) -> usize {
        self.resources
            .mm
            .as_ref()
            .expect("user task has no mm")
            .token()
    }

    pub fn get_asid(&self) -> usize {
        self.resources
            .mm
            .as_ref()
            .expect("user task has no mm")
            .asid()
    }
}
