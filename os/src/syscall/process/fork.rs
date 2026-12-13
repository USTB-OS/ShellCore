use super::*;

pub fn sys_fork(stack: usize, _flags: usize) -> isize {
    let task = current_task().unwrap();
    trace!("kernel:pid[{}] old_sys_fork", task.getpid());
    let flags = if _flags & CSIGNAL == 0 {
        _flags | SIGCHLD_NUM as usize
    } else {
        _flags
    };
    task.do_clone(flags, stack, 0, 0, 0)
}
