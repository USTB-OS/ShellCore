use super::*;

pub fn sys_sigreturn() -> isize {
    crate::process::signal::restore_signal_context().unwrap_or_else(|| EPERM.as_isize())
}
