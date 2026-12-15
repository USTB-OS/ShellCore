use super::*;

pub fn sys_sched_setscheduler(pid: isize, policy: isize, param_ptr: *const SchedParam) -> isize {
    if param_ptr.is_null() {
        return EFAULT.as_isize();
    }
    let target_task = match resolve_sched_task(pid) {
        Ok(task) => task,
        Err(errno) => return errno,
    };
    let mm = current_user_mm();
    let Ok(param) = read_user(&mm, param_ptr) else {
        return EFAULT.as_isize();
    };
    target_task
        .set_scheduling(Some(policy), param.sched_priority)
        .map_or_else(|err| err.as_isize(), |_| 0)
}
