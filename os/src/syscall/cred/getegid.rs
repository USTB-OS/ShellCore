use super::*;

pub fn sys_getegid() -> isize {
    let task = current_task().unwrap();
    let cred = task.cred();
    let gid = cred.exclusive_access().egid() as isize;
    gid
}
