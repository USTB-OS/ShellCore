use super::*;

/// Flush the RISC-V instruction cache.
///
/// The kernel does not yet implement instruction-cache synchronization, so
/// preserve the Linux ABI while reporting that the operation is unavailable.
pub fn sys_riscv_flush_icache(_start: usize, _end: usize, _flags: usize) -> isize {
    ENOSYS.as_isize()
}
