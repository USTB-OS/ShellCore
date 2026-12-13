use super::*;

/// rcore 的接口，保留
pub fn sys_spawn(_path: *const u8) -> isize {
    let task = current_task().unwrap();
    warn!("kernel:pid[{}] sys_spawn NOT IMPLEMENTED", task.getpid());
    ENOSYS.as_isize()
}
