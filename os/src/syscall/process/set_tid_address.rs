use super::*;

pub fn sys_set_tid_address(tidptr: usize) -> isize {
    let task = current_task().unwrap();
    task.set_clear_child_tid(tidptr);
    task.gettid() as isize
}
