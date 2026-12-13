use super::*;

pub fn sys_clone(flags: usize, stack: usize, ptid: usize, arg3: usize, arg4: usize) -> isize {
    #[cfg(target_arch = "riscv64")]
    let (tls, ctid) = (arg3, arg4);
    #[cfg(target_arch = "loongarch64")]
    let (ctid, tls) = (arg3, arg4);

    const SUPPORTED_FLAGS: usize = CSIGNAL
        | CLONE_VM
        | CLONE_FS
        | CLONE_FILES
        | CLONE_SIGHAND
        | CLONE_VFORK
        | CLONE_THREAD
        | CLONE_SYSVSEM
        | CLONE_SETTLS
        | CLONE_PARENT_SETTID
        | CLONE_CHILD_CLEARTID
        | CLONE_CHILD_SETTID
        | CLONE_DETACHED
        | CLONE_CLEAR_SIGHAND;

    let unsupported_flags = flags & !SUPPORTED_FLAGS;
    if unsupported_flags != 0 {
        warn!(
            "sys_clone: ignoring unsupported flags {:#x} from flags {:#x}",
            unsupported_flags, flags
        );
    }
    if flags & CSIGNAL > MAX_SIG {
        return EINVAL.as_isize();
    }
    if flags & CLONE_SIGHAND != 0 && flags & CLONE_VM == 0 {
        return EINVAL.as_isize();
    }
    if flags & CLONE_VFORK != 0 && flags & CLONE_VM == 0 {
        return EINVAL.as_isize();
    }
    if flags & CLONE_CLEAR_SIGHAND != 0 && flags & CLONE_SIGHAND != 0 {
        return EINVAL.as_isize();
    }
    if flags & CLONE_THREAD != 0 && (flags & CLONE_SIGHAND == 0 || flags & CSIGNAL != 0) {
        return EINVAL.as_isize();
    }

    let task = current_task().unwrap();
    task.do_clone(flags, stack, ptid, ctid, tls)
}
