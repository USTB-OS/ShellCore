use super::*;

/// setfsgid(2): 修改文件权限检查使用的组 ID，并始终返回旧 FSGID。
pub fn sys_setfsgid(fsgid: u32) -> isize {
    let task = current_task().unwrap();
    let cred = task.inner_exclusive_access().cred.clone();
    let mut cred = cred.exclusive_access();
    let old = cred.fsgid();
    if cred.euid() == 0
        || fsgid == cred.gid()
        || fsgid == cred.egid()
        || fsgid == cred.sgid()
        || fsgid == old
    {
        cred.set_fsgid(fsgid);
    }
    old as isize
}
