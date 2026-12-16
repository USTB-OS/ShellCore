use super::*;

pub fn sys_prlimit64(
    pid: usize,
    resource: i32,
    new_limit: *const Rlimit64,
    old_limit: *mut Rlimit64,
) -> isize {
    let task = current_task().unwrap();
    if pid != 0 && pid != task.getpid() {
        return EPERM.as_isize();
    }
    let mm = current_user_mm();
    // 用户指针可能触发缺页，避免在持有线程组锁时访问。允许两个指针相同。
    let new = if new_limit.is_null() {
        None
    } else {
        let Ok(limit) = read_user(&mm, new_limit) else {
            return EFAULT.as_isize();
        };
        if limit.cur_lmt > limit.max_lmt {
            return EINVAL.as_isize();
        }
        Some(limit)
    };
    let old = {
        let signal = task.signal();
        let mut signal = signal.exclusive_access();
        let Some(limit) = signal.rlimits_mut().resource_mut(resource) else {
            return EINVAL.as_isize();
        };
        let old = Rlimit64 {
            cur_lmt: limit.rlim_cur,
            max_lmt: limit.rlim_max,
        };
        if let Some(new) = new {
            if new.max_lmt > old.max_lmt {
                return EPERM.as_isize();
            }
            limit.rlim_cur = new.cur_lmt;
            limit.rlim_max = new.max_lmt;
        }
        old
    };
    if !old_limit.is_null() && write_user(&mm, old_limit, old).is_err() {
        return EFAULT.as_isize();
    }
    0
}
