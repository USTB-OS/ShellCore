use super::*;

pub fn sys_seteuid(euid: u32) -> isize {
    let task = current_task().unwrap();
    let cred = task.cred();
    cred.exclusive_access().set_euid(euid);
    0
}
