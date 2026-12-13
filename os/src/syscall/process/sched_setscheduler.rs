use super::*;

pub fn sys_sched_setscheduler(pid: isize, policy: isize, param_ptr: *const SchedParam) -> isize {
    if param_ptr.is_null() {
        return EFAULT.as_isize();
    }
    let task = crate::task::current_task().unwrap();
    let target_task = match resolve_sched_task(pid) {
        Ok(task) => task,
        Err(errno) => return errno,
    };
    let mm = current_user_mm();
    let Some(param) = try_translated_read(&mm, param_ptr) else {
        return EFAULT.as_isize();
    };
    //println!("sys_sched_setscheduler: pid={}, current pid = {} , tid = {}, requested policy={}, priority={}", pid, task.process().getpid(), task.gettid(), policy, param.sched_priority);
    match policy {
        SCHED_FIFO | SCHED_RR => {
            if param.sched_priority < 1 || param.sched_priority > 99 {
                return EINVAL.as_isize();
            }
        }
        SCHED_OTHER | SCHED_BATCH | SCHED_IDLE => {
            if param.sched_priority != 0 {
                return EINVAL.as_isize();
            }
        }
        _ => return EINVAL.as_isize(),
    }
    let mut inner = target_task.inner_exclusive_access();
    inner.sched_policy = policy;
    inner.sched_priority = param.sched_priority;
    inner.static_prio = if matches!(policy, SCHED_FIFO | SCHED_RR) {
        99 - param.sched_priority
    } else {
        120
    };
    inner.normal_prio = inner.static_prio;
    inner.prio = inner.normal_prio;
    0
}
