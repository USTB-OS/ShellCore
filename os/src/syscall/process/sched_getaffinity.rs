use super::*;

pub fn sys_sched_getaffinity(pid: isize, cpusetsize: usize, mask_ptr: *mut u8) -> isize {
    const KERNEL_CPUSET_BYTES: usize = 8;

    if pid < 0 {
        return EINVAL.as_isize();
    }
    if mask_ptr.is_null() {
        return EFAULT.as_isize();
    }
    if cpusetsize < KERNEL_CPUSET_BYTES {
        return EINVAL.as_isize();
    }

    let task = crate::task::current_task().unwrap();
    let target = if pid == 0 || pid as usize == task.getpid() || pid as usize == task.gettid() {
        Some(task)
    } else {
        get_process(pid as usize).or_else(|| tid2task(pid as usize))
    };
    let Some(target) = target else {
        return ESRCH.as_isize();
    };

    let allowed = target.inner_exclusive_access().cpus_allowed;
    let mm = current_user_mm();
    let bytes = allowed.to_le_bytes();
    for i in 0..KERNEL_CPUSET_BYTES {
        if !try_translated_write(&mm, unsafe { mask_ptr.add(i) }, bytes[i]) {
            return EFAULT.as_isize();
        }
    }

    KERNEL_CPUSET_BYTES as isize
}
