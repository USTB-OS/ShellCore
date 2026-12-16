//! Task cloning implementation is exposed through `TaskStruct::do_clone`.

use crate::arch::{timer::get_time_us, trap::TrapContext};
use crate::errno::Errno;
use crate::mm::MemorySet;
use crate::process::signal::{SigHand, Signal, SignalAltStack, Sigpending};
use crate::process::task::{context::ThreadStruct, *};
use crate::process::{add_task, kstack_alloc, pid_alloc};
use crate::sync::MPSafeCell;
use alloc::{sync::Arc, vec::Vec};
use core::sync::atomic::AtomicBool;

use super::clone_flags::*;

fn copy_resource<T: Clone>(parent: &Arc<MPSafeCell<T>>, shared: bool) -> Arc<MPSafeCell<T>> {
    if shared {
        parent.clone()
    } else {
        Arc::new(MPSafeCell::new(parent.exclusive_access().clone()))
    }
}

fn copy_mm(parent: &Arc<MemorySet>, flags: usize) -> Arc<MemorySet> {
    if flags & CLONE_VM != 0 {
        parent.clone()
    } else {
        Arc::new(MemorySet::from_existed_user(parent))
    }
}

impl TaskResources {
    fn fork(&self, parent_mm: &Arc<MemorySet>, flags: usize) -> Self {
        let thread = flags & CLONE_THREAD != 0;
        Self {
            mm: Some(copy_mm(parent_mm, flags)),
            fs: copy_resource(&self.fs, flags & CLONE_FS != 0),
            files: copy_resource(&self.files, flags & CLONE_FILES != 0),
            cred: copy_resource(&self.cred, thread),
            real_cred: copy_resource(&self.real_cred, thread),
            exe_path: self.exe_path.clone(),
            nsproxy: self.nsproxy.clone(),
            locked_bytes: self.locked_bytes,
        }
    }
}

impl TaskSignals {
    fn fork(&self, flags: usize) -> Self {
        let signal_hand = if flags & CLONE_CLEAR_SIGHAND != 0 {
            Arc::new(MPSafeCell::new(SigHand::new()))
        } else {
            copy_resource(&self.signal_hand, flags & CLONE_SIGHAND != 0)
        };
        let signal = if flags & CLONE_THREAD != 0 {
            self.signal.clone()
        } else {
            Arc::new(MPSafeCell::new(Signal::fork_from(
                &self.signal.exclusive_access(),
            )))
        };
        Self {
            signal,
            signal_hand,
            blocked: self.blocked,
            pending: Sigpending::new(),
            signal_interrupted: false,
            sigsuspend_saved_mask: None,
            signal_mask_backup: Vec::new(),
            trap_ctx_backup: Vec::new(),
            signal_user_context_backup: Vec::new(),
            signal_alt_stack: if flags & CLONE_VM != 0 && flags & CLONE_VFORK == 0 {
                SignalAltStack::default()
            } else {
                self.signal_alt_stack
            },
            term_signal: None,
            frozen: false,
        }
    }
}

impl TaskStruct {
    /// clone 系统调用的核心实现。
    ///
    /// 参考 Linux kernel_clone()，根据 flags 控制父子任务之间的资源共享粒度。
    /// 接收者必须是 `&Arc<Self>`，以便通过 `Arc::downgrade` 建立父子关系和线程组关系。
    ///
    /// ## 参数
    /// - `flags`:   低 8 位为退出信号（CSIGNAL），高位为 CLONE_* 资源共享标志
    /// - `stack`:   子任务的用户栈顶；0 表示继承父任务的 sp
    /// - `ptid`:    父地址空间中的 `pid_t*`，由 `CLONE_PARENT_SETTID` 激活
    /// - `ctid`:    子地址空间中的 `pid_t*`，由 `CLONE_CHILD_SETTID` / `CLONE_CHILD_CLEARTID` 激活
    /// - `tls`:     TLS 指针，由 `CLONE_SETTLS` 激活
    ///
    /// ## 返回值
    /// 成功时向父任务返回子任务 PID；子任务从 `clone()` 返回 0（通过 trap 上下文中设置 a0=0 实现）。
    pub fn do_clone(
        self: &Arc<Self>,
        flags: usize,
        stack: usize,
        ptid: usize,
        ctid: usize,
        tls: usize,
    ) -> isize {
        // ── 0. 判断是创建线程还是独立进程 ──
        let clone_thread = flags & CLONE_THREAD != 0;

        // ── 1. 获取父地址空间，用于后续 TID 指针可行性检查 ──
        let Some(parent_mm) = self.mm() else {
            return Errno::EINVAL.as_isize();
        };

        // ── 2. 参数合法性校验：检查 TID 指针对应的用户地址是否可写 ──
        // 在创建子任务前预检，立即释放页帧。实际写回时再在各自的地址空间中验证。
        let invalid_tid_ptr = |addr: usize| {
            addr == 0
                || crate::mm::pin_user_writable(
                    &parent_mm,
                    addr as *mut u8,
                    core::mem::size_of::<u32>(),
                )
                .is_err()
        };
        if (flags & CLONE_PARENT_SETTID != 0 && invalid_tid_ptr(ptid))
            || (flags & (CLONE_CHILD_SETTID | CLONE_CHILD_CLEARTID) != 0 && invalid_tid_ptr(ctid))
        {
            return Errno::EFAULT.as_isize();
        }

        // ── 3. 开始复制/共享各类资源 ──

        // 先获取 exec/clone 互斥锁
        let exec_lock: Option<ExecUpdateGuard> = if clone_thread {
            Some(match self.wait_exec_update_lock() {
                Ok(guard) => guard,
                Err(()) => return Errno::EAGAIN.as_isize(),
            })
        } else {
            None
        };

        let parent_inner = self.inner_exclusive_access();

        let resources = parent_inner.resources.fork(&parent_mm, flags);
        let signals = parent_inner.signals.fork(flags);
        // 3f. 复制父任务 trap 上下文（寄存器快照），后续在子任务上修改 sp/a0 等
        let parent_trap_cx = *parent_inner.get_trap_cx();

        // 3g. 继承父进程的亲缘关系（线程继承，独立进程重置）
        let inherited_parent = parent_inner.relations.parent.clone(); // 接收 SIGCHLD 的父进程
        let inherited_real_parent = parent_inner.relations.real_parent.clone(); // 实际创建者

        // 3h. 继承调度、信号掩码、凭据等属性
        let sched = parent_inner.sched.fork();
        let personality = parent_inner.lifecycle.personality;
        let comm = parent_inner.lifecycle.comm;
        let pgid = parent_inner.relations.pgid;
        let sid = parent_inner.relations.sid;
        let oom_score_adj = parent_inner.lifecycle.oom_score_adj;
        // 线程与父共享 exec 互斥锁，独立进程新建。
        let exec_update_lock = if clone_thread {
            parent_inner.lifecycle.exec_update_lock.clone()
        } else {
            Arc::new(AtomicBool::new(false))
        };
        let vfork_completion = if flags & CLONE_VFORK != 0 {
            Some(Arc::new(VforkCompletion::new()))
        } else {
            None
        };
        drop(parent_inner); // 释放父任务锁，避免后续分配 PID/内核栈时持锁

        // ── 4. 分配新任务标识 ──
        let pid = Arc::new(pid_alloc()); // 全局唯一 PID
        let tgid = if clone_thread {
            // 线程：tgid 与父任务相同，getpid() 返回同一个值
            self.tgid.clone()
        } else {
            // 独立进程：pid == tgid
            pid.clone()
        };

        // ── 5. 分配内核栈，并在栈顶保留 trap 上下文 ──
        let kernel_stack = kstack_alloc();
        let trap_cx_addr = kernel_stack.push_on_top(TrapContext::new_bare()) as usize;
        let kernel_stack_top = trap_cx_addr;

        // ── 6. 构造子任务 TaskStruct ──
        let thread_group_leader = self.group_leader.clone();
        let child = Arc::new_cyclic(|child_weak| {
            // 线程组 leader：线程继承父的 group_leader，独立进程以自身为 leader
            let group_leader = if clone_thread {
                thread_group_leader.clone()
            } else {
                child_weak.clone()
            };
            TaskStruct {
                pid: pid.clone(),
                tgid: tgid.clone(),
                group_leader,
                inner: MPSafeCell::new(TaskStructInner {
                    thread: ThreadStruct {
                        trap_ctx: trap_cx_addr,
                        task_ctx: TaskContext::goto_trap_return(kernel_stack_top),
                    },
                    kernel_stack,
                    relations: TaskRelations {
                        real_parent: if clone_thread {
                            inherited_real_parent
                        } else {
                            Arc::downgrade(self)
                        },
                        parent: if clone_thread {
                            inherited_parent
                        } else {
                            Arc::downgrade(self)
                        },
                        children: Vec::new(),
                        pgid,
                        sid,
                    },
                    sched,
                    resources,
                    signals,
                    lifecycle: TaskLifecycle {
                        wait_state: crate::process::child_wait::WaitState::Live,
                        exit_code: 0,

                        exec_update_lock,
                        start_time: get_time_us() as u64,
                        oom_score_adj,
                        robust_list: 0,
                        clear_child_tid: if flags & CLONE_CHILD_CLEARTID != 0 {
                            ctid // 退出时清零此地址并 futex 唤醒
                        } else {
                            0
                        },
                        vfork_completion: vfork_completion.clone(),
                        personality,
                        comm,
                    },
                }),
            }
        });

        // ── 7. 设置子任务的 trap 上下文 ──
        {
            let child_inner = child.inner_exclusive_access();
            let trap_cx = child_inner.get_trap_cx();
            // 从父任务复制寄存器快照
            *trap_cx = parent_trap_cx;
            // RISC-V：更新内核栈指针
            #[cfg(target_arch = "riscv64")]
            {
                trap_cx.kernel_sp = kernel_stack_top;
            }
            // 设置用户栈指针
            if stack != 0 {
                trap_cx.set_sp(stack);
            }
            // CLONE_SETTLS：将 TLS 写入线程指针寄存器（RISC-V: x4/tp, LoongArch: r2/tp）
            if flags & CLONE_SETTLS != 0 {
                trap_cx.set_tls(tls);
            }
            // 子任务从 clone() 返回 0
            trap_cx.set_a0(0);
        }

        // ── 8. 向用户空间写入 TID（按标志位分别处理） ──
        let child_tid = child.gettid() as u32;
        // CLONE_PARENT_SETTID：向父地址空间的 *ptid 写入子 TID
        if flags & CLONE_PARENT_SETTID != 0
            && crate::mm::write_user(&parent_mm, ptid as *mut u32, child_tid).is_err()
        {
            return Errno::EFAULT.as_isize();
        }
        // CLONE_CHILD_SETTID：向子地址空间的 *ctid 写入自身 TID
        if flags & CLONE_CHILD_SETTID != 0 {
            let child_mm = {
                let child_inner = child.inner_exclusive_access();
                child_inner.resources.mm.as_ref().unwrap().clone()
            };
            if crate::mm::write_user(&child_mm, ctid as *mut u32, child_tid).is_err() {
                return Errno::EFAULT.as_isize();
            }
        }
        // 注意：CLONE_CHILD_CLEARTID 在步骤 6 中将 ctid 保存到 clear_child_tid 字段，
        // 实际的清零 + futex 唤醒操作在子任务退出时由 exit 路径完成。
        // ── 9. 建立父子关系并加入调度 ──
        // 只有独立进程才加入父进程的 children 链表（线程属于同一线程组，不需要）
        if !clone_thread {
            self.inner_exclusive_access()
                .relations
                .children
                .push(child.clone());
        }
        // 注册到全局 TID→TaskStruct 映射，并加入调度就绪队列
        #[cfg(target_arch = "loongarch64")]
        {
            let inner = child.inner_exclusive_access();
            warn!(
				"[la-clone] child pid={} tid={} task_ra={:#x} task_sp={:#x} trap_ctx={:#x} user_era={:#x} user_sp={:#x}",
				child.getpid(),
				child.gettid(),
				inner.thread.task_ctx.ra,
				inner.thread.task_ctx.sp,
				inner.thread.trap_ctx,
				inner.get_trap_cx().get_rt(),
				inner.get_trap_cx().get_sp(),
			);
        }
        add_task(child);

        // 克隆对exec可能访问资源的访问已完成
        drop(exec_lock);

        // 如果是 CLONE_VFORK，则父任务阻塞等待子任务完成 exec/exit
        if let Some(completion) = vfork_completion {
            completion.wait();
        }

        // 返回子任务的 PID（父任务视角）
        pid.0 as isize
    }
}
