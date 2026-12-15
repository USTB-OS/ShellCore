use super::*;

pub fn sys_setuid(uid: u32) -> isize {
    let task = current_task().unwrap();
    let cred = task.cred();
    cred.exclusive_access().set_uid(uid);
    0
}
