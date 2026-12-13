use super::*;

///作用：用户空间会传进去一个地址，内核解引用地址获取值后，如果和用户指定的val相等，则睡眠或唤醒对应等待队列的一个元素。
/// 实际上，FUTEX就是管理所有信号量以及其等待队列的元素，信号量底层会用这个syscall。
/// 队列键由当前 `MemorySet` 的 VMA/backing-object 元数据派生。
pub fn sys_futex(
    uaddr: *mut i32,
    op: i32,
    val: i32,
    timeout: *const TimeSpec,
    uaddr2: *mut i32,
    val3: i32,
) -> isize {
    if uaddr.is_null() {
        return EFAULT.as_isize();
    }
    if (uaddr as usize) & (core::mem::align_of::<i32>() - 1) != 0 {
        return EINVAL.as_isize();
    }

    let cmd = op & FUTEX_CMD_MASK;
    let private_requested = op & FUTEX_PRIVATE_FLAG != 0;
    let mm = current_user_mm();

    match cmd {
        FUTEX_WAIT | FUTEX_WAIT_BITSET => {
            if cmd == FUTEX_WAIT && (op & FUTEX_CLOCK_REALTIME) != 0 {
                return EINVAL.as_isize();
            }
            if cmd == FUTEX_WAIT_BITSET && val3 == 0 {
                return EINVAL.as_isize();
            }
            let Some(current_val) = try_translated_read(&mm, uaddr) else {
                return EFAULT.as_isize();
            };

            warn!(
                "[FUTEX WAIT IN] tid={} uaddr=0x{:x} expect={} current={}",
                current_task().unwrap().gettid(),
                uaddr as usize,
                val,
                current_val
            );

            if current_val != val {
                warn!(
                    "[FUTEX WAIT EAGAIN] tid={} uaddr=0x{:x} expect={} current={}",
                    current_task().unwrap().gettid(),
                    uaddr as usize,
                    val,
                    current_val
                );
                return EAGAIN.as_isize();
            }
            //当需要实时阻塞时，先检查是否有信号到来，如果有则返回EINTR，如果没有则进入睡眠等待被唤醒或者超时
            let deadline_us = if !timeout.is_null() {
                let Some(timeout_val) = try_translated_read(&mm, timeout) else {
                    return EFAULT.as_isize();
                };
                if timeout_val.tv_nsec >= 1_000_000_000 {
                    return EINVAL.as_isize();
                }

                let timeout_us = timeout_val
                    .tv_sec
                    .saturating_mul(1_000_000)
                    .saturating_add((timeout_val.tv_nsec + 999) / 1000);
                // FUTEX_WAIT 使用相对 CLOCK_MONOTONIC timeout；
                // FUTEX_WAIT_BITSET 则使用绝对 timeout，默认基于
                // CLOCK_MONOTONIC，带 FUTEX_CLOCK_REALTIME 时基于
                // CLOCK_REALTIME。睡眠队列只接受单调时钟 deadline，
                // 因此 realtime 绝对时间须先换算为相对剩余时间。
                let deadline_us = if cmd == FUTEX_WAIT_BITSET {
                    if (op & FUTEX_CLOCK_REALTIME) != 0 {
                        let now_us = (current_wallclock_ns() / 1_000) as usize;
                        get_time_us().saturating_add(timeout_us.saturating_sub(now_us))
                    } else {
                        timeout_us
                    }
                } else {
                    get_time_us().saturating_add(timeout_us)
                };
                Some(deadline_us)
            } else {
                None
            };

            let current = current_task().unwrap();
            let current_tid = current.gettid();
            if crate::process::check_pending_signal() {
                warn!(
                    "[FUTEX PRE-SIGNAL] tid={} uaddr=0x{:x} return=EINTR",
                    current_tid, uaddr as usize
                );
                return EINTR.as_isize();
            }
            {
                let mut inner = current.inner_exclusive_access();
                inner.signal_interrupted = false;
            }
            // Resolve the stable queue key after validating the futex word.
            let Some(key) = mm.futex_key(VirtAddr::from(uaddr as usize), private_requested) else {
                return EFAULT.as_isize();
            };
            // Linux FUTEX_WAIT 的“比较用户值并挂入等待队列”必须相对
            // FUTEX_WAKE 原子。首次比较与这里之间，另一个 hart 可能已经
            // 修改值并执行过 WAKE；若无条件入队，就会永久错过该唤醒。
            let mut rechecked_value = None;
            let wait_bitset = if cmd == FUTEX_WAIT_BITSET {
                val3 as u32
            } else {
                u32::MAX
            };
            let deadline_ns = deadline_us.map(|deadline_us| deadline_us.saturating_mul(1_000));
            let Some((waiter, queue)) =
                block_current_on_futex_if(key, wait_bitset, deadline_ns, || {
                    rechecked_value = try_translated_read(&mm, uaddr);
                    rechecked_value == Some(val)
                })
            else {
                return match rechecked_value {
                    Some(current) => {
                        warn!(
                            "[FUTEX RECHECK EAGAIN] tid={} uaddr={:#x} expect={} current={}",
                            current_tid, uaddr as usize, val, current,
                        );
                        EAGAIN.as_isize()
                    }
                    None => EFAULT.as_isize(),
                };
            };
            let current = current_task().unwrap();
            let current_tid = current.gettid();
            let removed_from_queue = remove_futex_waiter(&waiter);
            let timed_out = removed_from_queue.is_some();

            if deadline_us.is_some() {
                crate::process::scheduler::nanosleep::cancel_sleep_task(current_tid);
            }

            // A timeout/signal cleanup can remove a waiter from the
            // FUTEX_REQUEUE destination rather than `queue`.  Retire that
            // actual queue too; otherwise a last requeued waiter leaves an
            // unreachable empty entry in the global key map.
            if let Some(removal) = removed_from_queue {
                if !Arc::ptr_eq(&removal.queue, &queue) {
                    retire_futex_wait_queue_if_unused(removal.key, &removal.queue);
                }
            }
            retire_futex_wait_queue_if_unused(key, &queue);

            if crate::process::take_current_signal_interrupted() {
                warn!(
                    "[FUTEX SIGWAKE] tid={} uaddr=0x{:x} return=EINTR",
                    current_tid, uaddr as usize
                );
                return EINTR.as_isize();
            }

            let (thread_pending, blocked, signal) = {
                let inner = current.inner_exclusive_access();
                (inner.pending.flags(), inner.blocked, inner.signal.clone())
            };
            let pending_signals = thread_pending | signal.exclusive_access().pending_flags();
            let pending = pending_signals.bits() & !blocked.bits();
            let unmaskable =
                pending_signals.bits() & (SignalFlags::SIGKILL | SignalFlags::SIGSTOP).bits();
            warn!(
                "[FUTEX WAIT OUT] tid={} uaddr=0x{:x} pending_all=0x{:x} mask=0x{:x} pending=0x{:x} unmaskable=0x{:x}",
                current_tid,
                uaddr as usize,
                pending_signals.bits(),
                blocked.bits(),
                pending,
                unmaskable
            );

            if (pending | unmaskable) != 0 {
                warn!(
                    "[FUTEX EINTR] tid={} pending=0x{:x} unmaskable=0x{:x}",
                    current_tid, pending, unmaskable
                );
                EINTR.as_isize()
            } else if deadline_us.is_some() && timed_out {
                // Wake and CMP_REQUEUE remove their waiter before scheduling it.
                // A deadline wake leaves it queued, so cleanup above removes it.
                ETIMEDOUT.as_isize()
            } else {
                warn!(
                    "[FUTEX OK] tid={} uaddr=0x{:x} return=0",
                    current_tid, uaddr as usize
                );
                0
            }
        }
        FUTEX_WAKE | FUTEX_WAKE_BITSET => {
            if cmd == FUTEX_WAKE_BITSET && val3 == 0 {
                return EINVAL.as_isize();
            }
            if val <= 0 {
                return 0;
            }

            let Some(key) = mm.futex_key(VirtAddr::from(uaddr as usize), private_requested) else {
                return EFAULT.as_isize();
            };
            let queue = {
                let queues = FUTEX_WAIT_QUEUES.lock();
                queues.get(&key).cloned()
            };

            let Some(queue) = queue else {
                return 0;
            };

            let wake_bitset = if cmd == FUTEX_WAKE_BITSET {
                val3 as u32
            } else {
                u32::MAX
            };
            let woken = wake_futex_waiters(&queue, val as usize, wake_bitset);
            retire_futex_wait_queue_if_unused(key, &queue);
            woken as isize
        }
        FUTEX_REQUEUE | FUTEX_CMP_REQUEUE => {
            // 对 REQUEUE 而言，timeout 参数按 ABI 被复用为有符号的
            // nr_requeue。负的唤醒数或重排数均是无效参数，不能转换为
            // usize 后静默地作为零或极大计数处理。
            let requeue_count = timeout as isize;
            if val < 0 || requeue_count < 0 {
                return EINVAL.as_isize();
            }
            if uaddr2.is_null() {
                return EFAULT.as_isize();
            }
            if (uaddr2 as usize) & (core::mem::align_of::<i32>() - 1) != 0 {
                return EINVAL.as_isize();
            }

            let comparison_word = if cmd == FUTEX_CMP_REQUEUE {
                let Some(word) = try_translated_read(&mm, uaddr as *const i32) else {
                    return EFAULT.as_isize();
                };
                Some(word)
            } else {
                None
            };

            let Some(src_key) = mm.futex_key(VirtAddr::from(uaddr as usize), private_requested)
            else {
                return EFAULT.as_isize();
            };
            let Some(dst_key) = mm.futex_key(VirtAddr::from(uaddr2 as usize), private_requested)
            else {
                return EFAULT.as_isize();
            };
            let requeue_count = requeue_count as usize;
            let affected =
                requeue_futex_waiters(src_key, dst_key, val.max(0) as usize, requeue_count, || {
                    comparison_word.as_ref().map_or(true, |word| *word == val3)
                });
            retire_futex_wait_queue_by_key_if_unused(src_key);
            if requeue_count > 0 {
                retire_futex_wait_queue_by_key_if_unused(dst_key);
            }
            match affected {
                Ok(affected) => affected as isize,
                Err(()) => EAGAIN.as_isize(),
            }
        }
        FUTEX_WAKE_OP => {
            // 可能需要进一步完善
            println!(
                "sys_futex: FUTEX_WAKE_OP not fully implemented, uaddr={:?}, op={}, val={}, timeout={:?}, uaddr2={:?}, val3={}",
                uaddr, op, val, timeout, uaddr2, val3
            );
            let mut total_woken = 0usize;
            let targets = [
                (uaddr, val.max(0) as usize),
                (uaddr2, (timeout as usize).min(isize::MAX as usize)),
            ];
            for (target, count) in targets {
                if target.is_null() || count == 0 {
                    continue;
                }
                if (target as usize) & (core::mem::align_of::<i32>() - 1) != 0 {
                    continue;
                }
                let Some(key) = mm.futex_key(VirtAddr::from(target as usize), private_requested)
                else {
                    continue;
                };
                let queue = {
                    let queues = FUTEX_WAIT_QUEUES.lock();
                    queues.get(&key).cloned()
                };
                if let Some(queue) = queue {
                    total_woken += wake_futex_waiters(&queue, count, u32::MAX);
                    retire_futex_wait_queue_if_unused(key, &queue);
                }
            }
            total_woken as isize
        }
        _ => ENOSYS.as_isize(),
    }
}
