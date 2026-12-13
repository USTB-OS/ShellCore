use super::*;

pub fn sys_resq() -> isize {
    let task = current_task().unwrap();
    trace!("kernel:pid[{}] sys_resq NOT IMPLEMENTED", task.getpid());
    ENOSYS.as_isize()
}
