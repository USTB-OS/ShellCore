use super::*;

pub fn sys_exit(exit_code: i32) -> ! {
    let pid = current_task().unwrap().getpid();
    trace!("kernel:pid[{}] sys_exit", pid);
    crate::timer::TIMER_MANAGER.lock().cancel_alarm(pid);
    exit_current_and_run_next(exit_code);
    panic!("Unreachable in sys_exit!");
}
