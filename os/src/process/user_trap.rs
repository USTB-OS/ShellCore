//! 架构层负责解析异常寄存器。此处处理用户映射、缺页通知和待处理信号。
use super::{
    current_add_signal, current_task, exit_current_and_run_next, handle_signals,
    suspend_current_and_run_next, SignalFlags,
};
use crate::fs::UserPageFaultInfo;
use crate::mm::{FaultAccess, FaultResult};

pub(crate) fn page_fault(address: usize, access: FaultAccess, pc: usize) {
    let Some(task) = current_task() else {
        return;
    };
    let Some(mm) = task.mm() else {
        current_add_signal(SignalFlags::SIGSEGV);
        return;
    };
    match mm.resolve_user_fault(address, access) {
        FaultResult::Resolved => return,
        #[cfg(target_arch = "riscv64")]
        FaultResult::BusError => {
            current_add_signal(SignalFlags::SIGBUS);
            return;
        }
        FaultResult::Unhandled => {}
    }
    drop(mm);
    // 释放文件表锁后再唤醒用户态处理线程。
    let handler = {
        let files = task.files();
        let table = files.exclusive_access();
        table
            .fds
            .iter()
            .filter_map(|fd| fd.file.as_ref())
            .find(|file| {
                file.as_any()
                    .downcast_ref::<UserPageFaultInfo>()
                    .is_some_and(|uffd| uffd.covers(address))
            })
            .cloned()
    };
    if let Some(uffd) = handler
        .as_ref()
        .and_then(|f| f.as_any().downcast_ref::<UserPageFaultInfo>())
    {
        uffd.notify(task, address);
        drop(handler);
        suspend_current_and_run_next();
        return;
    }
    println!(
        "[user-fault] pid={} tid={} exe={} pc={:#x} badaddr={:#x}",
        task.getpid(),
        task.gettid(),
        task.exe_path(),
        pc,
        address
    );
    current_add_signal(SignalFlags::SIGSEGV);
}

pub(crate) fn prepare_return() {
    handle_signals();
    if let Some(signal) = current_task().and_then(|task| task.termination_signal()) {
        exit_current_and_run_next(-signal);
    }
}
