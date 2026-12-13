use super::*;

#[allow(unused)]
pub fn sys_arch_prctl(option: usize, addr: usize) -> isize {
    // 摘自linux手册：仅支持 Linux/x86-64 的 64 位程序
    // 不实现
    Errno::ENOSYS.as_isize()
}
