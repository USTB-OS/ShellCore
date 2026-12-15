use super::*;

pub fn sys_getgid() -> isize {
    let task = current_task().unwrap();
    let cred = task.cred();
    let gid = cred.exclusive_access().gid() as isize;
    gid
}
