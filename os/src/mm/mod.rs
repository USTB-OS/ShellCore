//! 内存管理。对外提供地址空间、页帧、用户内存访问及映射操作。
//! 页表修改与页帧回收由 mm 内部管理。

mod address;
mod boot_memory;
mod flags;
mod frame_allocator;
mod heap_allocator;
mod id;
mod memory_set;
pub mod mmap;
mod page_table;
mod user_access;
mod user_buffer;

use crate::arch::mm::pte;
use address::{StepByOne, VPNRange};
use memory_set::MapArea;
use page_table::PageTable;
use user_buffer::UserBufferSegment;

pub use address::{PhysAddr, PhysPageNum, SimpleRange, VirtAddr, VirtPageNum};
pub use boot_memory::{boot_memory, memory_size};
pub use flags::PTEFlags;
pub use frame_allocator::{frame_alloc, get_free_frames, FrameTracker};
pub use memory_set::{kernel_token, remap_test, FutexKey, MapPermission, MemorySet, KERNEL_SPACE};
pub use page_table::PageSize;
pub use user_access::{
    pin_user_readable, pin_user_writable, read_user, read_user_string, write_user, UserCStringError,
};
pub use user_buffer::UserBuffer;

#[cfg(target_arch = "riscv64")]
pub use crate::arch::mm::tlb::switch_mm;
#[cfg(target_arch = "loongarch64")]
pub use crate::arch::mm::tlb::{enter_user_mm, leave_user_mm};
#[cfg(target_arch = "riscv64")]
pub use memory_set::flush_kernel_tlb_targets;

/// 依次确定启动内存布局，并初始化堆、页帧分配器和内核地址空间。
pub fn init(boot_info: usize) {
    boot_memory::init(boot_info);
    heap_allocator::init_heap();
    frame_allocator::init_frame_allocator();
    #[cfg(target_arch = "riscv64")]
    switch_mm(kernel_token());
    #[cfg(target_arch = "loongarch64")]
    lazy_static::initialize(&KERNEL_SPACE);
}
