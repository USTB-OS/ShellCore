use super::*;

pub fn sys_geteuid() -> isize {
    let task = current_task().unwrap();
    let cred = task.inner_exclusive_access().cred.clone();
    let uid = cred.exclusive_access().euid() as isize;
    uid
}
