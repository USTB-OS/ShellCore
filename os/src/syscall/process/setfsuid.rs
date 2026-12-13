use super::*;

/// setfsuid(2): 修改文件权限检查使用的用户 ID，并始终返回旧 FSUID。
pub fn sys_setfsuid(fsuid: u32) -> isize {
    let task = current_task().unwrap();
    let cred = task.inner_exclusive_access().cred.clone();
    let mut cred = cred.exclusive_access();
    let old = cred.fsuid();
    if cred.euid() == 0
        || fsuid == cred.uid()
        || fsuid == cred.euid()
        || fsuid == cred.suid()
        || fsuid == old
    {
        cred.set_fsuid(fsuid);
    }
    old as isize
}
