//! 页表定义、映射管理与地址翻译。用户内存读写见 [`super::user_access`]。

use super::{
    frame_alloc, pte::*, FrameTracker, PTEFlags, PhysAddr, PhysPageNum, VirtAddr, VirtPageNum,
};
use crate::arch::config::PAGE_SIZE;
use alloc::vec;
use alloc::vec::Vec;

/// 页大小，单位Bytes
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PageSize {
    Page4K = 1 << 12,           // 4KB
    Page2M = 1 << (12 + 9),     // 2MB
    Page1G = 1 << (12 + 9 + 9), // 1GB
}

impl PageSize {
    // 页大小对应的字节数
    pub fn size(&self) -> usize {
        self.clone() as usize
    }
    // 页大小对应的位数，如4KB对应12位
    pub fn size_bits(&self) -> usize {
        self.size().trailing_zeros() as usize
    }
    // 对应基本页的倍数
    pub fn num_pages(&self) -> usize {
        self.size() / PAGE_SIZE
    }
    // 页表层数，0表示根页表项直接映射
    pub fn walk_level(&self) -> usize {
        match self {
            PageSize::Page4K => 2,
            PageSize::Page2M => 1,
            PageSize::Page1G => 0,
        }
    }
}

/// 页表结构体
///
/// rv 下所有页表的根页表的 256..512 项会复制内核初始化阶段创建的内容。
/// 用户不能修改这些项，内核在第一个用户进程创建后也不应再修改会改动自身根页表的内容。
pub struct PageTable {
    // LA64也要求PAGE_SIZE对齐
    root_ppn: PhysPageNum,
    /// 页表节点的所有权，析构时会自动释放
    /// 用户不应把内核页表的节点插入
    frames: Vec<FrameTracker>,
}

/// Assume that it won't oom when creating/mapping.
impl PageTable {
    /// Create a new page table
    pub fn new() -> Self {
        let frame = frame_alloc(PageSize::Page4K).unwrap();
        PageTable {
            root_ppn: frame.ppn,
            frames: vec![frame],
        }
    }
    /* 弃用，可能有生命周期问题
    /// 从现有页表创建一个新的页表，复制内核高半的根项
    pub fn alias_of(other: &PageTable) -> Self {
        Self {
            root_ppn: other.root_ppn,
            frames: Vec::new(),
        }
    }
    */
    /// 复制内核根页表的高半根项到当前页表。
    ///
    /// 根项指向的下级表仍由内核页表持有；用户页表只拥有自己的根表
    /// 与低半下级表，因此析构时不会回收这些共享页表。内核栈在根项 511
    /// 下更新，所有用户页表会立即看到同一份映射。
    #[cfg(target_arch = "riscv64")]
    pub fn share_kernel_half(&mut self, kernel: &PageTable) {
        const KERNEL_ROOT_START: usize = 256;

        let mut entries = [PageTableEntry::empty(); KERNEL_ROOT_START];
        entries.copy_from_slice(&kernel.root_ppn.get_pte_array()[KERNEL_ROOT_START..]);
        self.root_ppn.get_pte_array()[KERNEL_ROOT_START..].copy_from_slice(&entries);
    }

    /* 页表遍历/创建相关方法 */

    /// Find PageTableEntry by VirtPageNum, create a frame for a 4KB page table if not exist
    #[cfg(target_arch = "riscv64")]
    fn find_pte_create(
        &mut self,
        vpn: VirtPageNum,
        page_size: PageSize,
    ) -> Option<&mut PageTableEntry> {
        let idxs = vpn.indexes();
        let mut ppn = self.root_ppn;
        let mut result: Option<&mut PageTableEntry> = None;
        for (i, idx) in idxs.iter().enumerate() {
            let pte = &mut ppn.get_pte_array()[*idx];
            if i == page_size.walk_level() {
                result = Some(pte);
                break;
            }
            if !pte.is_valid() {
                let frame = frame_alloc(PageSize::Page4K).unwrap();
                *pte = PageTableEntry::new(frame.ppn, PTEFlags::V);
                self.frames.push(frame);
            }
            ppn = pte.ppn();
        }
        result
    }
    #[cfg(target_arch = "loongarch64")]
    // 参考了loongarch rocre
    fn find_pte_create(
        &mut self,
        vpn: VirtPageNum,
        page_size: PageSize,
    ) -> Option<&mut PageTableEntry> {
        let idxs = vpn.indexes();
        let mut ppn = self.root_ppn;
        let mut result: Option<&mut PageTableEntry> = None;
        for (i, idx) in idxs.iter().enumerate() {
            let pte = &mut ppn.get_pte_array()[*idx];
            if i == page_size.walk_level() {
                if i != 2 {
                    // 页表提前结束，设置大页
                    pte.set_huge_page();
                }
                result = Some(pte);
                break;
            }
            if pte.is_empty() {
                let frame = frame_alloc(PageSize::Page4K).unwrap();
                *pte = PageTableEntry::new_dir(frame.ppn);
                self.frames.push(frame);
            }
            ppn = pte.ppn();
        }
        result
    }

    /// Find PageTableEntry by VirtPageNum
    ///
    /// 找到后读取一份，不返回可变引用
    #[cfg(target_arch = "riscv64")]
    pub fn find_pte(&self, vpn: VirtPageNum) -> Option<(PageTableEntry, PageSize)> {
        let idxs = vpn.indexes();
        let mut ppn = self.root_ppn;
        for (i, idx) in idxs.iter().enumerate() {
            let pte = ppn.get_pte_array_ref()[*idx];
            //println!("find_pte: vpn = {:?}, i = {}", vpn, i);
            // 标准页叶子节点需要v，大页叶子节点有rwx任一即可
            if (i == 2 && pte.is_valid())
                || (i < 2 && (pte.readable() || pte.writable() || pte.executable()))
            {
                let page_size = match i {
                    0 => PageSize::Page1G,
                    1 => PageSize::Page2M,
                    2 => PageSize::Page4K,
                    _ => unreachable!(),
                };
                return Some((pte, page_size));
            }
            // 如果不是叶子节点但无效，说明没有映射
            if !pte.is_valid() {
                return None;
            }
            ppn = pte.ppn();
        }
        None
    }
    #[cfg(target_arch = "loongarch64")]
    pub fn find_pte(&self, vpn: VirtPageNum) -> Option<(PageTableEntry, PageSize)> {
        let idxs = vpn.indexes();
        let mut ppn = self.root_ppn;
        for (i, idx) in idxs.iter().enumerate() {
            let pte = ppn.get_pte_array_ref()[*idx];
            //println!("find_pte: vpn = {:?}, i = {}", vpn, i);
            if pte.is_empty() {
                //println!("find_pte: vpn = {:?}, i = {}, pte is empty", vpn, i);
                return None;
            }
            if i == 2 || (pte.is_huge_page()) {
                return Some((
                    pte,
                    match i {
                        0 => PageSize::Page1G,
                        1 => PageSize::Page2M,
                        2 => PageSize::Page4K,
                        _ => unreachable!(),
                    },
                ));
            }
            ppn = pte.ppn();
        }
        None
    }
    /// 从虚拟页号找到页表项的可变引用
    ///
    /// 需要在页表写锁内完成对本函数返回的 PTE 的修改
    #[cfg(target_arch = "riscv64")]
    pub(crate) fn find_pte_mut(
        &mut self,
        vpn: VirtPageNum,
    ) -> Option<(&mut PageTableEntry, PageSize)> {
        let idxs = vpn.indexes();
        let mut ppn = self.root_ppn;
        for (i, idx) in idxs.iter().enumerate() {
            let pte = &mut ppn.get_pte_array()[*idx];
            if (i == 2 && pte.is_valid())
                || (i < 2 && (pte.readable() || pte.writable() || pte.executable()))
            {
                let page_size = match i {
                    0 => PageSize::Page1G,
                    1 => PageSize::Page2M,
                    2 => PageSize::Page4K,
                    _ => unreachable!(),
                };
                return Some((pte, page_size));
            }
            if !pte.is_valid() {
                return None;
            }
            ppn = pte.ppn();
        }
        None
    }
    #[cfg(target_arch = "loongarch64")]
    pub(crate) fn find_pte_mut(
        &mut self,
        vpn: VirtPageNum,
    ) -> Option<(&mut PageTableEntry, PageSize)> {
        let idxs = vpn.indexes();
        let mut ppn = self.root_ppn;
        for (i, idx) in idxs.iter().enumerate() {
            let pte = &mut ppn.get_pte_array()[*idx];
            if pte.is_empty() {
                return None;
            }
            if i == 2 || pte.is_huge_page() {
                let page_size = match i {
                    0 => PageSize::Page1G,
                    1 => PageSize::Page2M,
                    2 => PageSize::Page4K,
                    _ => unreachable!(),
                };
                return Some((pte, page_size));
            }
            ppn = pte.ppn();
        }
        None
    }
    /// set the map between virtual page number and physical page number
    #[allow(unused)]
    #[cfg(target_arch = "riscv64")]
    pub fn map(
        &mut self,
        vpn: VirtPageNum,
        ppn: PhysPageNum,
        flags: PTEFlags,
        page_size: PageSize,
    ) {
        let pte = self.find_pte_create(vpn, page_size).unwrap();
        assert!(!pte.is_valid(), "vpn {:?} is mapped before mapping", vpn);

        let mut final_flags = flags | PTEFlags::V | PTEFlags::A;

        // Supervisor mappings must not depend on the user trap handler to set D.
        if flags.contains(PTEFlags::W) && !flags.contains(PTEFlags::U) {
            final_flags |= PTEFlags::D;
        }

        *pte = PageTableEntry::new(ppn, final_flags);
    }
    #[allow(unused)]
    #[cfg(target_arch = "loongarch64")]
    pub fn map(
        &mut self,
        vpn: VirtPageNum,
        ppn: PhysPageNum,
        flags: PTEFlags,
        page_size: PageSize,
    ) {
        let pte = self.find_pte_create(vpn, page_size).unwrap();
        assert!(pte.is_empty(), "vpn {:?} is mapped before mapping", vpn);
        *pte = PageTableEntry::new_defualt(ppn);
        *pte = PageTableEntry {
            bits: pte.bits | from_riscv_flags(flags).bits() as usize,
        };
        if (flags & PTEFlags::W) != PTEFlags::empty() {
            // pte.set_dirty(); // 现在改为写入才在handler里设置
        }
    }
    /// remove the map between virtual page number and physical page number
    #[allow(unused)]
    pub fn unmap(&mut self, vpn: VirtPageNum) {
        let (pte, _page_size) = self.find_pte_mut(vpn).unwrap();
        assert!(pte.is_valid(), "vpn {:?} is invalid before unmapping", vpn);
        *pte = PageTableEntry::empty();
    }

    /// 迁移一个页表项到另一个虚拟页号，要求源页号已映射，目标页号未映射
    pub(crate) fn move_entry(
        &mut self,
        src: VirtPageNum,
        dst: VirtPageNum,
        page_size: PageSize,
    ) -> bool {
        if src == dst {
            return true;
        }

        let Some((entry, src_page_size)) = self.find_pte(src) else {
            return false;
        };
        if !entry.is_valid() || src_page_size != page_size {
            return false;
        }
        if self.translate(dst).is_some_and(|pte| pte.is_valid()) {
            return false;
        }

        let Some(dst_pte) = self.find_pte_create(dst, page_size) else {
            return false;
        };
        if dst_pte.is_valid() {
            return false;
        }
        *dst_pte = entry;

        let Some((src_pte, src_page_size)) = self.find_pte_mut(src) else {
            unreachable!("source PTE disappeared while page table write lock is held");
        };
        debug_assert_eq!(src_page_size, page_size);
        *src_pte = PageTableEntry::empty();
        true
    }

    /// get the page table entry from the virtual page number
    pub fn translate(&self, vpn: VirtPageNum) -> Option<PageTableEntry> {
        self.find_pte(vpn).map(|(pte, _)| pte)
    }
    pub fn translate_and_get_size(&self, vpn: VirtPageNum) -> Option<(PageTableEntry, PageSize)> {
        self.find_pte(vpn)
    }
    pub fn translate_create(
        &mut self,
        vpn: VirtPageNum,
        page_size: PageSize,
    ) -> Option<PageTableEntry> {
        self.find_pte_create(vpn, page_size).map(|pte| *pte)
    }
    pub fn set_flags(&mut self, vpn: VirtPageNum, flags: PTEFlags, page_size: PageSize) {
        let ppn = self.translate(vpn).unwrap().ppn();
        self.set_entry(vpn, ppn, flags);
    }
    #[cfg(target_arch = "riscv64")]
    pub fn set_entry(&mut self, vpn: VirtPageNum, ppn: PhysPageNum, flags: PTEFlags) {
        let (pte, _size) = self.find_pte_mut(vpn).unwrap();
        let mut final_flags = flags | PTEFlags::V | PTEFlags::A;
        if flags.contains(PTEFlags::W) && !flags.contains(PTEFlags::U) {
            final_flags |= PTEFlags::D;
        }
        *pte = PageTableEntry::new(ppn, final_flags);
    }
    #[cfg(target_arch = "loongarch64")]
    pub fn set_entry(&mut self, vpn: VirtPageNum, ppn: PhysPageNum, flags: PTEFlags) {
        let (pte, _size) = self.find_pte_mut(vpn).unwrap();
        *pte = PageTableEntry::new(ppn, flags | PTEFlags::V);
        if (flags & PTEFlags::W) != PTEFlags::empty() {
            pte.set_dirty();
        }
    }
    /// get the physical address from the virtual address
    pub fn translate_va(&self, va: VirtAddr) -> Option<PhysAddr> {
        self.find_pte(va.clone().std_floor()).map(|(pte, size)| {
            let aligned_pa: PhysAddr = pte.ppn().into();
            assert!(
                aligned_pa.actual_aligned(size),
                "translate_va: pa {:#x} is not aligned to page size {:#x}",
                aligned_pa.0,
                size.size()
            );
            let offset = va.actual_page_offset(size);
            // PhysAddr 约定存放真实物理地址；需要访存时由调用方自行
            // get_cached_addr()/get_uncached_addr()
            (aligned_pa.0 + offset).into()
        })
    }
    /// get the token from the page table
    #[cfg(target_arch = "riscv64")]
    pub fn token(&self, asid: usize) -> usize {
        8usize << 60 | ((asid & 0xffff) << 44) | self.root_ppn.0
    }
    #[cfg(target_arch = "loongarch64")]
    pub fn token(&self) -> usize {
        PhysAddr::from(self.root_ppn).0
    }
    /// 取出本页表拥有的全部页表帧，用于延迟释放
    pub fn take_frames(&mut self) -> Vec<FrameTracker> {
        core::mem::take(&mut self.frames)
    }
}
