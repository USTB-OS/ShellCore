use super::*;

pub fn sys_exit_group(exit_code: i32) -> ! {
    let task = current_task().unwrap();
    let pid = task.getpid();

    let tasks = crate::process::registry::TID2TCB
        .exclusive_access()
        .values()
        .filter(|thread| thread.getpid() == pid)
        .cloned()
        .collect::<alloc::vec::Vec<_>>();
    for thread in tasks.iter() {
        if thread.gettid() != task.gettid() {
            let mut inner = thread.inner_exclusive_access();
            let files = core::mem::replace(
                &mut inner.files,
                Arc::new(crate::sync::MPSafeCell::new(
                    crate::process::FileDescriptorTable::empty(),
                )),
            );
            inner.pending.insert(SignalFlags::SIGKILL);
            inner.term_signal = Some(9);
            if matches!(inner.state, crate::task::TaskStatus::Blocked) {
                inner.signal_interrupted = true;
            }
            drop(inner);
            drop(files);
            crate::process::wake_up_task(thread.clone());
        }
    }
    drop(tasks);

    // 退出进程  // 先放掉锁，避免后续迭代时死锁
    task.inner_exclusive_access().exit_code = exit_code;
    drop(task);

    info!(
        "[EXIT_GROUP] PID {} tasks cleanup done. Calling exit_current_and_run_next...",
        pid
    );
    // 正常的退出流程
    crate::timer::TIMER_MANAGER.lock().cancel_alarm(pid);
    exit_current_and_run_next(exit_code);
    panic!("Unreachable!");
}
