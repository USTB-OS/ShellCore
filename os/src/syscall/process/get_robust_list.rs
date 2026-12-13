use super::*;

pub fn sys_get_robust_list() -> isize {
    let task = current_task().unwrap();
    trace!(
        "kernel:pid[{}] sys_get_robust_list NOT IMPLEMENTED",
        task.getpid()
    );
    ENOSYS.as_isize()
}
