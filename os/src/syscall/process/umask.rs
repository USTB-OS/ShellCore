use super::*;

/// umask: 设置进程文件模式创建掩码，返回旧掩码
pub fn sys_umask(mask: u32) -> isize {
    let task = current_task().unwrap();
    let fs = task.inner_exclusive_access().fs.clone();
    let old = fs.exclusive_access().set_umask(mask);
    old as isize
}
