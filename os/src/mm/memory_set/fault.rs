//! 用户缺页处理。架构层解码异常，mm 负责修改页表、复查权限和刷新翻译。

use super::*;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum FaultAccess {
    Read,
    Write,
    Execute,
    /// LoongArch 的页修改例外，需要先解除 COW 再置脏。
    #[cfg(target_arch = "loongarch64")]
    Modified,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum FaultResult {
    Resolved,
    #[cfg(target_arch = "riscv64")]
    BusError,
    Unhandled,
}

impl MemorySet {
    pub fn resolve_user_fault(&self, addr: usize, access: FaultAccess) -> FaultResult {
        let vpn = VirtAddr::from(addr).std_floor();
        #[cfg(target_arch = "riscv64")]
        if access == FaultAccess::Write && self.set_pte_dirty(vpn) {
            return FaultResult::Resolved;
        }
        #[cfg(target_arch = "loongarch64")]
        if access == FaultAccess::Modified {
            self.handle_cow_fault(addr);
            if self.set_pte_dirty(vpn) {
                return FaultResult::Resolved;
            }
        }
        if (access == FaultAccess::Write && self.handle_cow_fault(addr))
            || self.handle_page_fault(addr)
        {
            return FaultResult::Resolved;
        }

        // 并发缺页时，其他核可能已安装可用 PTE。本核仍需丢弃旧翻译。
        let entry = self.translate(vpn);
        if entry.is_some_and(|pte| {
            pte.is_valid()
                && pte.user_accessible()
                && match access {
                    FaultAccess::Read => pte.readable(),
                    FaultAccess::Write => pte.writable(),
                    FaultAccess::Execute => pte.executable(),
                    #[cfg(target_arch = "loongarch64")]
                    FaultAccess::Modified => pte.writable(),
                }
        }) {
            self.flush_tlb_local();
            if access == FaultAccess::Execute {
                #[cfg(target_arch = "riscv64")]
                unsafe {
                    asm!("fence.i")
                };
                #[cfg(target_arch = "loongarch64")]
                unsafe {
                    asm!("ibar 0")
                };
            }
            return FaultResult::Resolved;
        }
        #[cfg(target_arch = "riscv64")]
        if self.check_mmap_page_fault(addr) {
            return FaultResult::BusError;
        }
        #[cfg(target_arch = "loongarch64")]
        trace!(
            "[kernel] unresolved user fault vpn={:#x} pte={:?} heap={:#x} brk={:#x}",
            vpn.0,
            entry.map(|pte| pte.bits),
            self.start_brk.load(Ordering::Relaxed),
            self.brk.load(Ordering::Relaxed)
        );
        FaultResult::Unhandled
    }

    fn handle_cow_fault(&self, bad_addr: usize) -> bool {
        let vpn = VirtAddr::from(bad_addr).std_floor();
        let old_frame = {
            // Keep the tree lookup, VMA state and PTE replacement in one
            // lock-order-consistent transaction. A removed VMA can therefore
            // never be resurrected by a late COW fault.
            let areas = self.areas.read();
            let Some(area_arc) = areas
                .range(..=vpn)
                .next_back()
                .map(|(_, area)| Arc::clone(area))
            else {
                return false;
            };
            let mut area = area_arc.write();
            if !area.contains(vpn)
                || area.map_type == MapType::Guard
                || area.is_shared
                || !area.map_perm.contains(MapPermission::W)
            {
                return false;
            }

            let page_size = area.page_size;
            let map_perm = area.map_perm;
            let area_start = area.vpn_range.get_start().0;
            let page_count = page_size.num_pages();
            let base_vpn =
                VirtPageNum(area_start + ((vpn.0 - area_start) / page_count) * page_count);
            let mut pt = self.page_table.write();
            let Some(pte) = pt.translate(vpn) else {
                return false;
            };
            if !pte.is_valid() || pte.writable() {
                return false;
            }

            let Some(tracked_frame) = area.frame_for_vpn(vpn) else {
                return false;
            };
            if tracked_frame.page_size != page_size || tracked_frame.ppn != pte.ppn() {
                return false;
            }

            let Some(new_frame) = tracked_frame.copy_for_cow() else {
                return false;
            };
            let new_ppn = new_frame.ppn;

            // The VMA owns the replacement before its PTE is made visible.
            let old_frame = area.data_frames.lock().insert(base_vpn, new_frame);
            let pte_flags = PTEFlags::from_bits(map_perm.bits).unwrap();
            pt.set_entry(vpn, new_ppn, pte_flags);
            old_frame
        };

        #[cfg(any(target_arch = "loongarch64", target_arch = "riscv64"))]
        self.flush_tlb_targets();
        drop(old_frame);
        true
    }
    /// Resolve a COW transition, or observe that another writable pin resolved
    /// it after this caller's first PTE check. The latter is a valid optimistic
    /// retry outcome rather than an invalid user pointer.
    fn resolve_cow_or_observe_writable(&self, bad_addr: usize) -> bool {
        let vpn = VirtAddr::from(bad_addr).std_floor();
        self.handle_cow_fault(bad_addr)
            || self
                .page_table
                .read()
                .translate(vpn)
                .is_some_and(|pte| pte.is_valid() && pte.writable())
    }

    /// 只在固定用户缓冲区遇到缺页或 COW 时调用。重新固定时还会校验 VMA 和权限。
    pub(in crate::mm) fn fault_in_user_range(&self, start: usize, len: usize, write: bool) -> bool {
        let Some(end) = start.checked_add(len) else {
            return false;
        };
        let mut cursor = start;
        while cursor < end {
            let va = VirtAddr::from(cursor);
            let vpn = va.std_floor();
            let lookup = || self.page_table.read().translate_and_get_size(vpn);
            let mut entry = lookup();
            if !entry.is_some_and(|(pte, _)| pte.is_valid()) {
                // 其他核可能先完成映射，始终以复查结果为准。
                self.handle_page_fault(cursor);
                entry = lookup();
            }
            let Some((pte, size)) = entry else {
                return false;
            };
            if !pte.is_valid() || !pte.user_accessible() {
                return false;
            }
            if write {
                if !pte.writable() && !self.resolve_cow_or_observe_writable(cursor) {
                    return false;
                }
            } else if !pte.readable() {
                return false;
            }
            // 不同 VMA 可使用不同页大小，按当前 PTE 的剩余长度前进。
            cursor += (size.size() - va.actual_page_offset(size)).min(end - cursor);
        }
        true
    }

    fn translate(&self, vpn: VirtPageNum) -> Option<PageTableEntry> {
        // Keep the tree and this VMA stable through the page-table lookup.
        let areas = self.areas.read();
        let area_arc = areas
            .range(..=vpn)
            .next_back()
            .map(|(_, area)| Arc::clone(area))?;
        let area = area_arc.read();
        if !area.contains(vpn) {
            return None;
        }
        self.page_table.read().translate(vpn)
    }

    fn set_pte_dirty(&self, vpn: VirtPageNum) -> bool {
        let dirty = {
            let areas = self.areas.read();
            let Some((_, area_arc)) = areas.range(..=vpn).next_back() else {
                return false;
            };
            let area = area_arc.write();
            if !area.contains(vpn) {
                return false;
            }
            let mut pt = self.page_table.write();
            if let Some((pte, _)) = pt.find_pte_mut(vpn) {
                if !pte.is_valid() || !pte.writable() {
                    return false;
                }
                #[cfg(target_arch = "riscv64")]
                if pte.flags().contains(PTEFlags::D) {
                    return false;
                }
                pte.set_dirty();
                true
            } else {
                false
            }
        };
        if dirty {
            self.flush_tlb_local();
        }
        dirty
    }
    /// Resolve a lazy fault inside an existing user VMA.
    ///
    /// The stack is a fixed, sparse VMA, so a fault never changes a VMA range
    /// or tree key.  Keep the VMA tree and metadata stable until the new PTE
    /// is committed: `areas.read -> area.read -> page_table.write`.
    #[no_mangle]
    #[inline(never)]
    fn handle_page_fault(&self, bad_addr: usize) -> bool {
        let vpn = VirtAddr::from(bad_addr).std_floor();

        let mapped = {
            let areas = self.areas.read();
            let Some(area_arc) = areas
                .range(..=vpn)
                .next_back()
                .map(|(_, area)| Arc::clone(area))
            else {
                return false;
            };
            let area = area_arc.read();
            if !area.contains(vpn) {
                return false;
            }
            if area.map_type == MapType::Guard
                || !area.map_perm.contains(MapPermission::U)
                || !area
                    .map_perm
                    .intersects(MapPermission::R | MapPermission::W | MapPermission::X)
            {
                return false;
            }

            let page_size = area.page_size;
            let mut pt = self.page_table.write();
            if pt.translate(vpn).is_some_and(|pte| pte.is_valid()) {
                // A concurrent fault may have won the race.  The trap path
                // rechecks the requested permission and refreshes its local
                // TLB before retrying.
                false
            } else {
                area.try_map_one(&mut pt, vpn, page_size)
            }
        };
        if !mapped {
            return false;
        }
        #[cfg(target_arch = "riscv64")]
        self.flush_tlb_local();
        #[cfg(target_arch = "loongarch64")]
        {
            self.flush_tlb_local();
            unsafe { asm!("ibar 0") };
        }
        true
    }

    #[cfg(target_arch = "riscv64")]
    /// 保留 RISC-V 的 SIGBUS 判定，处理仍无有效页表项的共享文件映射。
    fn check_mmap_page_fault(&self, bad_addr: usize) -> bool {
        let vpn = VirtAddr::from(bad_addr).std_floor();
        let areas = self.areas.read();
        let Some((_, area_arc)) = areas.range(..=vpn).next_back() else {
            return false;
        };
        let area = area_arc.read();
        if !area.contains(vpn)
            || area.map_type != MapType::File
            || !area.is_shared
            || area.backing_file.is_none()
        {
            return false;
        }
        !self
            .page_table
            .read()
            .translate(vpn)
            .is_some_and(|pte| pte.is_valid())
    }
}
