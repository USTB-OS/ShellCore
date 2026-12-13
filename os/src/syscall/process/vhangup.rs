use super::*;

pub fn sys_vhangup() -> isize {
    let task = current_task().unwrap();
    let cred = task.inner_exclusive_access().cred.clone();

    if cred.exclusive_access().euid() != 0 {
        return EPERM.as_isize();
    }

    0
}
