use super::*;

pub fn sys_setreuid(ruid: u32, euid: u32) -> isize {
    let task = current_task().unwrap();
    let cred = task.inner_exclusive_access().cred.clone();
    let mut cred = cred.exclusive_access();

    if ruid != u32::MAX {
        cred.set_ruid(ruid);
    }
    if euid != u32::MAX {
        cred.set_euid(euid);
    }
    0
}
