use super::*;

pub fn sys_getegid() -> isize {
    let task = current_task().unwrap();
    let cred = task.inner_exclusive_access().cred.clone();
    let gid = cred.exclusive_access().egid() as isize;
    gid
}
