use super::*;

pub fn sys_tgkill(tgid: usize, tid: usize, signum: i32) -> isize {
    let Some(task) = tid2task(tid) else {
        return ESRCH.as_isize();
    };

    if task.getpid() != tgid {
        return ESRCH.as_isize();
    }

    sys_tkill(tid, signum)
}
