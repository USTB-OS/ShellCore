use super::*;

pub fn sys_getpid() -> isize {
    let task = current_task().unwrap();
    trace!("kernel: sys_getpid tgid:{}", task.getpid());
    task.getpid() as isize
}
