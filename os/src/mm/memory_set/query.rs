//! 地址空间的只读查询。快照离开 mm 时不携带区域对象或锁守卫。

use super::*;

impl MemorySet {
    /// 返回有序的地址范围和权限。调用方格式化结果时不持有区域锁。
    pub fn mappings(&self) -> Vec<(core::ops::Range<usize>, MapPermission)> {
        let areas = self.areas.read();
        areas
            .values()
            .map(|entry| {
                let area = entry.read();
                let start = area.vpn_range.get_start().start_addr();
                let end = area.vpn_range.get_end().start_addr();
                (start..end, area.map_perm)
            })
            .collect()
    }

    /// 查询已校验的页对齐范围。未映射的空洞返回 ENOMEM，惰性页返回 0。
    /// 每个区域查找一次，查询不会触发补页，也不会在持锁时访问输出缓冲区。
    pub fn page_residency(&self, start: usize, len: usize) -> Result<Vec<u8>, Errno> {
        if len == 0 {
            return Ok(Vec::new());
        }
        let mut vpn = VirtAddr::from(start).std_floor();
        let end = VirtAddr::from(start.checked_add(len).ok_or(Errno::ENOMEM)?).std_ceil();
        let mut result = Vec::new();
        let areas = self.areas.read();
        while vpn < end {
            let (_, entry) = areas.range(..=vpn).next_back().ok_or(Errno::ENOMEM)?;
            let area = entry.read();
            if !area.contains(vpn) {
                return Err(Errno::ENOMEM);
            }
            let stop = end.min(area.vpn_range.get_end());
            result
                .try_reserve(stop.0 - vpn.0)
                .map_err(|_| Errno::ENOMEM)?;
            let pt = self.page_table.read();
            while vpn < stop {
                result.push(pt.translate(vpn).is_some_and(|pte| pte.is_valid()) as u8);
                vpn.step();
            }
        }
        Ok(result)
    }

    pub fn debug_dump_areas(&self, badv: Option<usize>, era: Option<usize>) {
        let areas = self.areas.read();
        let heap_start_vpn =
            VirtAddr::from(self.start_brk.load(Ordering::Relaxed) as usize).std_ceil();
        let brk_end_vpn = VirtAddr::from(self.brk.load(Ordering::Relaxed) as usize).std_ceil();
        println!(
            "[kernel] memory_set: asid={}, start_brk=0x{:x}, brk=0x{:x}, area_count={}",
            self.asid.0,
            self.start_brk.load(Ordering::Relaxed),
            self.brk.load(Ordering::Relaxed),
            areas.len()
        );
        for (idx, area_arc) in areas.values().enumerate() {
            let area = area_arc.read();
            let start = area.vpn_range.get_start().0 * PAGE_SIZE;
            let end = area.vpn_range.get_end().0 * PAGE_SIZE;
            let badv_hit = badv
                .map(|addr| addr >= start && addr < end)
                .unwrap_or(false);
            let era_hit = era.map(|addr| addr >= start && addr < end).unwrap_or(false);
            let is_brk = area.vpn_range.get_start() >= heap_start_vpn
                && area.vpn_range.get_start() < brk_end_vpn;
            println!(
                "[kernel] area[{}] [0x{:x}, 0x{:x}) {:?}{}{}{}",
                idx,
                start,
                end,
                area.map_perm,
                if is_brk { " [brk]" } else { "" },
                if badv_hit { " [BADV]" } else { "" },
                if era_hit { " [ERA]" } else { "" },
            );
        }
    }
}
