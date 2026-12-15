//! Mapping metadata, resident frame ownership and per-area operations.

use super::*;

/// 区域元数据由读写锁保护。写入期间序号为奇数，释放写锁时恢复为偶数。
pub(in crate::mm) struct VersionedArea {
    state: RwLock<MapArea>,
    sequence: AtomicU64,
}

impl VersionedArea {
    pub(super) fn new(area: MapArea) -> Self {
        Self {
            state: RwLock::new(area),
            sequence: AtomicU64::new(0),
        }
    }

    pub(in crate::mm) fn read(&self) -> VersionedAreaReadGuard<'_> {
        VersionedAreaReadGuard {
            guard: self.state.read(),
        }
    }

    /// 写操作仅在本模块内进行，写锁守卫负责在释放时更新序号。
    pub(super) fn write(&self) -> VersionedAreaWriteGuard<'_> {
        let guard = self.state.write();
        let previous = self.sequence.fetch_add(1, Ordering::AcqRel);
        // 在写锁保护下这里的断言不应该触发
        assert_eq!(previous & 1, 0, "nested area write transaction");
        VersionedAreaWriteGuard { area: self, guard }
    }
}

pub(in crate::mm) struct VersionedAreaReadGuard<'a> {
    guard: RwLockReadGuard<'a, MapArea>,
}

impl core::ops::Deref for VersionedAreaReadGuard<'_> {
    type Target = MapArea;
    fn deref(&self) -> &Self::Target {
        &self.guard
    }
}

pub(super) struct VersionedAreaWriteGuard<'a> {
    area: &'a VersionedArea,
    guard: RwLockWriteGuard<'a, MapArea>,
}

impl core::ops::Deref for VersionedAreaWriteGuard<'_> {
    type Target = MapArea;
    fn deref(&self) -> &Self::Target {
        &self.guard
    }
}

impl core::ops::DerefMut for VersionedAreaWriteGuard<'_> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.guard
    }
}

/// 在写锁释放时（所有写操作完成后）版本号 +1，保证读者在检测到版本号为偶并记录后本写者已经完成所有修改。
/// 见写锁 Guard 处的注释，后续修改者在修改前会把版本号 +1，保证写一定能被读者检测到。
impl Drop for VersionedAreaWriteGuard<'_> {
    fn drop(&mut self) {
        let previous = self.area.sequence.fetch_add(1, Ordering::Release);
        // 在写锁保护下这里的断言不应该触发
        assert_eq!(previous & 1, 1, "area transaction ended outside a write");
    }
}

/// map area structure, controls a contiguous piece of virtual memory
pub(in crate::mm) struct MapArea {
    pub(super) vpn_range: VPNRange,
    /// Resident user frames are independent from VMA metadata.  A normal
    /// lazy fault only changes this ownership table and its PTE, so it does
    /// not need an exclusive VMA metadata transaction.
    pub(super) data_frames: Mutex<BTreeMap<VirtPageNum, FrameTracker>>,
    pub(super) map_type: MapType,
    pub(super) map_perm: MapPermission,
    pub(super) is_shared: bool,
    /// 阻止换出标志，目前的实现实际上无意义
    pub(super) is_locked: bool,
    // 记录文件信息和页偏移，其中页偏移的语义为映射起始页在文件中的页偏移量
    pub(super) backing_file: Option<(Arc<dyn File + Send + Sync>, usize)>,
    /// A private file mapping which initially maps clean page-cache frames.
    /// Writable pages are deliberately installed read-only and become private
    /// through the normal COW fault path on their first store.
    pub(super) page_cache_cow: bool,
    /// ELF may end file data in the middle of a page and extend the segment
    /// with BSS.  Such a tail is privately populated, then cleared starting
    /// at this virtual byte address.
    pub(super) file_zero_from: Option<usize>,
    /// 匿名共享映射登记，懒分配，用于子进程继承父进程的共享匿名映射
    ///
    /// 每次共享匿名映射缺页先查该表，如果存在则直接克隆 FrameTracker，
    /// 否则分配新的物理页并登记。
    pub(super) anonymous_shared_frames: Option<Arc<Mutex<BTreeMap<VirtPageNum, FrameTracker>>>>,
    /// Stable identity retained by VMA splits and fork copies. It is used only
    /// for shared anonymous futex keys, whose wait queues can outlive a VMA.
    futex_mapping_id: u64,
    /// Original mapping base used to retain a stable offset after VMA splits.
    futex_mapping_start: VirtPageNum,
    pub(super) page_size: PageSize,
}

impl MapArea {
    /// 默认为匿名非文件映射
    pub(super) fn new(
        start_va: VirtAddr,
        end_va: VirtAddr,
        map_type: MapType,
        map_perm: MapPermission,
        page_size: PageSize,
    ) -> Self {
        let start_vpn: VirtPageNum = start_va.std_floor();
        let end_vpn: VirtPageNum = end_va.std_ceil();
        Self {
            vpn_range: VPNRange::new(start_vpn, end_vpn),
            data_frames: Mutex::new(BTreeMap::new()),
            map_type,
            map_perm,
            is_shared: false,
            is_locked: false,
            page_size,
            backing_file: None,
            page_cache_cow: false,
            file_zero_from: None,
            anonymous_shared_frames: None,
            futex_mapping_id: futex_mapping_id_alloc(),
            futex_mapping_start: start_vpn,
        }
    }

    /// Return the frame backing a virtual page, including a page inside a
    /// huge-page mapping whose frame is recorded at the mapping's base VPN.
    pub(in crate::mm) fn frame_for_vpn(&self, vpn: VirtPageNum) -> Option<FrameTracker> {
        let start = self.vpn_range.get_start().0;
        if vpn.0 < start || vpn >= self.vpn_range.get_end() {
            return None;
        }
        let step = self.page_size.num_pages().max(1);
        let base = VirtPageNum(start + ((vpn.0 - start) / step) * step);
        let data_frames = self.data_frames.lock();
        data_frames
            .get(&base)
            .or_else(|| data_frames.get(&vpn))
            .cloned()
    }

    /// Whether this VMA is expected to own ordinary page frames in
    /// `data_frames`.  Generic user-buffer pins may fault only these mappings;
    /// PFN-style and kernel mappings need an explicit lifetime protocol.
    pub(in crate::mm) fn is_frame_backed_mapping(&self) -> bool {
        matches!(self.map_type, MapType::Framed | MapType::File)
    }

    pub(super) fn from_another(another: &Self) -> Self {
        Self {
            vpn_range: VPNRange::new(another.vpn_range.get_start(), another.vpn_range.get_end()),
            data_frames: Mutex::new(BTreeMap::new()),
            map_type: another.map_type,
            map_perm: another.map_perm,
            is_shared: another.is_shared,
            is_locked: another.is_locked,
            backing_file: another.backing_file.clone(),
            page_cache_cow: another.page_cache_cow,
            file_zero_from: another.file_zero_from,
            anonymous_shared_frames: another.anonymous_shared_frames.clone(),
            futex_mapping_id: another.futex_mapping_id,
            futex_mapping_start: another.futex_mapping_start,
            page_size: another.page_size,
        }
    }
    /// Remove one PTE and return its frame without dropping it.
    ///
    /// The caller must invalidate every active TLB before dropping the frame.
    pub(super) fn unmap_one(
        &mut self,
        page_table: &mut PageTable,
        vpn: VirtPageNum,
    ) -> Option<FrameTracker> {
        match self.map_type {
            MapType::Framed | MapType::File => {
                // Keep the ownership record until its PTE is gone.  The
                // resident-frame lock is never held while taking the page
                // table lock, matching the fault-side lock order.
                let frame = self.data_frames.lock().get(&vpn).cloned()?;

                // 共享文件映射需要先写回内容
                if self.is_shared {
                    if let Some((file, base_offset)) = &self.backing_file {
                        let file_page_offset =
                            *base_offset + (vpn.0 - self.vpn_range.get_start().0);
                        let man = &crate::fs::SHARED_PAGE_CACHE_MANAGER;
                        man.write_back_page_cache(file.get_stat().ino, file_page_offset);
                    }
                }

                page_table.unmap(vpn);
                let removed = self.data_frames.lock().remove(&vpn);
                debug_assert!(
                    removed.is_some(),
                    "resident frame disappeared during VMA write transaction"
                );
                Some(frame)
            }
            MapType::Identical | MapType::Windowed => {
                page_table.unmap(vpn);
                None
            }
            // BorrowedKernel contains no FrameTracker; only remove its PTE.
            MapType::BorrowedKernel => {
                if page_table.translate(vpn).is_some() {
                    page_table.unmap(vpn);
                }
                None
            }
            MapType::Guard => None,
        }
    }

    /// 用于 Split 时复制出相同属性的新区域
    pub(super) fn clone_meta_with_new_range(
        &self,
        start_vpn: VirtPageNum,
        end_vpn: VirtPageNum,
    ) -> Self {
        let backing_file = self.backing_file.as_ref().map(|(file, page_offset)| {
            (
                file.clone(),
                *page_offset + start_vpn.0 - self.vpn_range.get_start().0,
            )
        });
        Self {
            vpn_range: VPNRange::new(start_vpn, end_vpn),
            data_frames: Mutex::new(BTreeMap::new()), // 初始为空，由外面填充
            map_type: self.map_type,
            map_perm: self.map_perm,
            is_shared: self.is_shared,
            is_locked: self.is_locked,
            backing_file,
            page_cache_cow: self.page_cache_cow,
            file_zero_from: self.file_zero_from,
            anonymous_shared_frames: self.anonymous_shared_frames.clone(),
            futex_mapping_id: self.futex_mapping_id,
            futex_mapping_start: self.futex_mapping_start,
            page_size: self.page_size,
        }
    }
    /// 尝试分配物理页并建立映射，失败返回 false
    /// 为共享文件映射分配页缓存，为匿名映射分配物理页，私有文件映射分配物理页并从文件读取内容
    pub(super) fn try_map_one(
        &self,
        page_table: &mut PageTable,
        vpn: VirtPageNum,
        page_size: PageSize,
    ) -> bool {
        let (ppn, frame) = match self.map_type {
            MapType::Identical => (PhysPageNum(vpn.0), None),
            MapType::Windowed => {
                // `VirtPageNum` is always expressed in 4 KiB pages, including
                // when this PTE is a 2 MiB or 1 GiB leaf.  Remove the window
                // from the byte address before converting it back to a PPN;
                // shifting the window by `page_size` would clear the wrong VPN
                // bit for huge pages and encode a high-half address as a PA.
                let va = usize::from(VirtAddr::from(vpn));
                (PhysAddr::from(va & !CACHED_KERNEL_BASE).std_floor(), None)
            }
            MapType::Framed => {
                let frame = if let Some(shared_frames) = &self.anonymous_shared_frames {
                    let mut shared_frames = shared_frames.lock();
                    if let Some(shared_frame) = shared_frames.get(&vpn) {
                        shared_frame.clone()
                    } else {
                        let Some(frame) = frame_alloc(page_size) else {
                            return false;
                        };
                        shared_frames.insert(vpn, frame.clone());
                        frame
                    }
                } else {
                    let Some(frame) = frame_alloc(page_size) else {
                        return false;
                    };
                    frame
                };
                (frame.ppn, Some(frame))
            }
            MapType::File => {
                return if self.is_shared || self.page_cache_cow {
                    self.try_map_shared_file_page(page_table, vpn, page_size)
                } else {
                    self.try_map_private_file_pages(page_table, vpn, page_size)
                };
            }
            MapType::BorrowedKernel => {
                return false;
            }
            MapType::Guard => {
                return false;
            }
        };
        let pte_flags = PTEFlags::from_bits(self.initial_pte_permission().bits).unwrap();
        #[cfg(target_arch = "loongarch64")]
        // la64在内核态不需要用页表
        if self.map_type != MapType::Identical && self.map_type != MapType::Windowed {
            page_table.map(vpn, ppn, pte_flags, page_size);
        }
        #[cfg(target_arch = "riscv64")]
        page_table.map(vpn, ppn, pte_flags, page_size);
        if let Some(frame) = frame {
            let previous = self.data_frames.lock().insert(vpn, frame);
            debug_assert!(
                previous.is_none(),
                "mapped VPN already has a resident frame"
            );
        }
        true
    }

    fn try_map_shared_file_page(
        &self,
        page_table: &mut PageTable,
        vpn: VirtPageNum,
        page_size: PageSize,
    ) -> bool {
        if page_size != PageSize::Page4K {
            warn!(
                "Shared file mapping only supports 4K pages, but got {:?}",
                page_size
            );
            return false;
        }

        // 计算并验证文件页偏移
        let Some((file, base_page_offset)) = &self.backing_file else {
            return false;
        };
        let Some(relative_page) = vpn.0.checked_sub(self.vpn_range.get_start().0) else {
            return false;
        };
        let Some(file_page_offset) = base_page_offset.checked_add(relative_page) else {
            return false;
        };
        let Some(file_size) = usize::try_from(file.get_stat().size).ok() else {
            return false;
        };
        let file_end_page_offset = file_size
            .checked_add(PAGE_SIZE - 1)
            .map(|end| end / PAGE_SIZE)
            .unwrap_or(usize::MAX);
        if file_page_offset >= file_end_page_offset {
            return false;
        }

        let frame = if self.page_cache_cow {
            match file.get_file_page(file_page_offset) {
                Ok(Some(cache)) => cache.lock().frame.clone(),
                Err(_) => return false,
                Ok(None) => {
                    // A sparse hole is zero-filled but must not force ext4 to
                    // allocate a block.  Keep this zero page private; a later
                    // write will take the ordinary COW path.
                    let Some(frame) = frame_alloc(PageSize::Page4K) else {
                        return false;
                    };
                    frame
                }
            }
        } else {
            let Ok(cache) = file.get_shared_page(file_page_offset) else {
                return false;
            };
            let frame = cache.lock().frame.clone();
            frame
        };
        let ppn = frame.ppn;

        let pte_flags = PTEFlags::from_bits(self.initial_pte_permission().bits).unwrap();
        page_table.map(vpn, ppn, pte_flags, page_size);
        let previous = self.data_frames.lock().insert(vpn, frame);
        debug_assert!(
            previous.is_none(),
            "mapped VPN already has a resident frame"
        );
        true
    }

    fn try_map_private_file_pages(
        &self,
        page_table: &mut PageTable,
        fault_vpn: VirtPageNum,
        page_size: PageSize,
    ) -> bool {
        const READ_AHEAD_PAGES: usize = 64;

        let Some((file, base_page_offset)) = &self.backing_file else {
            return false;
        };
        let relative_page = fault_vpn.0 - self.vpn_range.get_start().0;
        let Some(file_offset) = base_page_offset
            .checked_add(relative_page)
            .and_then(|page| page.checked_mul(PAGE_SIZE))
        else {
            return false;
        };

        let available_pages = self.vpn_range.get_end().0 - fault_vpn.0;
        let mut frames: Vec<(VirtPageNum, FrameTracker)> = Vec::new();
        let mut buffers = Vec::new();
        for index in 0..core::cmp::min(READ_AHEAD_PAGES, available_pages) {
            let vpn = VirtPageNum::from(fault_vpn.0 + index);
            if page_table.translate(vpn).is_some_and(|pte| pte.is_valid()) {
                break;
            }
            let Some(frame) = frame_alloc(page_size) else {
                break;
            };
            buffers.push(
                UserBufferSegment::from_frame(frame.clone(), 0, frame.page_size.size()).unwrap(),
            );
            frames.push((vpn, frame));
        }
        if frames.is_empty() {
            return false;
        }

        if file.read_at(file_offset, UserBuffer::new(buffers)).is_err() {
            return false;
        }
        if let Some(zero_from) = self.file_zero_from {
            for (vpn, frame) in &frames {
                let page_start = vpn.0 * PAGE_SIZE;
                let page_end = page_start + PAGE_SIZE;
                if zero_from < page_end {
                    let offset = zero_from.saturating_sub(page_start);
                    frame.get_bytes_array()[offset..].fill(0);
                }
            }
        }
        let pte_flags = PTEFlags::from_bits(self.map_perm.bits).unwrap();
        for (vpn, frame) in frames {
            let ppn = frame.ppn;
            #[cfg(target_arch = "loongarch64")]
            page_table.map(vpn, ppn, pte_flags, page_size);
            #[cfg(target_arch = "riscv64")]
            page_table.map(vpn, ppn, pte_flags, page_size);
            let previous = self.data_frames.lock().insert(vpn, frame);
            debug_assert!(
                previous.is_none(),
                "mapped VPN already has a resident frame"
            );
        }
        true
    }

    fn map_one(&mut self, page_table: &mut PageTable, vpn: VirtPageNum, page_size: PageSize) {
        // These area kinds intentionally own no physical frame. Preserve the
        // historical no-op contract for eager metadata walks.
        if matches!(self.map_type, MapType::BorrowedKernel | MapType::Guard) {
            return;
        }
        assert!(
            self.try_map_one(page_table, vpn, page_size),
            "failed to allocate frame while eagerly mapping {:?}",
            vpn,
        );
    }
    pub(super) fn map(&mut self, page_table: &mut PageTable) {
        let step = self.page_size.num_pages();
        let mut vpn = self.vpn_range.get_start();
        while vpn < self.vpn_range.get_end() {
            self.map_one(page_table, vpn, self.page_size);
            vpn.step_by(step);
        }
    }
    /// 解除映射时返回被解除映射的帧，用于调用者维护 tlb 刷新和页帧释放顺序
    pub(super) fn unmap(&mut self, page_table: &mut PageTable) -> Vec<FrameTracker> {
        let mut frames = Vec::new();
        if self.is_frame_backed_mapping() {
            // Lazy VMAs may span gigabytes while owning only a few pages.
            // Teardown therefore walks the resident set rather than every
            // virtual page in the range.
            let resident_vpns: Vec<_> = self.data_frames.lock().keys().copied().collect();
            for vpn in resident_vpns {
                if let Some(frame) = self.unmap_one(page_table, vpn) {
                    frames.push(frame);
                }
            }
            return frames;
        }
        let step = self.page_size.num_pages();
        let mut vpn = self.vpn_range.get_start();
        while vpn < self.vpn_range.get_end() {
            if let Some(frame) = self.unmap_one(page_table, vpn) {
                frames.push(frame);
            }
            vpn.step_by(step);
        }
        frames
    }
    #[allow(unused)]
    pub(super) fn shrink_to(
        &mut self,
        page_table: &mut PageTable,
        new_end: VirtPageNum,
    ) -> Vec<FrameTracker> {
        let mut frames = Vec::new();
        let step = self.page_size.num_pages();
        let mut vpn = new_end;
        while vpn < self.vpn_range.get_end() {
            if let Some(frame) = self.unmap_one(page_table, vpn) {
                frames.push(frame);
            }
            vpn.step_by(step);
        }
        self.vpn_range = VPNRange::new(self.vpn_range.get_start(), new_end);
        frames
    }
    #[allow(unused)]
    pub(super) fn append_to(&mut self, page_table: &mut PageTable, new_end: VirtPageNum) {
        let step = self.page_size.num_pages();
        let mut vpn = self.vpn_range.get_end();
        while vpn < new_end {
            trace!(
                "MapArea::append_to: old vpn end={:#x} , mapping new page vpn={:#x}",
                self.vpn_range.get_end().0,
                vpn.0
            );
            self.map_one(page_table, vpn, self.page_size);
            vpn.step_by(step);
        }
        self.vpn_range = VPNRange::new(self.vpn_range.get_start(), new_end);
    }
    /// 只修改边界，不解除映射或新增映射
    #[allow(unused)]
    pub(super) fn resize(&mut self, new_start: VirtPageNum, new_end: VirtPageNum) {
        let old_start = self.vpn_range.get_start();
        if new_start > old_start {
            if let Some((_, page_offset)) = self.backing_file.as_mut() {
                *page_offset += new_start.0 - old_start.0;
            }
        }
        self.vpn_range = VPNRange::new(new_start, new_end);
    }

    /// data: start-aligned but maybe with shorter length
    /// assume that all frames were cleared before
    pub(super) fn copy_data(&mut self, data: &[u8], start_va: usize) {
        assert_eq!(self.map_type, MapType::Framed);
        let mut data_offset: usize = 0;
        let mut current_vpn = self.vpn_range.get_start();
        let mut page_offset = start_va % PAGE_SIZE;
        let frames = self.data_frames.get_mut();

        while data_offset < data.len() {
            let frame = frames.get(&current_vpn).expect("missing mapped frame");
            let dst = &mut frame.get_bytes_array()[page_offset..];
            let src_len = (data.len() - data_offset).min(dst.len());
            dst[..src_len].copy_from_slice(&data[data_offset..data_offset + src_len]);

            data_offset += src_len;
            page_offset = 0;
            current_vpn.step_by(self.page_size.num_pages());
        }
    }
    pub(in crate::mm) fn get_map_permission(&self) -> MapPermission {
        self.map_perm
    }
    pub(super) fn initial_pte_permission(&self) -> MapPermission {
        if self.page_cache_cow && self.map_perm.contains(MapPermission::W) {
            self.map_perm & !MapPermission::W
        } else {
            self.map_perm
        }
    }
    pub(in crate::mm) fn contains(&self, vpn: VirtPageNum) -> bool {
        self.vpn_range.contains(vpn)
    }

    pub(super) fn split_off(&mut self, vpn: VirtPageNum) -> Result<Option<Self>, isize> {
        let start = self.vpn_range.get_start();
        let end = self.vpn_range.get_end();
        if vpn <= start || vpn >= end {
            return Ok(None);
        }
        if vpn.0 % self.page_size.num_pages() != 0 {
            return Err(Errno::EINVAL.as_isize());
        }
        let mut right = self.clone_meta_with_new_range(vpn, end);
        right.data_frames = Mutex::new(self.data_frames.lock().split_off(&vpn));
        self.resize(start, vpn);
        Ok(Some(right))
    }

    pub(super) fn shared_futex_key(&self, mm: u64, va: VirtAddr) -> Option<FutexKey> {
        if !self.is_shared {
            return Some(FutexKey::Shared {
                object: FutexSharedObject::Mm(mm),
                offset: va.0,
            });
        }

        if self.anonymous_shared_frames.is_some() {
            let mapping_start = self.futex_mapping_start.0.checked_mul(PAGE_SIZE)?;
            return Some(FutexKey::Shared {
                object: FutexSharedObject::AnonymousMapping(self.futex_mapping_id),
                offset: va.0.checked_sub(mapping_start)?,
            });
        }

        let (file, page_offset) = self.backing_file.as_ref()?;
        let area_start = self.vpn_range.get_start().0.checked_mul(PAGE_SIZE)?;
        let mapping_offset = va.0.checked_sub(area_start)?;
        Some(FutexKey::Shared {
            object: FutexSharedObject::File(file.get_stat().ino),
            offset: page_offset
                .checked_mul(PAGE_SIZE)?
                .checked_add(mapping_offset)?,
        })
    }
}

#[derive(Copy, Clone, PartialEq, Debug)]
/// map type for memory set: identical or framed
pub(super) enum MapType {
    Identical,
    // 匿名映射和普通独占物理页
    Framed,
    // 文件映射，通过 is_shared 区分共享和私有
    File,
    // 共享页表
    BorrowedKernel,
    // 用于内核与用户共享页表，将内核放到高半地址空间
    Windowed,
    Guard,
}
