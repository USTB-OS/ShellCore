//! Heap growth, mapping changes, protection and resident page migration.

use super::*;

impl MemorySet {
    /// 地址为零时查询堆顶，其他值按字节调整堆顶。
    pub fn brk(&self, addr: usize) -> Result<usize, isize> {
        if addr == 0 {
            return Ok(self.layout.read().brk);
        }
        let mut areas = self.layout.write();
        let old_brk = areas.brk;
        let start_brk = areas.start_brk;
        if addr < start_brk {
            return Err(Errno::ENOMEM.as_isize());
        }

        let old_top = VirtAddr::from(old_brk).std_ceil();
        let new_top = VirtAddr::from(addr).std_ceil();
        if old_top == new_top {
            // 同一页内移动，无需改动映射
            areas.brk = addr;
            drop(areas);
            return Ok(addr);
        }

        if addr > old_brk {
            let pages = new_top.0 - old_top.0;
            if get_free_frames() < pages {
                return Err(Errno::ENOMEM.as_isize());
            }
            self.grow_heap_locked(&mut areas, old_top.into(), new_top.into(), start_brk)?;
        } else {
            // shrink_heap 的参数是 (旧堆顶, 新堆顶)：删除 [new_top, old_top) 区间。
            self.shrink_heap_locked(&mut areas, old_top.into(), new_top.into(), start_brk)?;
        }
        areas.brk = addr;
        drop(areas);
        Ok(addr)
    }

    /// 扩展堆区到 [from, to)
    ///
    /// 优先扩展现有堆顶区域，否则新建
    ///
    /// 目前还没实现完整 RCU 语义，在写锁内完整修改
    fn grow_heap_locked(
        &self,
        areas: &mut VmLayout,
        from: VirtAddr,
        to: VirtAddr,
        start_brk: usize,
    ) -> Result<(), isize> {
        let from_vpn = from.std_ceil();
        let to_vpn = to.std_ceil();
        if to_vpn <= from_vpn {
            return Ok(());
        }
        let heap_start_vpn = VirtAddr::from(start_brk).std_ceil();
        let mut target: Option<Arc<VersionedArea>> = None;
        let mut conflict = false;
        for area_arc in areas.regions.values() {
            let area = area_arc.read();
            if area.vpn_range.get_start() < heap_start_vpn {
                continue;
            }
            let a_start = area.vpn_range.get_start();
            let a_end = area.vpn_range.get_end();
            let is_target = (a_start <= from_vpn && a_end > from_vpn)
                || (a_end == from_vpn && a_start >= heap_start_vpn);
            if is_target {
                target = Some(area_arc.clone());
            } else if a_start < to_vpn && a_end > from_vpn {
                // 有其他区域横跨待扩展区间（例如 mmap 占位），按 Linux 语义返回 ENOMEM
                conflict = true;
            }
        }
        if conflict {
            return Err(Errno::ENOMEM.as_isize());
        }
        if let Some(target) = target {
            let mut area = target.write();
            if area.vpn_range.get_end() >= to_vpn {
                // 堆顶区域已经覆盖目标范围，无需改动映射
                return Ok(());
            }
            let mut pt = self.page_table.write();
            area.append_to(&mut pt, to_vpn);
        } else {
            let area = MapArea::new(
                from,
                to,
                MapType::Framed,
                MapPermission::R | MapPermission::W | MapPermission::U,
                PageSize::Page4K,
            );
            let key = area.vpn_range.get_start();
            let area_arc = Arc::new(VersionedArea::new(area));
            // `areas` is already write-locked.  Insert the VMA first and
            // retain its transaction while PTEs are made visible.
            areas.regions.insert(key, area_arc.clone());
            let mut area = area_arc.write();
            let mut pt = self.page_table.write();
            area.map(&mut pt);
        }
        Ok(())
    }

    /// 收缩堆区
    ///
    /// 调用方持有 areas 写锁
    fn shrink_heap_locked(
        &self,
        areas: &mut VmLayout,
        from: VirtAddr,
        to: VirtAddr,
        start_brk: usize,
    ) -> Result<(), isize> {
        let from_vpn = from.std_ceil();
        let to_vpn = to.std_ceil();
        if to_vpn >= from_vpn {
            return Ok(());
        }
        let heap_start_vpn = VirtAddr::from(start_brk).std_ceil();
        let mut frames = Vec::new();
        let mut found = false;
        let mut empty_keys: Vec<VirtPageNum> = Vec::new();
        for (key, area_arc) in areas.regions.iter() {
            let mut area = area_arc.write();
            let a_start = area.vpn_range.get_start();
            let a_end = area.vpn_range.get_end();
            if a_start >= from_vpn || a_end <= to_vpn || a_start < heap_start_vpn {
                continue;
            }
            found = true;
            if a_start < to_vpn {
                // 区域跨越新的 brk 所在页：只删除 [to_vpn, a_end) 部分
                let mut pt = self.page_table.write();
                frames.extend(area.shrink_to(&mut pt, to_vpn));
            } else {
                // 整块位于待收缩范围内
                let mut pt = self.page_table.write();
                frames.extend(area.unmap(&mut pt));
                area.resize(a_start, a_start);
            }
            if area.vpn_range.get_start() >= area.vpn_range.get_end() {
                empty_keys.push(*key);
            }
        }
        for key in empty_keys.iter() {
            areas.regions.remove(key);
        }
        if !found {
            return Err(Errno::ENOMEM.as_isize());
        }
        // 先刷 TLB 保证旧帧不再能被硬件访问再释放
        self.flush_tlb_targets();
        drop(frames);
        Ok(())
    }
    /// mmap 实现
    ///
    /// 当前实现下所有映射都为懒分配，
    /// 首次访问时由 handle_page_fault 分配物理页并映射。
    /// 目前暂时固定用 4KB 页。
    pub(crate) fn mmap(
        &self,
        addr: usize,
        length: usize,
        prot: mmap::MMapProt,
        mmap_flags: mmap::MMapFlags,
        file_inner: Option<FileMapping>,
        offset: usize,
    ) -> Result<usize, Errno> {
        self.map_region(addr, length, prot, mmap_flags, file_inner, offset, None)
    }

    pub(crate) fn attach_shared(
        &self,
        addr: usize,
        prot: mmap::MMapProt,
        file: FileMapping,
        lease: Arc<dyn crate::mm::MappingLease>,
    ) -> Result<usize, Errno> {
        let size = file.size();
        if size == 0
            || addr
                .checked_add(size)
                .is_none_or(|end| end > USER_APP_MAX_SIZE)
        {
            return Err(Errno::EINVAL);
        }
        self.map_region(
            addr,
            size,
            prot,
            mmap::MMapFlags::MAP_SHARED,
            Some(file),
            0,
            Some(lease),
        )
    }

    /// Unmap only surviving fragments of the same attachment. A MAP_FIXED
    /// replacement in a hole must survive detachment.
    pub(crate) fn detach_shared(&self, addr: usize) -> Result<(), Errno> {
        let mut layout = self.layout.write();
        let mut parts = Vec::new();
        let mut selected = None;
        for entry in layout.regions.values() {
            let area = entry.read();
            let Some((base, token)) = &area.attachment else {
                continue;
            };
            if *base != addr {
                continue;
            }
            let owner = selected.get_or_insert_with(|| token.clone());
            if !Arc::ptr_eq(owner, token) {
                continue;
            }
            let start: VirtAddr = area.vpn_range.get_start().into();
            let end: VirtAddr = area.vpn_range.get_end().into();
            parts.push((start.0, end.0 - start.0));
        }
        if parts.is_empty() {
            return Err(Errno::EINVAL);
        }
        let mut frames = Vec::new();
        for (start, len) in parts {
            frames.extend(self.munmap_locked(&mut layout, start, len));
        }
        let guard = layout.downgrade();
        self.flush_tlb_targets();
        drop(guard);
        drop(frames);
        Ok(())
    }

    fn map_region(
        &self,
        addr: usize,
        length: usize,
        prot: mmap::MMapProt,
        mmap_flags: mmap::MMapFlags,
        file_inner: Option<FileMapping>,
        offset: usize,
        lease: Option<Arc<dyn crate::mm::MappingLease>>,
    ) -> Result<usize, Errno> {
        // 最少分配一页，似乎没必要，暂时注释
        // let length = (length + PAGE_SIZE - 1) & !(PAGE_SIZE - 1);
        // 字节偏移转页偏移
        let page_offset = offset / PAGE_SIZE;

        // 计算需要的物理页数
        let needing_std_pages =
            VirtAddr::from(addr + length).std_ceil().0 - VirtAddr::from(addr).std_floor().0;
        let is_anonymous = mmap_flags.contains(mmap::MMapFlags::MAP_ANONYMOUS);
        let is_shared = mmap_flags.contains(mmap::MMapFlags::MAP_SHARED);
        let free_std_pages = get_free_frames();
        info!("mapping memory: addr={:#x}, length={:#x}, prot={:?}, flags={:?}, free_std_pages={}, needing_std_pages={}",
            addr, length, prot, mmap_flags, free_std_pages, needing_std_pages);

        // 设置权限
        let mut permission = MapPermission::empty();
        if prot.contains(mmap::MMapProt::PROT_READ) {
            permission |= MapPermission::R;
        }
        if prot.contains(mmap::MMapProt::PROT_WRITE) {
            permission |= MapPermission::W;
        }
        if prot.contains(mmap::MMapProt::PROT_EXEC) {
            permission |= MapPermission::X;
        }
        if prot != mmap::MMapProt::PROT_NONE {
            permission |= MapPermission::U;
        }

        // 先校验后端，避免 MAP_FIXED 失败时破坏原映射。
        let file_opt = if is_anonymous {
            None
        } else {
            Some(file_inner.ok_or(Errno::EBADF)?)
        };

        // 地址选择与插入在同一次 areas 写锁内完成。
        let mut areas = self.layout.write();
        let mut released_frames = Vec::new();
        let mut needs_tlb_flush = false;
        let find_free_area = || -> Result<usize, Errno> {
            match areas.find_free_area(length) {
                Some(new_addr) => Ok(new_addr),
                None => {
                    error!(
                        "mmap failed: no suitable free area found for length {:#x}",
                        length
                    );
                    Err(Errno::EEXIST)
                }
            }
        };
        let start_va = if addr == 0 {
            find_free_area()?
        } else {
            if areas.has_conflict(addr, length) {
                if mmap_flags.contains(mmap::MMapFlags::MAP_FIXED) {
                    released_frames = self.munmap_locked(&mut areas, addr, length);
                    needs_tlb_flush = true;
                } else {
                    return Err(Errno::EEXIST);
                }
            }
            addr
        };

        // mmap 仅登记区域，首次访问时再按映射类型分配或加载页面。
        let map_type = if file_opt.is_some() {
            MapType::File
        } else {
            MapType::Framed
        };
        let mut area = MapArea::new(
            VirtAddr::from(start_va),
            VirtAddr::from(start_va + length),
            map_type,
            permission,
            PageSize::Page4K,
        );
        area.attachment = lease.map(|token| (start_va, token));
        area.backing_file = file_opt.map(|file| (file, page_offset));
        area.is_shared = is_shared;
        if is_shared && area.backing_file.is_none() {
            area.anonymous_shared_frames = Some(Arc::new(Mutex::new(BTreeMap::new())));
        }
        let key = area.vpn_range.get_start();
        areas
            .regions
            .insert(key, Arc::new(VersionedArea::new(area)));

        if needs_tlb_flush {
            // Keep the new fixed mapping private from layout writers until
            // shootdown has invalidated the old translation.  The old frames
            // are released only after this shared guard is gone.
            let areas = areas.downgrade();
            #[cfg(any(target_arch = "loongarch64", target_arch = "riscv64"))]
            self.flush_tlb_targets();
            drop(areas);
        } else {
            drop(areas);
        }
        drop(released_frames);
        Ok(start_va)
    }

    /// munmap 实现
    /// 现在的实现允许取消映射包括堆区等，堆区现由单独字段维护
    pub fn munmap(&self, start: usize, length: usize) -> Result<(), isize> {
        let mut areas = self.layout.write();
        let released_frames = self.munmap_locked(&mut areas, start, length);

        // The VMA tree and PTEs are now committed.  Retain only a shared
        // transaction while shootdown completes: readers can observe the new
        // state, but another layout writer cannot interleave before the old
        // translations have been invalidated.
        let areas = areas.downgrade();
        #[cfg(any(target_arch = "loongarch64", target_arch = "riscv64"))]
        self.flush_tlb_targets();
        drop(areas);
        drop(released_frames);
        Ok(())
    }

    /// 取消映射
    ///
    /// 调用方需要持有 areas 写锁，并在全核 TLB 刷新完成后释放返回的页帧
    fn munmap_locked(
        &self,
        areas: &mut VmLayout,
        start: usize,
        length: usize,
    ) -> Vec<FrameTracker> {
        let end = start + length;
        let start_vpn = VirtAddr::from(start).std_floor();
        let end_vpn = VirtAddr::from(end).std_ceil();

        // 收集因从中间截断而产生的新右半部分区域
        let mut new_areas: Vec<MapArea> = Vec::new();
        let mut released_frames = Vec::new();
        let mut empty_keys: Vec<VirtPageNum> = Vec::new();
        // 起始地址变化后需要重新插入表
        let mut rekey: Vec<(VirtPageNum, VirtPageNum)> = Vec::new();

        for (key, area_arc) in areas.regions.iter() {
            let mut area = area_arc.write();
            let a_start = area.vpn_range.get_start();
            let a_end = area.vpn_range.get_end();

            // 检查是否有交集
            if a_start < end_vpn && a_end > start_vpn {
                let delete_left = a_start >= start_vpn; // 目标区域覆盖了当前块的左侧
                let delete_right = a_end <= end_vpn; // 目标区域覆盖了当前块的右侧

                let step = area.page_size.num_pages();
                if delete_left && delete_right {
                    // 情况1：All（当前块被目标区域完全包裹，全部删掉）
                    let mut pt = self.page_table.write();
                    let mut vpn = a_start;
                    while vpn < a_end {
                        if let Some(frame) = area.unmap_one(&mut pt, vpn) {
                            released_frames.push(frame);
                        }
                        vpn.step_by(step);
                    }
                    area.resize(a_start, a_start); // 长度设为0，稍后统一清理
                    empty_keys.push(*key);
                } else if !delete_left && !delete_right {
                    // 情况2：Split（目标区域在当前块中间，一分为二）
                    // 2.1 清理中间被 unmap 的页表和物理页
                    let mut pt = self.page_table.write();
                    for vpn in VPNRange::new(start_vpn, end_vpn) {
                        if let Some(frame) = area.unmap_one(&mut pt, vpn) {
                            released_frames.push(frame);
                        }
                    }
                    // 2.2 切出右半部分保留的物理帧
                    let right_frames = area.data_frames.lock().split_off(&end_vpn);
                    // 2.3 缩短当前块，作为左半部分
                    area.resize(a_start, start_vpn);
                    // 2.4 新建右半部分
                    let mut right_area = area.clone_meta_with_new_range(end_vpn, a_end);
                    right_area.data_frames = Mutex::new(right_frames);
                    new_areas.push(right_area);
                } else if delete_left {
                    // 情况3：Inc_Left（删掉左边部分）
                    let mut pt = self.page_table.write();
                    let mut vpn = a_start;
                    while vpn < end_vpn {
                        if let Some(frame) = area.unmap_one(&mut pt, vpn) {
                            released_frames.push(frame);
                        }
                        vpn.step_by(step);
                    }
                    area.resize(end_vpn, a_end);
                    rekey.push((*key, end_vpn));
                } else if delete_right {
                    // 情况4：Inc_Right（删掉右边部分）
                    let mut pt = self.page_table.write();
                    let mut vpn = start_vpn;
                    while vpn < a_end {
                        if let Some(frame) = area.unmap_one(&mut pt, vpn) {
                            released_frames.push(frame);
                        }
                        vpn.step_by(step);
                    }
                    area.resize(a_start, start_vpn);
                }
            }
        }

        // 删除长度为0的区域
        for key in empty_keys.iter() {
            areas.regions.remove(key);
        }

        // 起始地址前移的区域：按新起始地址重新入键
        for (old_key, new_key) in rekey.iter() {
            if let Some(area_arc) = areas.regions.remove(old_key) {
                areas.regions.insert(*new_key, area_arc);
            }
        }

        // 插入劈开产生的新区域
        for area in new_areas.drain(..) {
            let key = area.vpn_range.get_start();
            areas
                .regions
                .insert(key, Arc::new(VersionedArea::new(area)));
        }

        released_frames
    }

    /// 丢弃驻留页但保留虚拟映射。匿名页重新分配为零页，私有文件页重新
    /// 从文件读取，共享文件页则在下次访问时重新映射对应的 page cache。
    fn madvise_dontneed(&self, start: usize, length: usize) -> Result<(), isize> {
        let end = start
            .checked_add(length)
            .ok_or_else(|| Errno::EINVAL.as_isize())?;
        let start_vpn = VirtAddr::from(start).std_floor();
        let end_vpn = VirtAddr::from(end).std_ceil();

        let mut released_frames = Vec::new();
        {
            let areas = self.layout.read();
            for area_arc in areas.regions.values() {
                let mut area = area_arc.write();
                let area_start = area.vpn_range.get_start();
                let area_end = area.vpn_range.get_end();
                let discard_start = core::cmp::max(start_vpn, area_start);
                let discard_end = core::cmp::min(end_vpn, area_end);
                if discard_start >= discard_end || area.map_type == MapType::Guard {
                    continue;
                }

                let step = area.page_size.num_pages();
                let mut pt = self.page_table.write();
                let mut vpn = discard_start;
                while vpn < discard_end {
                    if let Some(frame) = area.unmap_one(&mut pt, vpn) {
                        released_frames.push(frame);
                    }
                    vpn.step_by(step);
                }
            }
        }

        #[cfg(any(target_arch = "loongarch64", target_arch = "riscv64"))]
        self.flush_tlb_targets();
        drop(released_frames);

        Ok(())
    }

    /// 参数已按页对齐。优先保留原地址，再尝试移动私有匿名页的所有权。
    pub fn mremap(
        &self,
        old: usize,
        old_len: usize,
        new_len: usize,
        may_move: bool,
    ) -> Result<usize, isize> {
        if new_len < old_len {
            self.munmap(old + new_len, old_len - new_len)
                .map_err(|_| Errno::EINVAL.as_isize())?;
            return Ok(old);
        }
        if new_len == old_len || self.mremap_inplace(old, old_len, new_len).is_ok() {
            return Ok(old);
        }
        if !may_move {
            return Err(Errno::ENOMEM.as_isize());
        }
        match self.mremap_move_private_anon(old, old_len, new_len) {
            Err(errno) if errno == Errno::EINVAL.as_isize() => {}
            result => return result,
        }

        // 沿用文件、共享映射和部分 VMA 的复制回退路径。
        let new = self
            .mmap(
                0,
                new_len,
                mmap::MMapProt::PROT_READ | mmap::MMapProt::PROT_WRITE,
                mmap::MMapFlags::MAP_PRIVATE | mmap::MMapFlags::MAP_ANONYMOUS,
                None,
                0,
            )
            .map_err(|err| err.as_isize())?;
        let copied =
            crate::mm::pin_user_readable(self, old as *const u8, old_len).and_then(|src| {
                let dst = crate::mm::pin_user_writable(self, new as *mut u8, old_len)?;
                Ok(src.read_into_buffer(dst) as usize)
            });
        if !matches!(copied, Ok(n) if n == old_len) {
            let _ = self.munmap(new, new_len);
            return Err(Errno::EFAULT.as_isize());
        }
        if let Err(errno) = self.munmap(old, old_len) {
            let _ = self.munmap(new, new_len);
            return Err(errno);
        }
        Ok(new)
    }

    /// mremap 的就地扩容（仅匿名映射）
    ///
    /// 调用方保证 old_addr/new_size/old_size 均已按页对齐、new_size > old_size。
    /// 仅当 old 区域是匿名映射且扩展区间无冲突时才能原地扩大；
    /// 其余情况返回 ENOMEM，由 mremap 决定是否尝试移动。
    fn mremap_inplace(
        &self,
        old_addr: usize,
        old_size: usize,
        new_size: usize,
    ) -> Result<usize, isize> {
        let old_start_vpn = VirtAddr::from(old_addr).std_floor();
        let old_end = old_addr
            .checked_add(old_size)
            .ok_or(Errno::EINVAL.as_isize())?;
        let new_end = old_addr
            .checked_add(new_size)
            .ok_or(Errno::ENOMEM.as_isize())?;
        let old_end_vpn = VirtAddr::from(old_end).std_ceil();
        let new_end_vpn = VirtAddr::from(new_end).std_ceil();

        let mut areas = self.layout.write();
        // This implementation changes a single VMA's end in place.  Accepting
        // a subrange would silently discard its prefix by changing the tree
        // key/range, so the requested old range must be the complete VMA.
        let area_arc = areas
            .regions
            .get(&old_start_vpn)
            .cloned()
            .ok_or(Errno::ENOMEM.as_isize())?;
        {
            let area = area_arc.read();
            if area.vpn_range.get_start() != old_start_vpn
                || area.vpn_range.get_end() != old_end_vpn
                || area.map_type != MapType::Framed
            {
                return Err(Errno::ENOMEM.as_isize());
            }
        }

        // 扩展区间必须空闲，否则无法原地扩大
        if areas.has_conflict(old_addr + old_size, new_size - old_size) {
            return Err(Errno::ENOMEM.as_isize());
        }

        area_arc.write().resize(old_start_vpn, new_end_vpn);
        Ok(old_addr)
    }

    /// Move one complete private anonymous VMA without copying its user pages.
    ///
    /// The current shared-anonymous frame registry is keyed by virtual page
    /// number, so shared mappings cannot safely use this path yet.  File VMAs
    /// similarly need separate backing-offset handling.  Restricting this
    /// first path to private anonymous 4 KiB mappings keeps their existing
    /// COW, frame ownership and lazy-allocation semantics intact.
    fn mremap_move_private_anon(
        &self,
        old_addr: usize,
        old_size: usize,
        new_size: usize,
    ) -> Result<usize, isize> {
        if old_size == 0 || new_size < old_size {
            return Err(Errno::EINVAL.as_isize());
        }

        let old_start_vpn = VirtAddr::from(old_addr).std_floor();
        let old_end_vpn = VirtAddr::from(
            old_addr
                .checked_add(old_size)
                .ok_or(Errno::EINVAL.as_isize())?,
        )
        .std_ceil();

        let mut areas = self.layout.write();
        let area_arc = areas
            .regions
            .get(&old_start_vpn)
            .cloned()
            .ok_or(Errno::EINVAL.as_isize())?;

        let new_addr = areas
            .find_free_area(new_size)
            .ok_or(Errno::ENOMEM.as_isize())?;
        let new_start_vpn = VirtAddr::from(new_addr).std_floor();
        let new_end_vpn = VirtAddr::from(
            new_addr
                .checked_add(new_size)
                .ok_or(Errno::ENOMEM.as_isize())?,
        )
        .std_ceil();

        let mut area = area_arc.write();
        if area.vpn_range.get_start() != old_start_vpn
            || area.vpn_range.get_end() != old_end_vpn
            || area.map_type != MapType::Framed
            || area.page_size != Page4K
            || area.is_shared
            || area.backing_file.is_some()
            || area.anonymous_shared_frames.is_some()
        {
            return Err(Errno::EINVAL.as_isize());
        }

        // Validate the entire resident subset before changing any PTE.  A
        // private anonymous VMA may have lazy holes; such pages move only as
        // metadata and will fault in normally at their new virtual address.
        let resident: Vec<(VirtPageNum, PhysPageNum)> = area
            .data_frames
            .lock()
            .iter()
            .map(|(vpn, frame)| (*vpn, frame.ppn))
            .collect();
        let translate_vpn = |vpn: VirtPageNum| -> Result<VirtPageNum, isize> {
            let offset = vpn
                .0
                .checked_sub(old_start_vpn.0)
                .ok_or(Errno::EINVAL.as_isize())?;
            let moved = VirtPageNum(
                new_start_vpn
                    .0
                    .checked_add(offset)
                    .ok_or(Errno::ENOMEM.as_isize())?,
            );
            if vpn < old_start_vpn || vpn >= old_end_vpn || moved >= new_end_vpn {
                return Err(Errno::EINVAL.as_isize());
            }
            Ok(moved)
        };

        let mut pt = self.page_table.write();
        for (old_vpn, ppn) in &resident {
            let new_vpn = translate_vpn(*old_vpn)?;
            let Some((pte, page_size)) = pt.translate_and_get_size(*old_vpn) else {
                return Err(Errno::EINVAL.as_isize());
            };
            if !pte.is_valid()
                || page_size != Page4K
                || pte.ppn() != *ppn
                || pt.translate(new_vpn).is_some_and(|pte| pte.is_valid())
            {
                return Err(Errno::EINVAL.as_isize());
            }
        }
        for (old_vpn, _) in &resident {
            let new_vpn = translate_vpn(*old_vpn)?;
            assert!(
                pt.move_entry(*old_vpn, new_vpn, Page4K),
                "mremap validated PTE changed while page table lock was held"
            );
        }

        let old_frames = core::mem::take(&mut *area.data_frames.lock());
        let mut moved_frames = BTreeMap::new();
        for (old_vpn, frame) in old_frames {
            let new_vpn = translate_vpn(old_vpn)?;
            assert!(moved_frames.insert(new_vpn, frame).is_none());
        }
        *area.data_frames.lock() = moved_frames;
        area.vpn_range = VPNRange::new(new_start_vpn, new_end_vpn);
        drop(pt);
        drop(area);

        let removed = areas
            .regions
            .remove(&old_start_vpn)
            .expect("mremap source VMA disappeared while areas write lock was held");
        debug_assert!(Arc::ptr_eq(&removed, &area_arc));
        assert!(areas.regions.insert(new_start_vpn, area_arc).is_none());

        // Both the old and new virtual addresses may have stale translations.
        // Keep layout writers out until the shootdown completes; no moved frame
        // is dropped, but the old address must be invalid before return.
        let areas = areas.downgrade();
        #[cfg(any(target_arch = "loongarch64", target_arch = "riscv64"))]
        self.flush_tlb_targets();
        drop(areas);

        Ok(new_addr)
    }

    /// mprotect 调用实现
    ///
    /// 当前实现仍在 areas 写锁下完成全部操作，有优化空间。
    pub fn mprotect(&self, start: usize, length: usize, prot: mmap::MMapProt) -> Result<(), isize> {
        if length == 0 {
            return Ok(());
        }

        let end = start
            .checked_add(length)
            .ok_or_else(|| Errno::EINVAL.as_isize())?;
        let start_vpn = VirtAddr::from(start).std_floor();
        let end_vpn = VirtAddr::from(end).std_ceil();

        let mut permission = MapPermission::empty();
        if prot.contains(mmap::MMapProt::PROT_READ) {
            permission |= MapPermission::R;
        }
        if prot.contains(mmap::MMapProt::PROT_WRITE) {
            permission |= MapPermission::W;
        }
        if prot.contains(mmap::MMapProt::PROT_EXEC) {
            permission |= MapPermission::X;
        }
        if prot != mmap::MMapProt::PROT_NONE {
            permission |= MapPermission::U;
        }

        let mut covered_until = start_vpn;
        let mut affected: Vec<(VirtPageNum, Arc<VersionedArea>)> = Vec::new();
        let mut permissions_tightened = false;
        // 整个操作在 areas 写锁下完成：校验、分裂、改权限、改 PTE 之间不会被
        // 其他结构修改打断，同时避免“读锁校验 -> 再写锁修改”的多次全表扫描。
        let mut areas = self.layout.write();
        // 只扫描可能与 [start_vpn, end_vpn) 相交的区域：键 < end_vpn，
        // 且区域结束 > start_vpn。区域按键有序且互不重叠，因此从高到低
        // 找到第一个 end <= start_vpn 即可停止，避免给全部 area 上锁。
        for (key, area_arc) in areas.regions.range(..end_vpn).rev() {
            let area = area_arc.read();
            if area.vpn_range.get_end() <= start_vpn {
                break;
            }
            affected.push((*key, area_arc.clone()));
        }
        // 按升序做覆盖性/权限校验
        affected.reverse();
        for (_, area_arc) in &affected {
            let area = area_arc.read();
            let area_start = area.vpn_range.get_start();
            let area_end = area.vpn_range.get_end();
            if area.map_type == MapType::Guard || area_start > covered_until {
                return Err(Errno::ENOMEM.as_isize());
            }
            if permission.contains(MapPermission::W) && area.is_shared {
                if let Some((file, _)) = &area.backing_file {
                    if !file.writable() {
                        return Err(Errno::EACCES.as_isize());
                    }
                }
            }
            if area.page_size != Page4K {
                let step = area.page_size.num_pages();
                if start_vpn.0 % step != 0 || end_vpn.0 % step != 0 {
                    return Err(Errno::EINVAL.as_isize());
                }
            }
            if !(area.map_perm & !permission).is_empty() {
                permissions_tightened = true;
            }
            if area_end > covered_until {
                covered_until = area_end;
            }
        }
        if affected.is_empty() {
            return Err(Errno::ENOMEM.as_isize());
        }
        if covered_until < end_vpn {
            return Err(Errno::ENOMEM.as_isize());
        }

        // 只有首尾区域可能跨越请求边界。先分裂右边界，保证首尾为同一
        // 区域时，原 key 对应的左半部分仍可继续按左边界分裂。
        let first_key = affected.first().unwrap().0;
        let last_key = affected.last().unwrap().0;
        areas.split_area_at(last_key, end_vpn)?;
        areas.split_area_at(first_key, start_vpn)?;

        // 分裂后，完整落在 [start_vpn, end_vpn) 内的区域其键必然在该区间内，
        // 只锁这些区域，不再遍历/锁全部 area。
        let target_arcs: Vec<Arc<VersionedArea>> = areas
            .regions
            .range(start_vpn..end_vpn)
            .map(|(_, a)| a.clone())
            .collect();
        let mut guards: Vec<_> = target_arcs.iter().map(|a| a.write()).collect();
        let mut pt = self.page_table.write();
        for area in guards.iter_mut() {
            let area_start = area.vpn_range.get_start();
            let area_end = area.vpn_range.get_end();
            if area_start >= start_vpn && area_end <= end_vpn {
                area.map_perm = permission;
                let pte_flags = PTEFlags::from_bits(area.initial_pte_permission().bits).unwrap();
                let step = area.page_size.num_pages();
                let mut vpn = area_start;
                while vpn < area_end {
                    if let Some(pte) = pt.translate(vpn) {
                        if pte.is_valid() {
                            pt.set_flags(vpn, pte_flags, area.page_size);
                        }
                    }
                    vpn.step_by(step);
                }
            }
        }
        drop(pt);
        drop(guards);
        drop(areas);

        #[cfg(any(target_arch = "loongarch64", target_arch = "riscv64"))]
        if permissions_tightened {
            self.flush_tlb_targets();
        }

        Ok(())
    }

    /// 标志指定范围的虚拟页为锁定状态，旧实现修改 is_shared 状态，是错误实现
    pub fn mlock_range(&self, start: usize, length: usize) -> Result<(), isize> {
        if length == 0 {
            return Ok(());
        }

        let end = start
            .checked_add(length)
            .ok_or_else(|| Errno::EINVAL.as_isize())?;
        let start_vpn = VirtAddr::from(start).std_floor();
        let end_vpn = VirtAddr::from(end).std_ceil();

        let mut covered_until = start_vpn;
        let mut affected: Vec<(VirtPageNum, Arc<VersionedArea>)> = Vec::new();
        let mut areas = self.layout.write();
        for (key, area_arc) in areas.regions.range(..end_vpn).rev() {
            let area = area_arc.read();
            if area.vpn_range.get_end() <= start_vpn {
                break;
            }
            affected.push((*key, area_arc.clone()));
        }
        affected.reverse();
        for (_, area_arc) in &affected {
            let area = area_arc.read();
            let area_start = area.vpn_range.get_start();
            let area_end = area.vpn_range.get_end();
            if area.map_type == MapType::Guard || area_start > covered_until {
                return Err(Errno::ENOMEM.as_isize());
            }
            if area.page_size != Page4K {
                let step = area.page_size.num_pages();
                if start_vpn.0 % step != 0 || end_vpn.0 % step != 0 {
                    return Err(Errno::EINVAL.as_isize());
                }
            }
            if area_end > covered_until {
                covered_until = area_end;
            }
        }
        if affected.is_empty() {
            return Err(Errno::ENOMEM.as_isize());
        }
        if covered_until < end_vpn {
            return Err(Errno::ENOMEM.as_isize());
        }

        let first_key = affected.first().unwrap().0;
        let last_key = affected.last().unwrap().0;
        areas.split_area_at(last_key, end_vpn)?;
        areas.split_area_at(first_key, start_vpn)?;
        let target_arcs: Vec<Arc<VersionedArea>> = areas
            .regions
            .range(start_vpn..end_vpn)
            .map(|(_, a)| a.clone())
            .collect();
        let mut guards: Vec<_> = target_arcs.iter().map(|a| a.write()).collect();
        for area in guards.iter_mut() {
            let area_start = area.vpn_range.get_start();
            let area_end = area.vpn_range.get_end();
            if area_start >= start_vpn && area_end <= end_vpn {
                area.is_locked = true;
            }
        }
        drop(guards);
        drop(areas);

        Ok(())
    }
}
