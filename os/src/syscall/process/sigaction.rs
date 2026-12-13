use super::*;

pub fn sys_sigaction(
    signum: i32,
    action: *const SignalAction,
    old_action: *mut SignalAction,
) -> isize {
    sys_rt_sigaction(signum, action, old_action, core::mem::size_of::<u32>())
}
