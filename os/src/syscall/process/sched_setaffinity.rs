use super::*;

pub fn sys_sched_setaffinity(pid: isize, cpusetsize: usize, mask_ptr: *const u8) -> isize {
    const KERNEL_CPUSET_BYTES: usize = 8;

    if pid < 0 {
        return EINVAL.as_isize();
    }
    if mask_ptr.is_null() || cpusetsize == 0 {
        return EFAULT.as_isize();
    }

    let mm = current_user_mm();
    // 读取用户 mask（最多取内核 cpumask 大小的字节数）
    let mut mask_bytes = [0u8; KERNEL_CPUSET_BYTES];
    let read_len = core::cmp::min(cpusetsize, KERNEL_CPUSET_BYTES);
    for i in 0..read_len {
        match try_translated_read::<u8>(&mm, unsafe { mask_ptr.add(i) }) {
            Some(v) => mask_bytes[i] = v,
            None => return EFAULT.as_isize(),
        }
    }

    // 只允许设置到在线 hart 上；全 0 视为非法
    let mut new_allowed = usize::from_le_bytes(mask_bytes);
    let online_mask = if crate::arch::config::CPU_CORE_NUM >= usize::BITS as usize {
        usize::MAX
    } else {
        (1usize << crate::arch::config::CPU_CORE_NUM) - 1
    };
    new_allowed &= online_mask;
    if new_allowed == 0 {
        return EINVAL.as_isize();
    }

    let task = crate::task::current_task().unwrap();
    let target = if pid == 0 || pid as usize == task.getpid() || pid as usize == task.gettid() {
        Some(task)
    } else {
        get_process(pid as usize).or_else(|| tid2task(pid as usize))
    };
    match target {
        Some(t) => {
            t.inner_exclusive_access().cpus_allowed = new_allowed;
            0
        }
        None => ESRCH.as_isize(),
    }
}
