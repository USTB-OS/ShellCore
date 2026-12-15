use super::*;

/// 信号处理后的恢复
pub fn sys_rt_sigreturn() -> isize {
    sys_sigreturn()
}
