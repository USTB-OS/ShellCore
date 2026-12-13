use super::*;

pub fn sys_clone3(uargs: *const CloneArgs, size: usize) -> isize {
    const CLONE_ARGS_SIZE_VER0: usize = core::mem::size_of::<CloneArgsV0>();
    const CLONE_ARGS_SIZE_VER1: usize = core::mem::size_of::<CloneArgsV1>();
    const CLONE_ARGS_SIZE_VER2: usize = core::mem::size_of::<CloneArgs>();

    if size < CLONE_ARGS_SIZE_VER0 {
        return EINVAL.as_isize();
    }

    let mm = current_user_mm();
    let args = if size < CLONE_ARGS_SIZE_VER1 {
        match try_translated_read(&mm, uargs as *const CloneArgsV0) {
            Some(args) => CloneArgs::from(args),
            None => return EFAULT.as_isize(),
        }
    } else if size < CLONE_ARGS_SIZE_VER2 {
        match try_translated_read(&mm, uargs as *const CloneArgsV1) {
            Some(args) => CloneArgs::from(args),
            None => return EFAULT.as_isize(),
        }
    } else {
        match try_translated_read(&mm, uargs) {
            Some(args) => args,
            None => return EFAULT.as_isize(),
        }
    };

    let flags = args.flags as usize;
    let exit_signal = args.exit_signal as usize;

    if exit_signal > MAX_SIG || exit_signal & !CSIGNAL != 0 {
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
    if flags & CLONE_THREAD != 0 && flags & CLONE_SIGHAND == 0 {
        return EINVAL.as_isize();
    }
    if flags & CLONE_FS != 0 && flags & CLONE_NEWNS != 0 {
        return EINVAL.as_isize();
    }
    if args.stack == 0 && args.stack_size != 0 {
        return EINVAL.as_isize();
    }
    if args.stack != 0 && args.stack_size == 0 {
        return EINVAL.as_isize();
    }
    if flags & CLONE_PIDFD != 0 || args.set_tid != 0 || args.set_tid_size != 0 || args.cgroup != 0 {
        return EINVAL.as_isize();
    }

    let stack = if args.stack != 0 {
        match (args.stack as usize).checked_add(args.stack_size as usize) {
            Some(stack) => stack,
            None => return EINVAL.as_isize(),
        }
    } else {
        0
    };
    let clone_flags = flags | exit_signal;

    #[cfg(target_arch = "riscv64")]
    {
        sys_clone(
            clone_flags,
            stack,
            args.parent_tid as usize,
            args.tls as usize,
            args.child_tid as usize,
        )
    }
    #[cfg(target_arch = "loongarch64")]
    {
        sys_clone(
            clone_flags,
            stack,
            args.parent_tid as usize,
            args.child_tid as usize,
            args.tls as usize,
        )
    }
}
