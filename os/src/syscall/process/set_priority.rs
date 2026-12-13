use super::*;

pub fn sys_set_priority(_prio: isize) -> isize {
    let task = current_task().unwrap();
    println!(
        "kernel:pid[{}] sys_set_priority NOT IMPLEMENTED",
        task.getpid()
    );
    ENOSYS.as_isize()
}
