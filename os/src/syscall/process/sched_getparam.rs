use super::*;

pub fn sys_sched_getparam(pid: isize, param_ptr: *mut SchedParam) -> isize {
    if param_ptr.is_null() {
        return EFAULT.as_isize();
    }
    let task = crate::task::current_task().unwrap();
    let target_task = match resolve_sched_task(pid) {
        Ok(task) => task,
        Err(errno) => return errno,
    };
    let sched_priority = target_task.inner_exclusive_access().sched_priority;
    let mm = current_user_mm();
    if !try_translated_write(&mm, param_ptr, SchedParam { sched_priority }) {
        return EFAULT.as_isize();
    }
    0
}
