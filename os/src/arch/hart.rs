//! 读取当前核编号并按平台协议唤醒从核。
use crate::{arch, CACHED_KERNEL_BASE, CPU_CORE_NUM};
use core::arch::asm;

/// 获取当前核心的hart id
#[cfg(target_arch = "loongarch64")]
pub fn get_hart_id() -> usize {
    let hart_id: usize;
    unsafe {
        asm!(
            "csrrd {}, 0x20",
            out(reg) hart_id
        );
    }
    hart_id
}
#[cfg(target_arch = "riscv64")]
pub fn get_hart_id() -> usize {
    let hart_id: usize;
    unsafe {
        asm!(
            "mv {}, tp",
            out(reg) hart_id
        );
    }
    hart_id
}

extern "C" {
    fn _start();
}
#[cfg(target_arch = "riscv64")]
pub(crate) fn start_secondary_harts(hart_id: usize) {
    for i in 0..hart_id {
        // SBI hsm 启动地址需要物理地址，_start 是链接出的高半窗口 VA
        arch::sbi::start_hart(i, _start as *const () as usize & !CACHED_KERNEL_BASE, 0);
    }
    for i in hart_id + 1..CPU_CORE_NUM {
        arch::sbi::start_hart(i, _start as *const () as usize & !CACHED_KERNEL_BASE, 0);
    }
}

#[cfg(target_arch = "loongarch64")]
pub(crate) fn start_secondary_harts(hart_id: usize) {
    let current_hart = get_hart_id();
    if current_hart != hart_id {
        warn!(
            "[kernel][la] init_other_hart: arg_hart_id={} != tp_hart_id={}",
            hart_id, current_hart
        );
    }
    let start_addr = _start as *const () as usize;
    // 沿用 virt 平台原有的 8 核启动上限。
    for i in 0..8 {
        if i == current_hart {
            continue;
        }
        //参考2025年RocketOS的实现，先把启动地址写入目标核的csr_mail，然后发ipi唤醒
        arch::la::ipi::csr_mail_send(start_addr as u64, i, 0);
        arch::la::ipi::send_ipi_single(i, 1);
        info!(
            "[kernel][la] wakeup hart {} with start={:#x}",
            i, start_addr
        );
    }
}
