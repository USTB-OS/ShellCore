//! Clone a user address space and install copy-on-write mappings.

use super::*;

impl MemorySet {
    /// Create a new address space by copy code&data from a exited process's address space.
    pub fn from_existed_user(user_space: &Self) -> Self {
        let memory_set = Self::new_bare();
        // 用户态信号恢复跳板
        memory_set.map_user_trampoline();

        // 快照父进程：只持有 areas 读锁；页表按“area -> PageTable”顺序逐段获取。
        let parent_areas = user_space.layout.read();

        let mut leases = BTreeMap::new();
        let mut copy_area = |area: &MapArea| {
            let mut copy = MapArea::from_another(area);
            if let Some((_, token)) = &mut copy.attachment {
                let id = Arc::as_ptr(token) as *const () as usize;
                *token = leases.entry(id).or_insert_with(|| token.fork()).clone();
            }
            copy
        };
        let mut parent_permissions_tightened = false;
        // 复制用户拥有的段
        for area_arc in parent_areas.regions.values() {
            // Fork may turn a private writable mapping into COW.  Hold the
            // area's write transaction while copying its frame ownership and
            // tightening parent PTEs so the version covers that commit.
            let mut area = area_arc.write();
            let map_type = area.map_type;
            // 采用共享内核页表之后实际上弃用，暂时保留接口
            if map_type == MapType::BorrowedKernel {
                continue;
            }
            // Guard areas contain metadata only and deliberately have no PTE.
            // Copying one through push() would call map_one(), while a guard
            // mapping is supposed to be a no-op rather than an allocation.
            if map_type == MapType::Guard {
                let new_area = copy_area(&area);
                let key = new_area.vpn_range.get_start();
                memory_set
                    .layout
                    .write()
                    .regions
                    .insert(key, Arc::new(VersionedArea::new(new_area)));
                continue;
            }
            let map_perm = area.map_perm;
            let is_shared = area.is_shared;
            let page_size = area.page_size;
            let vpn_range = area.vpn_range;
            // 优化：空的 PROT_NONE 区域不需要复制页表，跳过页表访问
            if (!map_perm.contains(MapPermission::U)
                || !map_perm.intersects(MapPermission::R | MapPermission::W | MapPermission::X))
                && area.data_frames.lock().is_empty()
            {
                let new_area = copy_area(&area);
                let key = new_area.vpn_range.get_start();
                memory_set
                    .layout
                    .write()
                    .regions
                    .insert(key, Arc::new(VersionedArea::new(new_area)));
                continue;
            }
            let share_user_pages = matches!(map_type, MapType::Framed | MapType::File);
            if share_user_pages {
                let new_area = copy_area(&area);
                let key = new_area.vpn_range.get_start();
                let child_area_arc = Arc::new(VersionedArea::new(new_area));
                memory_set
                    .layout
                    .write()
                    .regions
                    .insert(key, child_area_arc.clone());
                let mut child_area = child_area_arc.write();
                // 只遍历父进程实际已分配的页
                let mapped_vpns: Vec<VirtPageNum> = area
                    .data_frames
                    .lock()
                    .keys()
                    .copied()
                    .filter(|vpn| *vpn >= vpn_range.get_start() && *vpn < vpn_range.get_end())
                    .collect();
                for vpn in mapped_vpns {
                    let Some(src_pte) = user_space.page_table.read().translate(vpn) else {
                        continue;
                    };
                    if !src_pte.is_valid() {
                        continue;
                    }
                    let Some(frame_tracker) = area.data_frames.lock().get(&vpn).cloned() else {
                        warn!(
                            "fork: valid user PTE at vpn {:#x} has no owning frame",
                            vpn.0
                        );
                        continue;
                    };
                    if src_pte.ppn() != frame_tracker.ppn {
                        warn!(
                            "fork: PTE/frame mismatch at vpn {:#x}: pte={:#x}, frame={:#x}",
                            vpn.0,
                            src_pte.ppn().0,
                            frame_tracker.ppn.0
                        );
                        continue;
                    }
                    let writable_cow = map_perm.contains(MapPermission::W) && !is_shared;
                    let child_perm = if writable_cow {
                        map_perm & !MapPermission::W
                    } else {
                        map_perm
                    };
                    let child_flags = PTEFlags::from_bits(child_perm.bits).unwrap();
                    memory_set
                        .page_table
                        .write()
                        .map(vpn, src_pte.ppn(), child_flags, page_size);
                    child_area.data_frames.lock().insert(vpn, frame_tracker);
                    if writable_cow {
                        parent_permissions_tightened = true;
                        let parent_perm = map_perm & !MapPermission::W;
                        let parent_flags = PTEFlags::from_bits(parent_perm.bits).unwrap();
                        user_space
                            .page_table
                            .write()
                            .set_flags(vpn, parent_flags, page_size);
                    }
                }
            } else {
                // 恒等映射和窗口映射的物理页号由虚拟页号决定。
                // push 已为子进程建立相同映射，无需把物理页复制到自身。
                debug_assert!(matches!(map_type, MapType::Identical | MapType::Windowed));
                let new_area = copy_area(&area);
                let start_va: VirtAddr = new_area.vpn_range.get_start().into();
                memory_set.push(new_area, None, start_va.0);
            }
        }
        // 复制 brk 与堆起点
        {
            let mut child = memory_set.layout.write();
            child.brk = parent_areas.brk;
            child.start_brk = parent_areas.start_brk;
        }
        drop(parent_areas);
        #[cfg(any(target_arch = "loongarch64", target_arch = "riscv64"))]
        if parent_permissions_tightened {
            user_space.flush_tlb_targets();
        }
        #[cfg(target_arch = "riscv64")]
        memory_set.install_kernel_space();
        memory_set
    }
}
