use super::*;

pub fn sys_get_robust_list(tid: usize, head: *mut usize, len: *mut usize) -> isize {
    let current = current_task().unwrap();
    let target = if tid == 0 {
        current
    } else {
        let Some(task) = crate::process::tid2task(tid) else {
            return ESRCH.as_isize();
        };
        if task.getpid() != current.getpid() {
            return EPERM.as_isize();
        }
        task
    };
    let mm = current_user_mm();
    if write_user(&mm, len, crate::process::futex::robust::HEAD_SIZE).is_err()
        || write_user(&mm, head, target.robust_list()).is_err()
    {
        return EFAULT.as_isize();
    }
    0
}
