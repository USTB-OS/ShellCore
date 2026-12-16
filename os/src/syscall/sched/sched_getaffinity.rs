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

    let target = match resolve_sched_task(pid) {
        Ok(target) => target,
        Err(errno) => return errno,
    };
    let allowed = target.affinity() & crate::process::online_cpu_mask();
    let mm = current_user_mm();
    if write_user(&mm, mask_ptr.cast::<usize>(), allowed).is_err() {
        return EFAULT.as_isize();
    }
    KERNEL_CPUSET_BYTES as isize
}
