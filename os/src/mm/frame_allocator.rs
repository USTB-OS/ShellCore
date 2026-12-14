use super::{PageSize, PhysAddr, PhysPageNum};
use crate::{drivers::block::cache::free_up_mem_space, mm::boot_memory, sync::MPSafeCell};
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::fmt::{self, Debug, Formatter};
use lazy_static::*;

/// 用 Arc 替代了原有的引用计数器
pub type FrameTracker = Arc<Frame>;

/// tracker for physical page frame allocation and deallocation
/// 引用计数挪至外层 Arc 包装
pub struct Frame {
    /// physical page number
    pub(super) ppn: PhysPageNum,
    /// 页大小
    pub(super) page_size: PageSize,
}

impl Frame {
    /// 仅由 frame_alloc 构造，所有页帧在交给调用方前清零。
    fn new(ppn: PhysPageNum, page_size: PageSize) -> Self {
        let frame = Self { ppn, page_size };
        frame.get_bytes_array().fill(0);
        frame
    }

    /// 访问分配时确定的整页数据。调用方须在借用期间独占这段内存，
    /// 共享 FrameTracker 的调用方仍需通过各自的锁协调访问。
    pub fn get_bytes_array(&self) -> &mut [u8] {
        let pa = PhysAddr::from(self.ppn);
        assert!(pa.actual_aligned(self.page_size));
        // 页帧在借用期间不会归还分配器，缓存窗口覆盖整段连续内存。
        unsafe {
            core::slice::from_raw_parts_mut(pa.get_cached_addr() as *mut u8, self.page_size.size())
        }
    }

    /// 写时复制的源帧可能仍被其他进程读取，不能为它创建独占切片。
    pub(super) fn copy_for_cow(&self) -> Option<FrameTracker> {
        let frame = frame_alloc(self.page_size)?;
        let dst = frame.get_bytes_array();
        let src = PhysAddr::from(self.ppn).get_cached_addr() as *const u8;
        // 源帧在复制期间由调用方持有，新分配的目标帧等长且与源帧不重叠。
        unsafe { core::ptr::copy_nonoverlapping(src, dst.as_mut_ptr(), dst.len()) };
        Some(frame)
    }
}

impl Debug for Frame {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        f.write_fmt(format_args!("Frame:PPN=0x{:x}", self.ppn.0))
    }
}

impl Drop for Frame {
    fn drop(&mut self) {
        frame_dealloc(self.ppn, self.page_size);
    }
}

trait FrameAllocator {
    fn new() -> Self;
    fn alloc(&mut self, page_size: PageSize) -> Option<PhysPageNum>;
    fn alloc_std(&mut self) -> Option<PhysPageNum>;
    fn alloc_mega(&mut self) -> Option<PhysPageNum>;
    fn alloc_giga(&mut self) -> Option<PhysPageNum>;
    fn dealloc(&mut self, ppn: PhysPageNum, page_size: PageSize);
}
/// an implementation for frame allocator
/// 当前实现与伙伴系统有相似处
/// 如果发现偏移未对齐，则自动向上取整并把中间放进recycled
/// 同时，分配页时优先从本级回收页中取，其次从更大页拆分
/// 1G页虽然理论支持但硬件内存不满足
struct StackFrameAllocator {
    current: usize,
    end: usize,
    recycled_std: Vec<usize>,
    recycled_mega: Vec<usize>,
    // 注：当前内存其实不够分配1G大页，但架构支持，所以仍然这样写
    recycled_giga: Vec<usize>,
}

impl StackFrameAllocator {
    fn init(&mut self, l: PhysPageNum, r: PhysPageNum) {
        self.current = l.0;
        self.end = r.0;
    }
    // 按大页优先顺序回收范围内的页
    fn recycle_range(&mut self, mut pos: usize, end: usize) {
        let mega = PageSize::Page2M.num_pages();
        let giga = PageSize::Page1G.num_pages();
        while pos < end {
            if pos % giga == 0 && end - pos >= giga {
                self.recycled_giga.push(pos);
                pos += giga;
            } else if pos % mega == 0 && end - pos >= mega {
                self.recycled_mega.push(pos);
                pos += mega;
            } else {
                self.recycled_std.push(pos);
                pos += 1;
            }
        }
    }
    // 拆分大页到多个小页（未使用的放到回收栈）， 返回第一个页号
    fn split_into(base: usize, total: usize, unit: usize, recycler: &mut Vec<usize>) -> usize {
        for i in 1..total {
            recycler.push(base + i * unit);
        }
        base
    }
    /// 注意是标准页
    fn free_frames(&self) -> usize {
        // 未曾分配过的页框数 (end - current) + 已经被释放回收的页框数
        (self.end - self.current) +
        self.recycled_std.len()*PageSize::Page4K.num_pages() +
        self.recycled_mega.len()*PageSize::Page2M.num_pages() +
        self.recycled_giga.len()*PageSize::Page1G.num_pages()
    }
}
pub(super) fn get_free_frames() -> usize {
    FRAME_ALLOCATOR.exclusive_access().free_frames()
}
impl FrameAllocator for StackFrameAllocator {
    fn new() -> Self {
        Self {
            current: 0,
            end: 0,
            recycled_std: Vec::new(),
            recycled_mega: Vec::new(),
            recycled_giga: Vec::new(),
        }
    }
    fn alloc(&mut self, page_size: PageSize) -> Option<PhysPageNum> {
        match page_size {
            PageSize::Page4K => self.alloc_std(),
            PageSize::Page2M => self.alloc_mega(),
            PageSize::Page1G => self.alloc_giga(),
        }
    }
    fn alloc_std(&mut self) -> Option<PhysPageNum> {
        // 优先直接从标准页链表取
        if let Some(ppn) = self.recycled_std.pop() {
            Some(ppn.into())
        } else if let Some(mega_ppn) = self.recycled_mega.pop() {
            // 其次从 2MB 大页回收链表拆分
            let mega_pages = PageSize::Page2M.num_pages();
            Some(Self::split_into(mega_ppn, mega_pages, 1, &mut self.recycled_std).into())
        } else if self.current < self.end {
            self.current += 1;
            Some((self.current - 1).into())
        } else if let Some(giga_ppn) = self.recycled_giga.pop() {
            // 两级拆分
            let mega_pages = PageSize::Page2M.num_pages();
            let mega_in_giga = PageSize::Page1G.num_pages() / mega_pages;
            let first_mega = Self::split_into(giga_ppn, mega_in_giga, mega_pages, &mut self.recycled_mega);
            Some(Self::split_into(first_mega, mega_pages, 1, &mut self.recycled_std).into())
        } else {
            None
        }
    }
    fn alloc_mega(&mut self) -> Option<PhysPageNum> {
        let mega_pages = PageSize::Page2M.num_pages();
        // 优先直接取
        if let Some(ppn) = self.recycled_mega.pop() {
            return Some(ppn.into());
        // 其次拆分1G
        } else if let Some(giga_ppn) = self.recycled_giga.pop() {
            let mega_in_giga = PageSize::Page1G.num_pages() / mega_pages;
            return Some(Self::split_into(giga_ppn, mega_in_giga, mega_pages, &mut self.recycled_mega).into());
        }
        // 回收页不满足要求，确保对齐后分配新的
        let aligned_current = ((self.current + mega_pages - 1) / mega_pages) * mega_pages;
        if aligned_current + mega_pages > self.end {
            None
        } else {
            self.recycle_range(self.current, aligned_current);
            self.current = aligned_current + mega_pages;
            Some(aligned_current.into())
        }
    }
    fn alloc_giga(&mut self) -> Option<PhysPageNum> {
        let giga_pages = PageSize::Page1G.num_pages();
        if let Some(ppn) = self.recycled_giga.pop() {
            return Some(ppn.into());
        }
        // 确保对齐后分配新的
        let aligned_current = ((self.current + giga_pages - 1) / giga_pages) * giga_pages;
        if aligned_current + giga_pages > self.end {
            None
        } else {
            self.recycle_range(self.current, aligned_current);
            self.current = aligned_current + giga_pages;
            Some(aligned_current.into())
        }
    }
    fn dealloc(&mut self, ppn: PhysPageNum, page_size: PageSize) {
        let ppn_val = ppn.0;
        // validity check: 按页大小检查对应回收链表防止重复释放
        let already_freed = match page_size {
            PageSize::Page4K => self.recycled_std.contains(&ppn_val),
            PageSize::Page2M => self.recycled_mega.contains(&ppn_val),
            PageSize::Page1G => self.recycled_giga.contains(&ppn_val),
        };
        if ppn_val >= self.end || already_freed {
            panic!("Frame ppn=0x{:x} has not been allocated!", ppn_val);
        }           
        // 按页大小回收
        match page_size {
            PageSize::Page4K => self.recycled_std.push(ppn_val),
            PageSize::Page2M => self.recycled_mega.push(ppn_val),
            PageSize::Page1G => self.recycled_giga.push(ppn_val),
        }
    }
}

type FrameAllocatorImpl = StackFrameAllocator;

lazy_static! {
    /// frame allocator instance through lazy_static!
    static ref FRAME_ALLOCATOR: MPSafeCell<FrameAllocatorImpl> =
        MPSafeCell::new(FrameAllocatorImpl::new());
}
/// 使用运行期堆之后剩余的物理区间初始化页帧分配器。
pub(super) fn init_frame_allocator() {
    let memory = boot_memory();
    FRAME_ALLOCATOR.exclusive_access().init(
        PhysAddr::from(memory.frame_start).std_ceil(),
        PhysAddr::from(memory.frame_end).std_floor(),
    );
}

/// Allocate a physical page frame in FrameTracker style
pub fn frame_alloc(page_size: PageSize) -> Option<FrameTracker> {
    let free_space = get_free_frames();

    if free_space <= PageSize::Page2M.num_pages() * 10 {
        free_up_mem_space(PageSize::Page2M.num_pages() * 50);
        warn!("frame_alloc: free space is low, try to free up memory space");
    }

    let ppn = {
        let mut allocator = FRAME_ALLOCATOR.exclusive_access();
        allocator.alloc(page_size)
    };

    let ppn = if ppn.is_none() {
        let mut times = 0;
        let mut freed_frames = 0;
        loop {
            if times >= 10 {
                // 尝试多次回收后仍无法分配，认为内存不足
                return None;
            }
            free_up_mem_space(PageSize::Page2M.num_pages());
            let mut allocator = FRAME_ALLOCATOR.exclusive_access();
            let ppn = allocator.alloc(page_size);
            if let Some(ppn) = ppn {
                break ppn;
            }
            times += 1;
        }
    } else {
        ppn.unwrap()
    };

    let frame = FrameTracker::new(Frame::new(ppn, page_size));
    Some(frame)
}
/// Deallocate a physical page frame with a given ppn
#[inline(always)]
fn frame_dealloc(ppn: PhysPageNum, page_size: PageSize) {
    FRAME_ALLOCATOR.exclusive_access().dealloc(ppn, page_size);
}

#[allow(unused)]
/// a simple test for frame allocator
fn frame_allocator_test() {
    let mut v: Vec<FrameTracker> = Vec::new();
    for i in 0..5 {
        let frame = frame_alloc(PageSize::Page4K).unwrap();
        println!("{:?}", frame);
        v.push(frame);
    }
    v.clear();
    for i in 0..5 {
        let frame = frame_alloc(PageSize::Page4K).unwrap();
        println!("{:?}", frame);
        v.push(frame);
    }
    drop(v);
    println!("frame_allocator_test passed!");
}
