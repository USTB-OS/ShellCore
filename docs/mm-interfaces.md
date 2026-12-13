# mm 模块接口清单与收敛建议

本次将 [user_access.rs](../os/src/mm/user_access.rs) 的公开函数从 7 个精简为 5 个。以下是对其他内存管理接口的评估，尚未在工作区删除这些实现。

## 统计范围

[mm/mod.rs](../os/src/mm/mod.rs) 直接导出 **46 个名字**。排除用户访问相关的 9 个名字后，剩 **37 个**，包括 15 个函数、16 个类型或 trait、5 个模块和 1 个静态对象。这里排除的是 5 个访问函数、`UserCStringError`、`UserBuffer`、`UserBufferSegment` 和 `user_buffer` 模块。

从内核其他模块能调用什么来看，展开子模块和类型方法后，共有 **159 个函数和固有方法**。剔除 5 个访问函数、11 个缓冲区方法以及 `MemorySet::ensure_readable_user_range` 和 `ensure_writable_user_range` 后，剩 **141 个**。两个统计口径有重叠，不能相加。

| 调用范围 | 模块函数（含重导出） | 类型方法 | 合计 | 建议 |
|---|---:|---:|---:|---|
| 其他模块有引用 | 15 | 42 | 57 | 保留，先迁移调用方再考虑进一步封装 |
| 仅 mm 内部引用 | 4 | 56 | 60 | 保留实现，缩为私有或 `pub(super)` |
| 无引用或重导出路径无使用者 | 3 | 21 | 24 | 20 个实现可优先删除，1 个仅撤销重导出，3 个暂时内部保留 |
| 总计 | 22 | 119 | 141 | |

统计基于 RISC-V 和 LoongArch 的 `virt`、`release`、`INIT=sh` 配置。按所属类型和名称去重，两个架构分别为 139 和 135 个。统计可经公开路径或返回值访问的手写 `pub` 和 `pub(crate)` 函数与固有方法，包含 `FrameTracker` 解引用后可调用的 `Frame` 方法。字段、trait 方法、宏生成的方法、注释和私有模块中不可达的函数均不计入。重导出的外部模块或类型不递归展开，例如 `mm::pte` 与 `PageCache`。

## 37 个顶层名字如何取舍

| 类别 | 建议保持现有路径 | 可取消顶层导出或收为内部 |
|---|---|---|
| 函数（15） | `init`、`boot_memory`、`memory_size`、`get_free_frames`、`frame_alloc`、`kernel_token`、`flush_kernel_tlb_targets`、`switch_mm`、`enter_user_mm`、`leave_user_mm`、`remap_test` | `frame_dealloc`、`kernel_asid`、`active_tokens`、`running_harts` |
| 类型与 trait（16） | `PhysAddr`、`PhysPageNum`、`VirtAddr`、`VirtPageNum`、`PageSize`、`PTEFlags`、`FrameTracker`、`MemorySet`、`MapPermission`、`FutexKey` | `StepByOne`、`MapType`、`PageTable`、`MapArea`、`VersionedArea`、`FutexSharedObject` |
| 模块（5） | `mmap` | `address`（先迁移 DMA）、`flags`、`page_table`、`pte` |
| 静态对象（1） | `KERNEL_SPACE` | — |

## 优先处理的边界

1. **收起页表写入口。** [PageTable](../os/src/mm/page_table.rs) 的 15 个方法都只在 mm 内部使用。保留 `PageSize`，移除 [syscall/process/mod.rs](../os/src/syscall/process/mod.rs) 中多余的 `PageTable` 重导出，再将 `page_table` 模块和 `MemorySet.page_table` 字段限制在 mm 内。页表修改、刷新 TLB 和释放旧帧的顺序由 mm 管理。
2. **限制映射区域的暴露。** [procfs](../os/src/fs/procfs.rs#L487) 读取地址范围和权限，[mincore](../os/src/syscall/mm/mincore.rs#L40) 查询映射与驻留状态。二者都直接访问 `MemorySet.areas`。先提供只读的区域信息和驻留查询，再隐藏 `areas`、`MapArea.vpn_range` 和区域锁。当前 `area_snapshot` 返回的仍是可加锁的区域对象，不能原样作为只读信息接口。
3. **集中页帧释放。** 外部保留 `frame_alloc`、`FrameTracker` 和 `get_free_frames`。只有 [Frame::drop](../os/src/mm/frame_allocator.rs#L48) 使用 `frame_dealloc`，可移除顶层重导出并改为文件私有。
4. **缩小架构与缓存重导出。** 保留调度和陷阱路径调用的 `switch_mm`、`enter_user_mm`、`leave_user_mm` 及 `flush_kernel_tlb_targets`。将 `active_tokens`、`running_harts`、`free_up_mem_space` 改为内部导入。保留 `mmap::sync_shared_page_cache`，目前 `sync` 和 `msync` 都调用它。
5. **整理顶层类型与模块。** 可取消 `StepByOne`、`MapType`、`PageTable`、`MapArea`、`VersionedArea`、`FutexSharedObject` 的顶层重导出，保留内部定义。保留 `FutexKey` 及其共享对象语义。可隐藏 `flags`、`pte` 模块并继续导出 `PTEFlags`。若隐藏 `address`，需从 mm 顶层导出 `SimpleRange`，同步修改 [DMA 分配器](../os/src/drivers/dma.rs#L8) 的导入。保留 `mmap` 模块。

## 24 个未使用的函数或导出路径

下表中特别区分同名的类型方法。删除上层包装时，仍被调用的底层方法需要保留。

| 所属模块或类型 | 数量 | 建议优先删除的实现 |
|---|---:|---|
| `mm` | 1 | `kernel_asid` |
| `VirtAddr` | 3 | `full_addr`、`std_aligned`、`actual_aligned` |
| `PhysAddr`、`PhysPageNum` | 2 | `PhysAddr::get_ref`、`PhysPageNum::get_mut` |
| `SimpleRange`、`RangeWithStep` | 3 | `SimpleRange::add_step`、`RangeWithStep::get_start`、`RangeWithStep::get_end` |
| `PageSize` | 1 | `size_bits` |
| `VersionedArea` | 2 | `version`、`frame_for_vpn`。保留写锁使用的版本计数及 `MapArea::frame_for_vpn` |
| `MapArea` | 2 | `get_vpn_range`、`_get_data` |
| `MemorySet` | 6 | `insert_file_area`、`activate`、`translate_create`、`recycle_data_pages`、`shrink_to`、`append_to`。保留 `PageTable::translate_create` 和 `MapArea` 的伸缩方法 |

其余 4 个入口分别处理。

- **仅撤销 1 个重导出**，移除 `mm::mmap::tick_sync`，保留驱动层实现。[写回线程](../os/src/process/task/worker.rs#L150) 直接使用驱动层路径。
- **另外 3 个建议先改为内部可见**。其中，`MemorySet::area_snapshot` 可用于整理 procfs 的只读查询。`MemorySet::sync_shared_pages` 需要和按地址空间写回的需求一起评估，目前 [msync](../os/src/syscall/mm/msync.rs) 调用全局页缓存同步。`mmap::do_madvise_dontneed` 的调用在 [madvise](../os/src/syscall/mm/madvise.rs#L30) 中已被注释，当前分支返回 `ENOSYS`。如计划支持 `MADV_DONTNEED`，可复用现有实现。

## 全部 141 个入口的分类

每行按类型或模块分组。内部列表示实现仍有直接引用，其中可能包含仅由未使用入口调用的辅助函数。删除上层入口后应重新检查这些依赖。

| 所属范围 | 保留对外 | 收为内部 | 无引用或重导出未用 |
|---|---|---|---|
| `mm`（15） | `boot_memory`、`memory_size`、`get_free_frames`、`frame_alloc`、`kernel_token`、`flush_kernel_tlb_targets`、`remap_test`、`init`、`switch_mm`、`enter_user_mm`、`leave_user_mm` | `frame_dealloc`、`active_tokens`、`running_harts` | `kernel_asid` |
| `mm::mmap`（7） | `do_brk`、`do_mmap`、`do_munmap`、`sync_shared_page_cache` | `free_up_mem_space` | `do_madvise_dontneed`、`tick_sync` |
| `MemorySet`（41） | `token`、`asid`、`flush_tlb_targets`、`flush_tlb_local`、`start_brk`、`current_brk`、`insert_framed_area`、`remove_area_with_start_vpn`、`from_elf`、`from_elf_file_with_interp_loader`、`from_existed_user`、`handle_cow_fault`、`translate`、`translate_va`、`futex_key`、`set_pte_dirty`、`mmap`、`mremap_inplace`、`mremap_move_private_anon`、`mprotect`、`mlock_range`、`handle_page_fault`、`debug_dump_areas`、`pte_satisfies`、`check_mmap_page_fault` | `install_kernel_space`、`new_bare`、`change_program_brk`、`push`、`new_kernel`、`from_elf_with_interp_loader`、`munmap`、`madvise_dontneed` | `area_snapshot`、`insert_file_area`、`activate`、`translate_create`、`sync_shared_pages`、`recycle_data_pages`、`shrink_to`、`append_to` |
| `VersionedArea`（5） | `read` | `new`、`write` | `version`、`frame_for_vpn` |
| `MapArea`（19） | `get_map_permission`、`contains` | `new`、`frame_for_vpn`、`is_frame_backed_mapping`、`from_another`、`unmap_one`、`clone_meta_with_new_range`、`try_map_one`、`map_one`、`map`、`unmap`、`shrink_to`、`append_to`、`resize`、`copy_data`、`sync_back_to_file` | `get_vpn_range`、`_get_data` |
| `PageTable`（15） | — | `new`、`share_kernel_half`、`find_pte`、`find_pte_mut`、`map`、`unmap`、`move_entry`、`translate`、`translate_and_get_size`、`translate_create`、`set_flags`、`set_entry`、`translate_va`、`token`、`take_frames` | — |
| `PageSize`（4） | `size` | `num_pages`、`walk_level` | `size_bits` |
| `Frame`（1） | `get_bytes_array` | — | — |
| `VirtAddr`（7） | `std_floor` | `std_ceil`、`std_page_offset`、`actual_page_offset` | `full_addr`、`std_aligned`、`actual_aligned` |
| `PhysAddr`（10） | `std_floor`、`std_ceil`、`std_aligned`、`get_cached_addr`、`get_uncached_addr` | `get_mut`、`std_page_offset`、`actual_page_offset`、`actual_aligned` | `get_ref` |
| `VirtPageNum`（2） | `start_addr` | `indexes` | — |
| `PhysPageNum`（5） | `get_bytes_array`、`get_bytes_array_with_size` | `get_pte_array_ref`、`get_pte_array` | `get_mut` |
| `SimpleRange`（5） | `new`、`get_start`、`get_end` | `contains` | `add_step` |
| `SimpleRangeIterator`（1） | — | `new` | — |
| `RangeWithStep`（3） | — | `new` | `get_start`、`get_end` |
| `StepRangeIterator`（1） | — | `new` | — |

## 验证与限制

通过 Rust 编译器的 `-Zunpretty=thir-flat` 输出按定义标识核对引用，区分同名方法，再核对各重导出的实际导入路径。仅统计编译配置中存在的直接引用，不推断运行频次。例如 `remap_test` 仍由 [RISC-V 启动流程](../os/src/main.rs#L159) 调用，应保留。

在临时副本中限制内部方法的可见性，暂时禁用未引用实现，删除多余重导出，并同步调整 DMA、系统调用和 tmpfs 的导入后，两种架构的 Release 构建与 QEMU BusyBox 基础操作均通过。工作区的运行测试针对五接口重构，未覆盖其他开发板或完整竞赛测试集。
