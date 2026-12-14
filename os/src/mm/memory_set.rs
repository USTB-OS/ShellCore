mod area;
mod elf;
mod fork;
mod kernel;
mod layout;
mod mapping;

pub(super) use area::MapArea;
use area::{MapType, VersionedArea};
use layout::VmLayout;
mod fault;
mod query;

pub use fault::{FaultAccess, FaultResult};

use super::id::*;
use super::{frame_alloc, FrameTracker};
use super::{pte::*, PTEFlags, PageTable};
#[allow(unused)]
use super::{PageSize, PhysAddr, PhysPageNum, VirtAddr, VirtPageNum};
use super::{StepByOne, VPNRange};
#[allow(unused)]
use crate::arch::config::*;
use crate::fs::File;
use crate::mm::PageSize::Page4K;
use crate::mm::{boot_memory, get_free_frames, mmap, UserBuffer, UserBufferSegment};
use crate::syscall::errno::Errno;
use crate::sync::{RwLock, RwLockReadGuard, RwLockWriteGuard};
use alloc::collections::BTreeMap;
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec;
use alloc::vec::Vec;
use core::arch::asm;
use core::sync::atomic::{AtomicU64, Ordering};
use spin::Mutex;

use lazy_static::*;

#[cfg(target_arch = "riscv64")]
use riscv::register::satp;

extern "C" {
    fn stext();
    fn etext();
    fn srodata();
    fn erodata();
    fn sdata();
    fn edata();
    fn sbss_with_stack();
    fn ebss();
    fn ekernel();
    fn strampoline();
}

lazy_static! {
    /// The kernel's initial memory mapping(kernel address space)
    ///
    /// 不含内核栈的映射，内核栈由栈分配器在每个线程创建时单独映射
    pub(super) static ref KERNEL_SPACE: MemorySet = MemorySet::new_kernel();
}

/// the kernel token
pub fn kernel_token() -> usize {
    KERNEL_SPACE.token()
}

/// exec 和退出放弃当前地址空间时，先刷新旧翻译，再切换到目标页表。
#[cfg(target_arch = "riscv64")]
pub fn replace_current_mm(old: Option<&MemorySet>, next: Option<&MemorySet>) {
    if let Some(old) = old {
        old.flush_tlb_targets();
    }
    super::switch_mm(next.map_or_else(kernel_token, MemorySet::token));
}

/// 建立内核栈映射。栈编号和复用策略由进程模块负责。
pub fn map_kernel_stack(bottom: usize, top: usize) {
    KERNEL_SPACE.push(
        MapArea::new(
            bottom.into(),
            top.into(),
            MapType::Framed,
            MapPermission::R | MapPermission::W,
            PageSize::Page4K,
        ),
        None,
        bottom,
    );
    #[cfg(target_arch = "riscv64")]
    flush_kernel_tlb_targets();
}

/// 先撤销映射，再刷新共享内核页表的翻译，最后释放页帧。
pub fn unmap_kernel_stack(bottom: usize) {
    let frames = KERNEL_SPACE.remove_area_with_start_vpn(VirtAddr::from(bottom).std_floor());
    #[cfg(target_arch = "riscv64")]
    flush_kernel_tlb_targets();
    drop(frames);
}

/// RISC-V 驱动使用内核缓冲区的物理起点。直接映射范围由启动布局决定。
#[cfg(target_arch = "riscv64")]
pub fn kernel_buffer_phys(addr: usize, len: usize) -> Option<PhysAddr> {
    let memory = boot_memory();
    let end = addr.checked_add(len)?;
    if addr >= (memory.memory_start | UNCACHED_KERNEL_BASE)
        && end <= (memory.memory_end | UNCACHED_KERNEL_BASE)
    {
        return Some(PhysAddr::from(addr & !UNCACHED_KERNEL_BASE));
    }
    KERNEL_SPACE.translate_va(VirtAddr::from(addr))
}

static NEXT_MEMORY_SET_ID: AtomicU64 = AtomicU64::new(1);
static NEXT_FUTEX_MAPPING_ID: AtomicU64 = AtomicU64::new(1);

fn memory_set_id_alloc() -> u64 {
    let id = NEXT_MEMORY_SET_ID.fetch_add(1, Ordering::Relaxed);
    assert_ne!(id, 0, "MemorySet identity space exhausted");
    id
}

fn futex_mapping_id_alloc() -> u64 {
    let id = NEXT_FUTEX_MAPPING_ID.fetch_add(1, Ordering::Relaxed);
    assert_ne!(id, 0, "futex mapping identity space exhausted");
    id
}

/// Invalidate shared kernel mappings under every active user ASID.
#[cfg(target_arch = "riscv64")]
fn flush_kernel_tlb_targets() {
    use core::sync::atomic::{fence, Ordering};

    fence(Ordering::SeqCst);
    let local_bit = 1usize << crate::get_hart_id();
    for (token, harts) in crate::arch::mm::tlb::active_tokens() {
        let asid = (token >> 44) & 0xffff;
        if harts & local_bit != 0 {
            crate::arch::mm::flush_tlb_for_asid(asid);
        }
        let remote_harts = harts & !local_bit;
        if remote_harts != 0 {
            crate::arch::sbi::remote_sfence_vma_asid(remote_harts, asid);
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum FutexKey {
    /// A futex explicitly marked FUTEX_PRIVATE_FLAG.
    Private { mm: u64, address: usize },
    /// A futex operation without FUTEX_PRIVATE_FLAG. Its backing object
    /// determines whether it is mm-local or truly cross-process shared.
    Shared {
        object: FutexSharedObject,
        offset: usize,
    },
}

/// Stable backing-object domains for shared futex operations.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum FutexSharedObject {
    /// Linux's mm-shared domain for a non-private operation on a private VMA.
    Mm(u64),
    /// A MAP_SHARED anonymous mapping retained across fork and VMA splits.
    AnonymousMapping(u64),
    /// A shared file mapping, identified by its backing inode.
    File(u64),
}

/// address space
///
/// 在锁粒度细化后约定锁序：areas -> MapArea 元数据 -> PageTable。
///
/// `MapArea::data_frames` 是驻留页的所有权表。它有自己的短临界区，
/// 并且在已经拿到页表锁后访问；这样普通缺页可以只持有 VMA 的读锁，
/// 而布局修改仍由 VMA 写锁排他。
///
/// 如果有解除映射，在 PageTable 修改后调用 flush_tlb_targets() 刷新 tlb，再释放旧帧
pub struct MemorySet {
    /// 不可修改
    asid: ASIDHandle,
    /// Monotonic address-space identity used by private/anonymous futex keys.
    mm_id: u64,
    /// 起始页号（含）-> 映射区域
    pub(super) layout: RwLock<VmLayout>,
    /// 页表，单独持有自身页帧
    /// Address translation is always passed this `MemorySet` explicitly, so
    /// a caller-held `Arc<MemorySet>` keeps the page table alive throughout
    /// the pin/fault-in operation.
    pub(super) page_table: RwLock<PageTable>,
}

impl MemorySet {
    /// Create a new empty `MemorySet`.
    fn new_bare() -> Self {
        let page_table = RwLock::new(PageTable::new());
        let asid: ASIDHandle = asid_alloc().into();
        let memory_set = Self {
            page_table,
            asid,
            mm_id: memory_set_id_alloc(),
            layout: RwLock::new(VmLayout::default()),
        };
        memory_set
    }

    /// Get the page table token
    /// 不得再被用于构建页表进行用户空间地址翻译
    pub fn token(&self) -> usize {
        let pt = self.page_table.read();
        #[cfg(target_arch = "riscv64")]
        {
            return pt.token(self.asid());
        }
        #[cfg(target_arch = "loongarch64")]
        {
            pt.token()
        }
    }
    pub fn asid(&self) -> usize {
        self.asid.0
    }
    /// Invalidate this address space on every hart currently running it.
    ///
    /// Call this after changing a PTE and before releasing a frame that used
    /// to be reachable through that PTE. OpenSBI completes remote fences before
    /// returning, so callers may safely drop such frames afterwards.
    #[cfg(target_arch = "riscv64")]
    fn flush_tlb_targets(&self) {
        use core::sync::atomic::{fence, Ordering};

        // Publish the PTE update before observing the active-hart set. A hart
        // published afterwards enters only after the new PTE is visible.
        fence(Ordering::SeqCst);
        let targets = crate::arch::mm::tlb::running_harts(self.token());
        if targets == 0 {
            return;
        }

        let local_bit = 1usize << crate::get_hart_id();
        if targets & local_bit != 0 {
            crate::arch::mm::flush_tlb_for_asid(self.asid());
        }
        let remote_targets = targets & !local_bit;
        if remote_targets != 0 {
            crate::arch::sbi::remote_sfence_vma_asid(remote_targets, self.asid());
        }
    }

    #[cfg(target_arch = "loongarch64")]
    fn flush_tlb_targets(&self) {
        crate::arch::mm::tlb::flush_tlb_targets(self.token(), self.asid());
    }

    /// 只刷新本核 TLB
    ///
    /// 用于“无效 -> 有效”的新映射和置脏位：远程核从未缓存过有效翻译
    fn flush_tlb_local(&self) {
        crate::arch::mm::flush_tlb_for_asid(self.asid());
    }
    /// 移除映射区域，返回被解除映射的页帧
    fn remove_area_with_start_vpn(&self, start_vpn: VirtPageNum) -> Vec<FrameTracker> {
        let mut areas = self.layout.write();
        if let Some(area_arc) = areas.regions.get(&start_vpn).cloned() {
            let mut area = area_arc.write();
            let mut pt = self.page_table.write();
            let frames = area.unmap(&mut pt);
            drop(pt);
            drop(area);
            areas.regions.remove(&start_vpn);
            frames
        } else {
            Vec::new()
        }
    }
    /// Add a new MapArea into this MemorySet.
    /// Assuming that there are no conflicts in the virtual address
    /// space.
    fn push(&self, map_area: MapArea, data: Option<&[u8]>, start_va: usize) {
        let key = map_area.vpn_range.get_start();
        let start = map_area.vpn_range.get_start().0 * PAGE_SIZE;
        let end = map_area.vpn_range.get_end().0 * PAGE_SIZE;
        let permission = map_area.map_perm;
        let area_arc = Arc::new(VersionedArea::new(map_area));

        // 按照约定先插入 areas 再映射页表
        let mut areas = self.layout.write();
        areas.regions.insert(key, area_arc.clone());
        let mut area = area_arc.write();
        let mut pt = self.page_table.write();
        area.map(&mut pt);
        if let Some(data) = data {
            area.copy_data(data, start_va);
        }
        drop(pt);
        drop(area);
        drop(areas);

        trace!("map area: [{:#x}, {:#x}), {:?}", start, end, permission);
    }
    /// 将虚拟地址翻译为物理地址
    /// 
    /// 仅允许用于**内核空间**地址翻译
    /// （因为只有内核空间页表满足 'static，能保证映射不变）
    fn translate_va(&self, va: VirtAddr) -> Option<PhysAddr> {
        let vpn = va.std_floor();
        let areas = self.layout.read();
        let area_arc = areas.predecessor(vpn)?;
        let area = area_arc.read();
        if !area.contains(vpn) {
            return None;
        }
        self.page_table.read().translate_va(va)
    }

    /// Resolve the identity used to look up a futex wait queue.
    ///
    /// For private and anonymous mappings the queue is keyed by `(mm, user
    /// virtual address)`, rather than the current PTE's physical address. A
    /// COW write can replace that PTE while a waiter is asleep, but it cannot
    /// change this identity. `FUTEX_PRIVATE_FLAG` and the Linux-style
    /// mm-shared anonymous domain remain distinct.
    /// Shared mappings use stable backing-object identities, never the current
    /// PTE or physical frame. This keeps waiters and wakers together across
    /// lazy population, COW, page-cache replacement, and TLB invalidation.
    pub fn futex_key(&self, addr: usize, private_requested: bool) -> Option<FutexKey> {
        let va = VirtAddr::from(addr);
        let vpn = va.std_floor();
        let areas = self.layout.read();
        let area_arc = areas.predecessor(vpn)?;
        let area = area_arc.read();
        if !area.contains(vpn) || !area.map_perm.contains(MapPermission::U) {
            return None;
        }

        let mm = self.mm_id;
        if private_requested {
            return Some(FutexKey::Private {
                mm,
                address: va.0,
            });
        }
        area.shared_futex_key(mm, va)
    }
}

impl Drop for MemorySet {
    fn drop(&mut self) {
        #[cfg(target_arch = "loongarch64")]
        crate::arch::mm::tlb::retire_mm(self.token(), self.asid());

        #[cfg(target_arch = "riscv64")]
        {
            let token = self.token();
            self.flush_tlb_targets();
            // 页表帧所有权移交 tlb 层：若仍有核的 satp 指向该页表
            // （空闲核有意保留 warm satp 不切换），帧会延迟到最后一个
            // 核切换离开后才释放，不会因立即回收而破坏其它核的 satp。
            let frames = self.page_table.write().take_frames();
            crate::arch::mm::tlb::remove_token(token, frames);
        }
    }
}
bitflags! {
    /// map permission corresponding to that in pte: `R W X U`
    pub struct MapPermission: u8 {
        ///Readable
        const R = 1 << 1;
        ///Writable
        const W = 1 << 2;
        ///Excutable
        const X = 1 << 3;
        ///Accessible in U mode
        const U = 1 << 4;
    }
}

/// test map function in page table
#[allow(unused)]
pub(super) fn remap_test() {
    let kernel_space = &KERNEL_SPACE;
    // 高半地址相加会溢出 usize，用 start + (end - start) / 2 求中点
    let mid_text: VirtAddr = (stext as *const () as usize
        + (etext as *const () as usize - stext as *const () as usize) / 2)
        .into();
    let mid_rodata: VirtAddr = (srodata as *const () as usize
        + (erodata as *const () as usize - srodata as *const () as usize) / 2)
        .into();
    let mid_data: VirtAddr = (sdata as *const () as usize
        + (edata as *const () as usize - sdata as *const () as usize) / 2)
        .into();
    let pt = kernel_space.page_table.read();
    assert!(!pt.translate(mid_text.std_floor()).unwrap().writable(),);
    assert!(!pt.translate(mid_rodata.std_floor()).unwrap().writable(),);
    assert!(!pt.translate(mid_data.std_floor()).unwrap().executable(),);
    println!("remap_test passed!");
}
