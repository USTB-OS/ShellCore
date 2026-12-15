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
use address::{StepByOne, VPNRange, VirtAddr, VirtPageNum};
use memory_set::MapArea;
use page_table::PageTable;
use user_buffer::UserBufferSegment;

pub use address::{PhysAddr, PhysPageNum};
use boot_memory::boot_memory;
pub use flags::PTEFlags;
use frame_allocator::get_free_frames;
pub use frame_allocator::{frame_alloc, FrameTracker};
pub use memory_set::{
    kernel_token, map_kernel_stack, unmap_kernel_stack, FaultAccess, FaultResult, FutexKey,
    MapPermission, MemorySet,
};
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
pub use memory_set::{kernel_buffer_phys, replace_current_mm};

/// 依次确定启动内存布局，并初始化堆、页帧分配器和内核地址空间。
pub fn init(boot_info: usize) {
    boot_memory::init(boot_info);
    heap_allocator::init_heap();
    frame_allocator::init_frame_allocator();
    #[cfg(target_arch = "riscv64")]
    {
        switch_mm(kernel_token());
        memory_set::remap_test();
    }
    #[cfg(target_arch = "loongarch64")]
    lazy_static::initialize(&memory_set::KERNEL_SPACE);
}

/// 内存容量统一使用字节，显示单位由调用方决定。
pub struct MemoryStats {
    pub total_bytes: usize,
    pub free_bytes: usize,
}

pub fn memory_stats() -> MemoryStats {
    let memory = boot_memory();
    MemoryStats {
        total_bytes: memory.memory_end - memory.memory_start,
        free_bytes: get_free_frames() * crate::arch::config::PAGE_SIZE,
    }
}

/// 设备连续 DMA 分配专用的物理地址范围，右端点不含在内。
pub fn dma_region() -> core::ops::Range<PhysAddr> {
    let memory = boot_memory();
    PhysAddr::from(memory.dma_start)..PhysAddr::from(memory.dma_end)
}

/// Lifetime token for an attachment shared by all fragments of a mapping.
pub(crate) trait MappingLease: Send + Sync {
    fn fork(&self) -> alloc::sync::Arc<dyn MappingLease>;
}
