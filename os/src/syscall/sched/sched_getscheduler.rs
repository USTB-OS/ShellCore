use super::*;

pub fn sys_sched_getscheduler(pid: isize) -> isize {
    let target_task = match resolve_sched_task(pid) {
        Ok(task) => task,
        Err(errno) => return errno,
    };
    let sched_policy = target_task.get_policy_and_priority().0;
    sched_policy
}
