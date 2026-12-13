use super::*;

pub fn sys_getppid() -> isize {
    let task = current_task().unwrap();
    let inner = task.inner_exclusive_access();
    match inner.parent.upgrade() {
        Some(parent) => parent.getpid() as isize,
        None => 0,
    }
}
