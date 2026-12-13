use super::*;

pub fn sys_set_tid_address(tidptr: usize) -> isize {
    let task = current_task().unwrap();
    let mut inner = task.inner_exclusive_access();
    inner.clear_child_tid = tidptr;
    task.gettid() as isize
}
