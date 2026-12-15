//! 内核入口和子系统声明。平台汇编建立初始栈后跳转到 rust_main。
#![deny(warnings)]
#![no_std]
#![no_main]
#![feature(alloc_error_handler)]
#![allow(unused)]
#[macro_use]
extern crate bitflags;
#[macro_use]
extern crate log;

extern crate alloc;

use core::arch::global_asm;

#[macro_use]
mod console;
pub mod arch;
pub mod auth;
mod boot;
pub mod drivers;
pub mod errno;
pub mod ext4fs;
pub mod fs;
mod id_allocator;
pub mod ipc;
pub mod lang_items;
pub mod logging;
pub mod mm;
pub mod net;
pub mod process;
pub mod sync;
pub mod syscall;
pub mod timer;
mod tty;

pub use arch::config::*;
pub use process::task;

pub use arch::{config, hart::get_hart_id, timer::*};
#[cfg(all(target_arch = "riscv64", not(board = "visionfive2")))]
global_asm!(include_str!("arch/riscv/entry.asm"));
#[cfg(all(target_arch = "riscv64", board = "visionfive2"))]
global_asm!(include_str!("arch/riscv/entry-visionfive2.asm"));
#[cfg(target_arch = "loongarch64")]
global_asm!(include_str!("arch/la/entry.asm"));

/// boot_info 在 RISC-V 上是 DTB 地址，在 LoongArch 上是 EFI 表地址。
#[no_mangle]
pub fn rust_main(hart_id: usize, boot_info: usize) -> ! {
    boot::start(hart_id, boot_info)
}
