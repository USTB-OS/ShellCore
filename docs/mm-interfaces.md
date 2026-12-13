# mm 对外接口与调用关系

[mm/mod.rs](../os/src/mm/mod.rs) 是内核其他模块的导入入口。地址、页表、页帧分配器和用户缓冲区的实现模块均为私有。只有 [mmap](../os/src/mm/mmap.rs) 保留公开子模块路径，供系统调用和文件系统使用。

## 收缩结果

| 统计对象 | 调整前 | 调整后 |
|---|---:|---:|
| 顶层导出名称 | 46 | 31 |
| 函数与固有方法，含用户访问 | 159 | 70 |
| 其中，用户访问及缓冲区 | 18 | 13 |
| 其中，其他内存管理功能 | 141 | 57 |

顶层 31 个名称包含 16 个函数、13 个类型、1 个静态对象和 1 个子模块。70 个可调用入口包含 20 个模块函数和 50 个类型方法。两个口径有重叠，不能相加。

统计合并 RISC-V 与 LoongArch 的 `virt` 配置。根据 Rust 编译器 `-Zunpretty=thir-flat` 的定义标识区分同名方法，按类型和名称对两个架构去重，并单独核对重导出路径。涵盖 `mm` 外能调用的手写函数与固有方法，包括通过返回值或解引用调用的方法。字段、trait 方法、宏生成的方法和外部类型自带的方法未计入。每个保留的函数或方法在至少一种架构上都有模块外调用方。

## 其他模块如何使用 mm

| 调用方 | 主要功能 | 典型调用路径 |
|---|---|---|
| [内核启动](../os/src/main.rs) | 发现物理内存，初始化堆和页帧分配器，建立内核地址空间。RISC-V 还会检查内核段的映射权限 | `mm::init`、`remap_test` |
| [进程与调度](../os/src/process/task/clone.rs) | 装载 ELF，创建或共享进程地址空间，分配内核栈，切换地址空间，准备信号帧。调度器用 `FutexKey` 区分等待队列 | `from_existed_user`、`from_elf_file_with_interp_loader`、`switch_mm` |
| [体系结构](../os/src/arch) | 处理缺页、写时复制和脏页异常，检查页表权限，维护地址翻译缓存（TLB） | `handle_page_fault`、`handle_cow_fault`、`set_pte_dirty`、`flush_tlb_local` |
| [系统调用](../os/src/syscall) | 在用户空间与内核之间复制参数和结果，建立、调整和撤销映射，管理堆、权限和共享内存 | `read_user`、`pin_user_writable`、`mmap::do_mmap`、`mprotect` |
| [文件系统](../os/src/fs) | 为管道、tmpfs 和 memfd 分配物理页，处理用户缓冲区与用户缺页请求，生成进程映射和内存统计 | `frame_alloc`、`UserBuffer`、`MemorySet::mmap`、`get_free_frames` |
| [ext4](../os/src/ext4fs/vfs.rs) | 从共享页缓存取得文件页，在读写期间持有页帧引用 | `mmap::SHARED_PAGE_CACHE_MANAGER`、`Frame::get_bytes_array` |
| [设备驱动](../os/src/drivers/dma.rs) | 管理 DMA 预留区，转换物理地址和缓存窗口地址，为块缓存分配页帧 | `boot_memory`、`SimpleRange`、`PhysAddr::get_uncached_addr` |
| [网络](../os/src/net/socket.rs) | 通过已固定的缓冲区传递套接字和 Netlink 数据，用户指针的检查由系统调用层完成 | `UserBuffer::len`、`UserBuffer.buffers` |

## 70 个可调用入口，按职责归类

一个接口可以有多个调用方，以下按主要职责只列一次。未标明类型的函数位于 `mm` 顶层。

| 职责 | 数量 | 接口 |
|---|---:|---|
| 启动和容量统计 | 5 | `init`、`boot_memory`、`memory_size`、`get_free_frames`、`remap_test` |
| 物理地址、页帧与 DMA | 15 | `frame_alloc`、`Frame::get_bytes_array`、`PageSize::size`、`PhysPageNum::get_bytes_array`、`PhysPageNum::get_bytes_array_with_size`、`PhysAddr::std_floor`、`PhysAddr::std_ceil`、`PhysAddr::std_aligned`、`PhysAddr::get_cached_addr`、`PhysAddr::get_uncached_addr`、`VirtAddr::std_floor`、`VirtPageNum::start_addr`、`SimpleRange::new`、`SimpleRange::get_start`、`SimpleRange::get_end` |
| 地址空间生命周期、内核栈与 futex | 6 | `MemorySet` 的 `from_elf`、`from_elf_file_with_interp_loader`、`from_existed_user`、`insert_framed_area`、`remove_area_with_start_vpn`、`futex_key` |
| 堆、映射与文件页同步 | 11 | `mmap::do_brk`、`mmap::do_mmap`、`mmap::do_munmap`、`mmap::sync_shared_page_cache`，以及 `MemorySet` 的 `start_brk`、`current_brk`、`mmap`、`mremap_inplace`、`mremap_move_private_anon`、`mprotect`、`mlock_range` |
| 地址翻译与缺页处理 | 7 | `MemorySet` 的 `translate`、`translate_va`、`handle_page_fault`、`handle_cow_fault`、`set_pte_dirty`、`pte_satisfies`、`check_mmap_page_fault` |
| 地址空间切换与 TLB | 9 | `kernel_token`、`switch_mm`、`enter_user_mm`、`leave_user_mm`、`flush_kernel_tlb_targets`，以及 `MemorySet` 的 `token`、`asid`、`flush_tlb_local`、`flush_tlb_targets` |
| 映射查询与诊断 | 4 | `VersionedArea::read`、`MapArea::contains`、`MapArea::get_map_permission`、`MemorySet::debug_dump_areas` |
| 用户内存访问与缓冲区 | 13 | `read_user`、`write_user`、`read_user_string`、`pin_user_readable`、`pin_user_writable`，`MemorySet` 的 `ensure_readable_user_range`、`ensure_writable_user_range`，以及 `UserBuffer` 的 `new`、`from_kernel_slice`、`len`、`read`、`write`、`read_into_buffer` |

## 实现边界

- [PageTable](../os/src/mm/page_table.rs) 的 15 个方法都限制在 mm 内。异常处理仍可请求 `MemorySet` 查询映射或更新脏位。底层页表、区域写锁及页表帧的释放顺序由 mm 管理。
- [页帧分配器](../os/src/mm/frame_allocator.rs) 返回 `FrameTracker`。最后一个引用释放时，`Frame::drop` 自动归还页帧。其他模块无需调用释放函数。
- [用户地址访问](../os/src/mm/user_access.rs) 保留 5 个直接入口。需要复制单个值或字符串时使用 `read_user`、`write_user`、`read_user_string`。跨页 I/O 使用 `pin_user_readable`、`pin_user_writable`，并在访问期间持有返回的 `UserBuffer`。
- [procfs](../os/src/fs/procfs.rs#L487) 和 [mincore](../os/src/syscall/mm/mincore.rs#L40) 仍直接读取 `MemorySet.areas`。前者读取地址范围和权限，后者区分未映射、已映射但未驻留和已驻留。该字段仍暴露区域表及其锁。
- `area_snapshot`、`sync_shared_pages` 和 `do_madvise_dontneed` 仅保留私有实现。当前 `msync` 使用全局页缓存同步，`MADV_DONTNEED` 仍返回 `ENOSYS`。驱动层的 `tick_sync` 仍由写回线程直接调用。
