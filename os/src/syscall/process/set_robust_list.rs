use super::*;

pub fn sys_set_robust_list(head: usize, len: usize) -> isize {
    if len != crate::process::futex::robust::HEAD_SIZE {
        return EINVAL.as_isize();
    }
    current_task().unwrap().set_robust_list(head);
    0
}
