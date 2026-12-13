use super::*;

/// 修改打开的文件数限制
pub fn sys_prlimit64(
    pid: usize,
    resource: i32,
    new_limit: *const Rlimit64,
    old_limit: *mut Rlimit64,
) -> isize {
    const UL_SETFSIZE: i32 = 1;
    const RLIMIT_DATA: i32 = 2; // 数据段大小
    const RLIMIT_STACK: i32 = 3; // 栈大小
    const RLIMIT_CORE: i32 = 4; // Core dump 大小
    const RLIMIT_NPROC: i32 = 6; // 最大进程数
    const RLIMIT_NOFILE: i32 = 7; // 最大打开文件数
    const RLIMIT_MEMLOCK: i32 = 8; // 锁定内存大小
    const RLIMIT_AS: i32 = 9; // 虚拟地址空间大小

    info!(
        "sys_prlimit64 called with pid={}, resource={}, new_limit=0x{:x}, old_limit=0x{:x}",
        pid, resource, new_limit as u64, old_limit as u64
    );
    if pid != 0 {
        if pid != current_task().unwrap().getpid() {
            return Errno::EPERM.as_isize();
        }
    }

    let mm = current_user_mm();
    match resource {
        RLIMIT_NPROC => ENOSYS.as_isize(),
        RLIMIT_NOFILE => {
            // 打开的文件数限制
            let task = current_task().unwrap();
            let signal = task.inner_exclusive_access().signal.clone();
            let mut signal = signal.exclusive_access();
            // 不neng在此调用 recycle_fd()！压缩 fd 表会改变已有 fd 编号，
            // 导致用户态持有的 fd 引用失效（如 lmbench 的 pipe 通信）。
            let limit = signal.rlimits().nofile;
            let old = Rlimit64 {
                cur_lmt: limit.rlim_cur,
                max_lmt: limit.rlim_max,
            };
            if !old_limit.is_null() {
                if write_user(&mm, old_limit, old).is_err() {
                    return Errno::EFAULT.as_isize();
                }
            }
            if !new_limit.is_null() {
                let Ok(new) = read_user(&mm, new_limit) else { return EFAULT.as_isize() };
                if new.cur_lmt > new.max_lmt || new.max_lmt > signal.rlimits().nofile.rlim_max {
                    return EINVAL.as_isize();
                }
                signal.rlimits_mut().nofile.rlim_cur = new.cur_lmt;
                signal.rlimits_mut().nofile.rlim_max = new.max_lmt;
            }
            0
        }
        RLIMIT_MEMLOCK => ENOSYS.as_isize(),
        RLIMIT_CORE => ENOSYS.as_isize(),
        RLIMIT_STACK => ENOSYS.as_isize(),
        RLIMIT_DATA => ENOSYS.as_isize(),
        UL_SETFSIZE => {
            //若old有值则是将当前限制写入用户提供的缓冲区，若new有值则是设置新的限制，即读用户传进来的值。
            let task = current_task().unwrap();
            let signal = task.inner_exclusive_access().signal.clone();
            let mut signal = signal.exclusive_access();
            let limit = signal.rlimits().fsize;
            if !old_limit.is_null() {
                if write_user(
                    &mm,
                    old_limit,
                    Rlimit64 {
                        cur_lmt: limit.rlim_cur,
                        max_lmt: limit.rlim_max,
                    },
                ).is_err() {
                    return EFAULT.as_isize();
                }
            }
            if !new_limit.is_null() {
                if let Ok(new) = read_user(&mm, new_limit) {
                    signal.rlimits_mut().fsize.rlim_cur = new.cur_lmt;
                    signal.rlimits_mut().fsize.rlim_max = new.max_lmt;
                } else {
                    return EFAULT.as_isize();
                }
            }
            0
        }
        RLIMIT_DATA | RLIMIT_NPROC | RLIMIT_AS => {
            let task = current_task().unwrap();
            let signal = task.inner_exclusive_access().signal.clone();
            let mut signal = signal.exclusive_access();

            // 匹配对应的资源字段
            let target_limit = match resource {
                RLIMIT_DATA => &mut signal.rlimits_mut().data,
                RLIMIT_NPROC => &mut signal.rlimits_mut().nproc,
                RLIMIT_AS => &mut signal.rlimits_mut().aspace,
                _ => unreachable!(),
            };

            // 如果传了 old_limit，把当前内核的值写回给用户
            if !old_limit.is_null() {
                let old = Rlimit64 {
                    cur_lmt: target_limit.rlim_cur,
                    max_lmt: target_limit.rlim_max,
                };
                if write_user(&mm, old_limit, old).is_err() {
                    return EFAULT.as_isize();
                }
            }

            // 如果传了 new_limit，把用户的新值更新到内核
            if !new_limit.is_null() {
                if let Ok(new) = read_user(&mm, new_limit) {
                    target_limit.rlim_cur = new.cur_lmt;
                    target_limit.rlim_max = new.max_lmt;
                } else {
                    return EFAULT.as_isize();
                }
            }

            0 // 返回成功
        }
        // 其他请求暂不支持
        _ => Errno::EINVAL.as_isize(),
    }
}
