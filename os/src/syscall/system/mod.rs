use super::*;

mod add_key;
mod getrandom;
mod keyctl;
mod request_key;
#[cfg(target_arch = "riscv64")]
mod riscv_flush_icache;
#[cfg(target_arch = "riscv64")]
mod riscv_hwprobe;
mod sysinfo;
mod syslog;
mod uname;

pub use add_key::sys_add_key;
pub use getrandom::sys_getrandom;
pub use keyctl::sys_keyctl;
pub use request_key::sys_request_key;
#[cfg(target_arch = "riscv64")]
pub use riscv_flush_icache::sys_riscv_flush_icache;
#[cfg(target_arch = "riscv64")]
pub use riscv_hwprobe::sys_riscv_hwprobe;
pub use sysinfo::sys_sysinfo;
pub use syslog::sys_syslog;
pub use uname::sys_uname;

#[derive(zerocopy::IntoBytes, zerocopy::Immutable, zerocopy::FromBytes)]
#[repr(C)]
pub struct UtsName {
    pub sysname: [u8; 65],
    pub nodename: [u8; 65],
    pub release: [u8; 65],
    pub version: [u8; 65],
    pub machine: [u8; 65],
    pub domainname: [u8; 65],
}

// 辅助函数，安全复制并补 0（防御 CVE-2012-0957 内核内存泄露）
fn fill_uts_field(dest: &mut [u8; 65], src: &[u8]) {
    let len = src.len().min(64);
    dest[..len].copy_from_slice(&src[..len]);
    for i in len..65 {
        dest[i] = 0;
    }
}

#[repr(C)]
#[derive(zerocopy::IntoBytes, zerocopy::Immutable, Debug)]
pub struct Sysinfo {
    pub uptime: isize,     // 启动到现在经过的秒数
    pub loads: [usize; 3], // 1, 5, 15 分钟的平均负载
    pub totalram: usize,   // 总的可用内存大小
    pub freeram: usize,    // 还剩多少可用内存
    pub sharedram: usize,  // 共享内存大小
    pub bufferram: usize,  // 缓冲区大小
    pub totalswap: usize,  // 交换空间总大小
    pub freeswap: usize,   // 交换空间剩余大小
    pub procs: u16,        // 当前进程数
    pub pad: u16,          // 结构体对齐填充
    pub _pad_high: u32,
    pub totalhigh: usize, // 高端内存大小
    pub freehigh: usize,  // 高端内存剩余大小
    pub mem_unit: u32,    // 内存单位（比如 1 表示以 byte 为单位计算）
    pub _pad: u32,        // 补齐到 112 字节
}

/// RISC-V硬件探测系统调用的用户态ABI。
#[cfg(target_arch = "riscv64")]
#[repr(C)]
#[derive(zerocopy::IntoBytes, zerocopy::Immutable, zerocopy::FromBytes, Clone, Copy)]
pub struct RiscvHwprobe {
    pub key: i64,
    pub value: u64,
}

#[cfg(target_arch = "riscv64")]
fn fill_hwprobe_value(pair: &mut RiscvHwprobe) {
    pair.value = match pair.key {
        // 0~2分别是厂商、架构和实现ID，当前内核未缓存这些CSR。
        0..=2 => 0,
        // key 3：支持Linux定义的IMA基础行为。
        3 => 1,
        // key 4：当前目标明确支持F、D和C；对应bit 0和bit 1。
        4 => (1 << 0) | (1 << 1),
        // key 7：用户态可使用的最高虚拟地址。
        7 => (crate::USER_APP_MAX_SIZE - 1) as u64,
        // key 8：time CSR频率。
        8 => crate::arch::config::CLOCK_FREQ as u64,
        // 已知但暂时无法准确探测的性能、缓存块和厂商扩展保守返回0。
        5..=6 | 9..=16 => 0,
        _ => {
            pair.key = -1;
            0
        }
    };
}
