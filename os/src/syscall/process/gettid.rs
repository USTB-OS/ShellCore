use super::*;

pub fn sys_gettid() -> isize {
    current_task().unwrap().gettid() as isize
}
