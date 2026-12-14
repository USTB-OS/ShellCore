//! Ordered mappings and program break protected by one layout lock.

use super::*;

#[derive(Default)]
pub(in crate::mm) struct VmLayout {
    pub(super) regions: BTreeMap<VirtPageNum, Arc<VersionedArea>>,
    pub(super) start_brk: usize,
    pub(super) brk: usize,
}

impl VmLayout {
    pub(super) fn init_heap(&mut self, bottom: usize) {
        self.start_brk = bottom;
        self.brk = bottom;
    }

    pub(in crate::mm) fn predecessor(&self, vpn: VirtPageNum) -> Option<Arc<VersionedArea>> {
        self.regions
            .range(..=vpn)
            .next_back()
            .map(|(_, area)| Arc::clone(area))
    }

    /// 调用者应当保证保护区的起始页号和页数不会与现有映射冲突
    pub(super) fn push_guard_area(&mut self, guard_start: usize, guard_pages: usize) {
        let area = MapArea::new(
            guard_start.into(),
            (guard_start + guard_pages * PAGE_SIZE).into(),
            MapType::Guard,
            MapPermission::empty(),
            PageSize::Page4K,
        );
        let key = area.vpn_range.get_start();
        self.regions.insert(key, Arc::new(VersionedArea::new(area)));
    }
    /// 在当前地址空间中寻找一个长度为 length 的空闲连续区域
    /// 找的是逻辑区域，与实际物理页无关
    pub(super) fn find_free_area(&self, length: usize) -> Option<usize> {
        let mut current_addr: usize = USER_APP_BASE + (USER_APP_MAX_SIZE - USER_APP_BASE) / 2;
        // The stack reservation is an ordinary VMA in `areas`, so the range
        // search itself excludes it. No separate high-address reservation is
        // needed on either architecture.
        let limit_addr: usize = USER_APP_MAX_SIZE;

        for area_arc in self.regions.values() {
            let area = area_arc.read();
            let area_start: usize = area.vpn_range.get_start().0 * PAGE_SIZE;
            if current_addr + length <= area_start {
                return Some(current_addr);
            }

            // 否则，将探测点更新为当前区域的结束地址
            let area_end: usize = area.vpn_range.get_end().0 * PAGE_SIZE;
            if area_end > current_addr {
                current_addr = area_end;
            }
        }

        if current_addr + length < limit_addr {
            Some(current_addr)
        } else {
            None
        }
    }

    /// 检查目标地址段是否与已有的映射冲突（调用方需持有 areas 写锁）
    pub(super) fn has_conflict(&self, start: usize, len: usize) -> bool {
        let target_start = VirtAddr::from(start).std_floor();
        let target_end = VirtAddr::from(start + len).std_ceil();
        for area_arc in self.regions.values() {
            let area = area_arc.read();
            if target_end > area.vpn_range.get_start() && target_start < area.vpn_range.get_end() {
                return true;
            }
        }
        false
    }

    pub(super) fn split_area_at(
        &mut self,
        key: VirtPageNum,
        vpn: VirtPageNum,
    ) -> Result<(), isize> {
        if let Some(entry) = self.regions.get(&key) {
            let right = entry.write().split_off(vpn)?;
            if let Some(right) = right {
                self.regions
                    .insert(vpn, Arc::new(VersionedArea::new(right)));
            }
        }
        Ok(())
    }
}
