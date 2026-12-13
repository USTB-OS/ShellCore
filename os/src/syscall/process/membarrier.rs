use super::*;

//内存一致性
pub fn sys_membarrier(cmd: i32, _flags: u32, _cpu_id: i32) -> isize {
    const MEMBARRIER_CMD_QUERY: i32 = 0;
    const MEMBARRIER_CMD_PRIVATE_EXPEDITED: i32 = 1 << 3; // 8
    const MEMBARRIER_CMD_REGISTER_PRIVATE_EXPEDITED: i32 = 1 << 4; // 16

    match cmd {
        MEMBARRIER_CMD_QUERY => {
            // Report that we support PRIVATE_EXPEDITED and REGISTER_PRIVATE_EXPEDITED
            ((1 << 3) | (1 << 4)) as isize
        }
        MEMBARRIER_CMD_PRIVATE_EXPEDITED => {
            // Full memory barrier: all previous loads/stores complete before subsequent ones
            #[cfg(target_arch = "riscv64")]
            unsafe {
                core::arch::asm!("fence rw, rw")
            };
            #[cfg(target_arch = "loongarch64")]
            unsafe {
                core::arch::asm!("dbar 0")
            };
            0
        }
        MEMBARRIER_CMD_REGISTER_PRIVATE_EXPEDITED => {
            // Registration is implicit in our kernel: always succeed
            0
        }
        _ => Errno::EINVAL.as_isize(),
    }
}
