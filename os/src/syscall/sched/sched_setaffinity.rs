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
        match read_user::<u8>(&mm, mask_ptr.wrapping_add(i)) {
            Ok(v) => mask_bytes[i] = v,
            Err(_) => return EFAULT.as_isize(),
        }
    }

    let allowed = usize::from_le_bytes(mask_bytes) & crate::process::online_cpu_mask();
    if allowed == 0 {
        return EINVAL.as_isize();
    }
    match resolve_sched_task(pid) {
        Ok(task) => {
            task.set_affinity(allowed);
            0
        }
        Err(errno) => errno,
    }
}
