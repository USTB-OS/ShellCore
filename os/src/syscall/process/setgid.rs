use super::*;

pub fn sys_setgid(gid: u32) -> isize {
    let task = current_task().unwrap();
    let cred = task.inner_exclusive_access().cred.clone();
    cred.exclusive_access().set_gid(gid);
    0
}
