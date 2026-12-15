use super::*;

pub fn sys_setgid(gid: u32) -> isize {
    let task = current_task().unwrap();
    let cred = task.cred();
    cred.exclusive_access().set_gid(gid);
    0
}
