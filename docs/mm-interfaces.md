# mm 对外接口与调用关系

[mm/mod.rs](../os/src/mm/mod.rs) 集中导出内存管理接口。进程和系统调用层选择地址空间，架构层解码硬件异常，文件系统组织文件内容。映射、页表、页帧以及刷新 TLB 的顺序由 `mm` 管理。

## 调整结果

| 职责 | 上轮页帧合并后 | 本轮解耦后 | 调用方现在关心什么 |
|---|---:|---:|---|
| 初始化与统计 | 5 | 3 | 启动、容量、DMA 预留区 |
| 物理内存与地址 | 13 | 9 | 分配、页帧内容、物理地址和设备缓冲区 |
| 地址空间生命周期 | 6 | 6 | ELF 装载、派生地址空间、内核栈、futex 键 |
| 虚拟内存映射 | 11 | 6 | 对指定地址空间执行映射操作 |
| 地址翻译与缺页 | 7 | 1 | 故障地址、访问类型和处理结果 |
| 地址空间切换与 TLB | 9 | 7 | 地址空间切换与替换时机 |
| 映射查询与诊断 | 4 | 3 | 映射快照、驻留状态、诊断 |
| 用户内存访问及缓冲区 | 13 | 13 | 5 个直接访问入口和 8 个缓冲区方法 |
| **总计** | **68** | **48** | **17 个模块函数和 31 个固有方法** |

合并 RISC-V 和 LoongArch 的 `virt` 配置，按 Rust 编译器 `-Zunpretty=thir-flat` 的定义标识区分同名方法，再按类型和名称跨架构去重。计入通过返回值或解引用调用的方法，排除字段、trait 方法和宏生成的接口。48 个入口均有模块外调用方。顶层的 31 个导出名称包括 17 个函数、13 个类型和 1 个子模块，与可调用入口部分重叠。

前三轮可调用入口依次为 159、70、68 个。本轮将 2 个内部补页方法收回，同时用 3 个缓冲区方法替代公开构造器和直接访问向量的做法，用户访问组数量保持不变。共享页缓存同步改从 `fs` 导出。第 2 组按当前主要职责计入 RISC-V 的内核缓冲区翻译。

## 地址空间内部结构

`MemorySet` 持有 ASID、软件身份、布局锁和页表锁。[layout.rs](../os/src/mm/memory_set/layout.rs) 将区域树、堆起点和当前堆顶放在同一把读写锁下。拆分映射时，[area.rs](../os/src/mm/memory_set/area.rs) 分割范围和驻留帧，布局层在写锁内登记右侧区域。

[elf.rs](../os/src/mm/memory_set/elf.rs) 负责解析主程序与解释器并建立初始布局。[kernel.rs](../os/src/mm/memory_set/kernel.rs) 建立内核映射和跳板。[mapping.rs](../os/src/mm/memory_set/mapping.rs) 管理堆与映射变更。[fork.rs](../os/src/mm/memory_set/fork.rs) 在父布局读锁内复制区域和堆边界，并协调写时复制与 TLB 刷新。

## 1. 初始化与统计

- `init(boot_info)` 发现启动布局，初始化堆、页帧和内核地址空间。RISC-V 安装页表后在内部运行 `remap_test`，检查代码、只读数据和可写数据的保护位。
- `memory_stats()` 一次返回 `MemoryStats { total_bytes, free_bytes }`。总量来自启动时发现的主内存区，空闲量按分配器的空闲基本页数计算。[procfs](../os/src/fs/procfs.rs) 负责转换为 KiB。
- `dma_region()` 返回预留物理地址范围，区间右端不含在内。[DMA 分配器](../os/src/drivers/dma.rs) 不再接触堆与页帧池的布局。

`boot_memory` 和 `get_free_frames` 限于内部使用，原 `memory_size` 的计算并入统计接口。

## 2. 物理内存与地址管理

| 接口 | 功能与边界 |
|---|---|
| `frame_alloc(page_size)` | 分配并清零页帧，返回 `Option<FrameTracker>`。最后一个引用释放时归还物理页 |
| `Frame::get_bytes_array()` | 按分配时记录的大小取得整页字节切片。管道、tmpfs、memfd、块缓存及 ext4 共用此入口 |
| `PageSize::size()` | 返回 4 KiB、2 MiB 或 1 GiB 对应的字节数 |
| `PhysAddr::std_floor()`、`std_ceil()`、`std_aligned()` | 分别取向下、向上对齐的物理页号，或检查基本页对齐，供 DMA 和 PCI 使用 |
| `PhysAddr::get_cached_addr()`、`get_uncached_addr()` | 分别得到普通内存和设备访问使用的窗口地址。LoongArch 的两个窗口不同 |
| `kernel_buffer_phys(addr, len)` | RISC-V VirtIO 取得内核缓冲区的物理起点。直接映射与内核页表查询由 mm 选择 |

[页帧](../os/src/mm/frame_allocator.rs) 的 `ppn` 限于 mm 内部。原 `PhysPageNum::get_bytes_array` 和 `get_bytes_array_with_size` 已合并到 `Frame`。切片生命周期受页帧借用约束，共享页帧仍需调用方协调互斥访问。DMA 的已分配区间使用标准库的 `Range<PhysPageNum>`，内部虚拟页区间类型不再导出。

## 3. 地址空间生命周期

| 调用方 | 入口 | 职责 |
|---|---|---|
| 初始进程 | `MemorySet::from_elf` | 从内存中的 ELF 字节建立地址空间 |
| exec | `MemorySet::from_elf_file_with_interp_loader` | 读取 ELF 元数据，装载主文件和解释器，按需映射文件页 |
| fork | `MemorySet::from_existed_user` | 复制布局，共享已驻留页，收紧写时复制权限并刷新父进程翻译 |
| 内核栈分配 | `map_kernel_stack` | 建立内核读写映射并执行所需的共享页表刷新 |
| 内核栈释放 | `unmap_kernel_stack` | 撤销映射，完成必要的 TLB 刷新，再释放页帧 |
| futex 与线程退出 | `MemorySet::futex_key` | 从用户地址和共享策略计算等待队列的键 |

[进程模块](../os/src/process/id.rs) 管理栈编号、位置和复用策略。内核地址空间对象、通用映射增删方法和回收时序都留在 [memory_set.rs](../os/src/mm/memory_set.rs)。ASID、进程、IPC 和回环设备复用独立的[编号分配器](../os/src/id_allocator.rs)。

## 4. 虚拟内存映射管理

系统调用层校验 ABI 参数和描述符权限，取得目标地址空间。以下方法都在该 `MemorySet` 上执行，支持 userfaultfd 操作故障线程的地址空间。

- `brk` 查询或调整程序堆顶，参数为零时查询。
- `mmap` 建立匿名或文件映射，`munmap` 撤销指定区间。
- `mprotect` 调整访问权限，`mlock_range` 处理区间锁定。
- `mremap` 统一处理缩小、就地扩展和允许移动时的迁移。优先移动完整私有匿名映射的页表项和页帧引用，其他情况沿用复制回退路径。当前不支持 `MREMAP_FIXED`。

原 `do_brk`、`do_mmap`、`do_munmap` 对当前任务的重复查询已删除。原有两种扩容算法限于 mm 内部。[mmap.rs](../os/src/mm/mmap.rs) 保存映射标志和权限定义。文件页缓存及同步由 [fs](../os/src/fs/mod.rs) 统一导出。

## 5. 地址翻译与缺页处理

[MemorySet::resolve_user_fault](../os/src/mm/memory_set/fault.rs) 接收故障地址和 `FaultAccess`。两套异常处理程序只需将硬件原因转换成读、写、执行或 LoongArch 页修改例外。

`mm` 负责置脏、写时复制、懒分配、文件补页和并发缺页后的权限复查。处理成功返回 `Resolved`。RISC-V 共享文件映射补页失败时保留 `BusError` 分支，架构层发送 SIGBUS。其余未解决的异常返回 `Unhandled`，架构层继续处理 userfaultfd 或信号。页表项和内部重试策略不再对外公开。

## 6. 地址空间切换与 TLB 管理

- `kernel_token`、`MemorySet::token` 分别取得内核和指定地址空间的硬件页表标识。`MemorySet::asid` 提供地址空间编号。
- RISC-V 的 `switch_mm` 用于常规切换。`replace_current_mm` 用于 exec 和退出，在放弃旧地址空间时先刷新旧翻译，再安装目标页表。目标为空时切回内核页表。
- LoongArch 的 `enter_user_mm`、`leave_user_mm` 登记进入或离开用户地址空间的处理器。

本核刷新、针对活跃核的刷新及共享内核映射刷新都由 mm 在相应的页表操作中完成。进程模块无需维护页帧释放与刷新之间的顺序。

## 7. 映射查询与诊断

[query.rs](../os/src/mm/memory_set/query.rs) 提供三个只读入口。

- `MemorySet::mappings()` 返回按地址排序的区间及权限快照。procfs 在释放区域锁后组织 `/proc/[pid]/maps` 文本。
- `MemorySet::page_residency(start, len)` 按区域查找映射，按基本页返回驻留位。未驻留的惰性页为 0，已驻留为 1，空洞返回 `ENOMEM`。查询不会触发补页。[mincore](../os/src/syscall/mm/mincore.rs) 在查询完成后固定输出缓冲区并写回。
- `MemorySet::debug_dump_areas` 在异常诊断中打印堆边界和相关映射。

区域树、页表、`VersionedArea`、`MapArea` 及相关锁守卫均限制在 mm 内。调用方无需掌握区域树、区域和页表的锁顺序。

## 8. 用户内存访问

[user_access.rs](../os/src/mm/user_access.rs) 保持五个直接入口。

| 接口 | 功能 |
|---|---|
| `read_user`、`write_user` | 读取或写回单个 ABI 值，允许跨页 |
| `read_user_string` | 有界读取 NUL 结尾的字符串，区分地址错误与超长 |
| `pin_user_readable`、`pin_user_writable` | 分别固定可读或可写的用户范围，并在需要时补页或解除写时复制 |

[UserBuffer](../os/src/mm/user_buffer.rs) 的八个方法负责数据传递。`len` 查询总长度，`read`、`write` 在缓冲区和切片间复制，`read_into_buffer` 在缓冲区间复制。`segments`、`segments_mut` 按段遍历，`append` 转移分段和页帧引用，`unsafe from_kernel_slice` 包装调用方负责维持有效的内核切片。

信号帧、TID 回写和 exec 栈初始化直接使用上述入口。原读写范围预检查合并为内部补页路径，按实际页大小前进并在固定时复查权限。外部模块不再直接操作分段向量。

## 验证范围

[initproc_mmtest](../user/src/bin/initproc_mmtest.rs) 覆盖用户地址跨页访问、`brk` 扩缩、`mincore` 驻留位和空洞、`mremap` 移动以及 fork。RISC-V 另测 memfd 的 4 KiB 和 2 MiB 跨页读写。LoongArch 当前未实现 `memfd_create`。
