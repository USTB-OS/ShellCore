use crate::process::scheduler::processor::{current_task, schedule};
use crate::process::scheduler::runqueue::wake_up_task;
use crate::process::{TaskContext, TaskStatus, TaskStructInner};
use crate::sync::{MPSafeCell, WaitQueue};

pub fn suspend_current_and_run_next() {
    let task = current_task().unwrap();
    let mut task_inner = task.inner_exclusive_access();
    let task_cx_ptr = &mut task_inner.thread.task_ctx as *mut TaskContext;
    task_inner.sched.state = TaskStatus::Ready;
    drop(task_inner);
    drop(task);
    schedule(task_cx_ptr);
}

/// 满足条件则阻塞，返回 false 表示未阻塞，返回 true 表示阻塞成功并且已经被唤醒
pub(in crate::process) fn block_current_and_run_next_if_task<F>(should_block: F) -> bool
where
    F: FnOnce(&TaskStructInner) -> bool,
{
    let task = current_task().unwrap();
    let task_cx_ptr = {
        let mut task_inner = task.inner_exclusive_access();
        if !should_block(&task_inner) {
            return false;
        }
        let ptr = &mut task_inner.thread.task_ctx as *mut TaskContext;
        task_inner.sched.begin_block();
        ptr
    };
    drop(task);
    schedule(task_cx_ptr);
    true
}

pub fn block_current_and_run_next(queue: &MPSafeCell<WaitQueue>) {
    block_current_and_run_next_if(queue, || true);
}

/// 在多核安全等待队列锁内检查条件并原子入队。
pub(crate) fn block_current_and_run_next_if<F>(
    queue: &MPSafeCell<WaitQueue>,
    should_block: F,
) -> bool
where
    F: FnOnce() -> bool,
{
    let mut guard = queue.exclusive_access();
    if !should_block() {
        return false;
    }

    let task = current_task().unwrap();
    let task_cx_ptr = {
        let mut task_inner = task.inner_exclusive_access();
        let ptr = &mut task_inner.thread.task_ctx as *mut TaskContext;
        task_inner.sched.begin_block();
        ptr
    };
    guard.push_back(task);
    drop(guard);
    schedule(task_cx_ptr);
    true
}

pub fn wake_up_one(queue: &MPSafeCell<WaitQueue>) -> bool {
    loop {
        let Some(task) = queue.exclusive_access().pop_front() else {
            return false;
        };
        let mut inner = task.inner_exclusive_access();
        match inner.sched.state {
            TaskStatus::BlockSaving => {
                inner.sched.request_wake(crate::get_hart_id());
                return true;
            }
            TaskStatus::Blocked => {
                drop(inner);
                if wake_up_task(task) {
                    return true;
                }
            }
            _ => continue,
        }
    }
}

/// 只唤醒本轮快照内的等待者。调度时不再持有等待队列锁。
pub fn wake_up_all(queue: &MPSafeCell<WaitQueue>) -> usize {
    let mut tasks = core::mem::take(&mut *queue.exclusive_access());
    let mut count = 0;
    while let Some(task) = tasks.pop_front() {
        if wake_up_task(task) {
            count += 1;
        }
    }
    count
}
