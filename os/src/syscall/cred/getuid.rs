use super::*;

pub fn sys_getuid() -> isize {
    let task = current_task().unwrap();
    let cred = task.cred();
    let uid = cred.exclusive_access().uid() as isize;
    uid
}
