# ShellCore 内核开发者指南

[启动与评测](#启动与评测) · [模块地图](#模块地图) · [任务与并发](#任务与并发) · [地址空间](#地址空间) · [文件与存储](#文件与存储) · [网络与设备](#网络与设备) · [跨模块实例](#跨模块实例) · [故障定位](#按故障现象定位) · [赛前回归](#赛前回归)

## 启动与评测

**先确认比赛要启动的 PID 1。** 当前仓库默认入口和本地镜像测试入口运行的程序不同，后台工作线程也不同。换镜像时，先检查根目录布局、脚本路径和解释器，再判断内核功能是否缺失。

| 用途 | 构建或运行入口 | 实际行为 |
| --- | --- | --- |
| 默认提交构建 | 根目录 `make all BOARD=virt INIT=default` | 生成 `kernel-rv` 和 `kernel-la`。[initproc.rs](../user/src/bin/initproc.rs) 先打印 buildstorm 脚本，再依次尝试运行 `/glibc` 下的 cagent 和 buildstorm |
| 手工复现 | `make test-rv INIT=sh RV_SMP=2` 或 `make test-la INIT=sh LA_SMP=2 LA_MEM=2G` | [initproc_sh.rs](../user/src/bin/initproc_sh.rs) 先尝试 Bash，再尝试 musl BusyBox。两目标共用 `kernel_output.log` |
| 内核回归 | `make regression-rv`、`make regression-la` | 内嵌 [initproc_mmtest.rs](../user/src/bin/initproc_mmtest.rs)，启动期另跑块缓存自测 |
| 镜像脚本 | `make suites-rv`、`make suites-la` | 构建 `sh` 入口。[运行器](../scripts/image_suites.py) 对每个脚本单独启动快照，进入对应目录后用 `sh` 运行 |

[根 Makefile](../Makefile) 负责构建用户程序、复制到架构目录、构建内核、复制最终产物。[os/build.rs](../os/build.rs) 将 `INIT`、`BOARD`、`LOG` 转为条件编译配置。[process/init.rs](../os/src/process/init.rs) 用 `include_bytes!` 嵌入选定的用户 ELF。**只重编内核可能用到旧 PID 1**。改动 `user/` 后从根目录运行对应完整目标。套件目标直接使用 `os/target/` 下的 ELF，不能据此推断根目录两个提交产物已更新。

### Linux 参考内核

首次使用时重建 Dev Container，并在仓库根目录执行 `git submodule update --init --depth 1 linux`。将解压后的比赛镜像放在根目录。

| QEMU virt 平台 | 仅编译 | 编译并启动 | 默认磁盘 |
| --- | --- | --- | --- |
| RISC-V 64 | `make linux-rv` | `make run-linux-rv` | `sdcard-rv.img` |
| LoongArch64 | `make linux-la` | `make run-linux-la` | `sdcard-la.img` |

默认使用 2 核、2 GiB 内存，未连接虚拟网卡。可用 `make run-linux-rv LINUX_SMP=1 LINUX_MEM=2G LINUX_JOBS=8` 调整核数、内存和编译并行度。磁盘路径由 `RV_IMAGE`、`LA_IMAGE` 指定。LoongArch 通过 `LA_EFI` 指定的 EDK II 固件加载 EFI 内核。

构建使用 [virt.config](../configs/linux/virt.config) 和 Linux 的 `alldefconfig`，输出到 `build/linux/{rv,la}/`。持久配置请修改配置片段，生成的 `.config` 会在下次构建时刷新。LoongArch 使用默认的 16 KiB 页，比较内存性能时应记录页大小。

[启动脚本](../scripts/linux-initramfs.sh) 从无分区 ext4 镜像提取静态 `/musl/busybox`，用内核构建出的 `gen_init_cpio` 生成 initramfs。[init](../configs/linux/init) 挂载 `/dev/vda`，准备动态链接器路径并切换根文件系统。进入 `/musl` 后可执行 `./lua date.lua`、`/glibc/netperf -V`，输入 `exit` 关机。QEMU 使用临时快照，关机后磁盘写入全部丢弃。

### 从上电到第一个任务

1. [rust_main](../os/src/main.rs) 进入 [boot::start](../os/src/boot.rs)。主核通过原子操作选出，清 BSS，初始化日志和 MM。LoongArch 还会先执行平台内存初始化。
2. 各核初始化异常入口。主核初始化设备，调用 [fs::set_up_env_final](../os/src/fs/rootfs/mod.rs)、`mount_procfs`，再调用 `process::init::start_tasks`。
3. 首先注册 PID 1，再注册定时器线程。仅当 `INIT` 非 `default` 时，另注册网络轮询、控制台输入和缓存写回三个[工作线程](../os/src/process/task/worker.rs)。调试“交互环境正常，默认入口卡住”时，检查功能是否依赖某个后台线程推进。
4. `virt` 主核通过 [arch::hart](../os/src/arch/hart.rs) 启动从核。各核进入 [run_tasks](../os/src/process/scheduler/processor.rs)，运行队列上线后才可接收绑核任务。

根文件系统选择也会改变测试环境。[rootfs_profile](../os/src/fs/rootfs/mod.rs) 优先检查 `/usr/bin/bash` 与 `/usr/lib/loongarch64-linux-gnu`，再检查 `/musl/busybox` 与 `/musl/lib`。前者选择 Debian 布局，后者选择初赛兼容布局。未知布局只设置公共环境。尤其要注意，当前 Debian 判定含 LoongArch 专用路径，接入新的 RISC-V 镜像时需核对实际分支。

## 模块地图

下图表示主要调用方向。文件映射会同时经过 MM 和 VFS，设备和网络也会反向唤醒任务。

```mermaid
flowchart TD
    Boot["boot · 初始化"] --> Arch["arch · 异常、时钟、TLB、IPI"]
    Boot --> Proc["process · 任务与调度"]
    Arch -->|用户请求| ABI["syscall · 参数与返回值"]
    Arch -->|缺页与返回用户态| Trap["process::user_trap"]
    Trap --> MM["mm · 地址空间与页帧"]
    Trap --> Proc
    ABI --> Proc
    ABI --> FS["fs · File、目录与 inode"]
    ABI --> MM
    ABI --> IPC["ipc · 命名空间与共享对象"]
    IPC -->|共享内存挂接| MM
    Proc -->|派生和替换映像| MM
    Proc -->|持有文件表| FS
    MM -->|FileMapping| FS
    FS --> Ext["ext4fs / tmpfs / procfs"]
    FS -->|套接字实现 File| Net["net · TCP、UDP、Unix"]
    Ext -->|磁盘页| Cache["drivers::block::cache"]
    Cache --> Device["drivers · 块设备与网卡"]
    Net --> Device
    Net -->|就绪唤醒| Proc
```

### 按开发任务选择入口

| 要做的改动 | 先读或调用 | 状态归属与边界 |
| --- | --- | --- |
| 增加进程属性 | [TaskStructInner](../os/src/process/task/tcb.rs)、[access](../os/src/process/task/access.rs) | 先决定按线程、线程组还是共享资源保存，再定义 clone、exec、exit 行为 |
| 修改调度或绑核 | [TaskSched](../os/src/process/task/sched.rs)、[runqueue](../os/src/process/scheduler/runqueue.rs) | 前者管理任务状态和记账，后者管理选核、入队和跨核唤醒 |
| 新增可阻塞对象 | [WaitQueue](../os/src/sync/wait_queue.rs)、[scheduler::wait](../os/src/process/scheduler/wait.rs) | 对象维护就绪条件，调度器负责保存上下文和恢复执行 |
| 增加信号或超时 | [signal](../os/src/process/signal/mod.rs)、[timer](../os/src/timer/mod.rs)、[nanosleep](../os/src/process/scheduler/nanosleep.rs) | 区分信号目标、时钟来源和等待队列的清理者 |
| 调整映射、缺页或 COW | [MemorySet](../os/src/mm/memory_set.rs)、[mapping](../os/src/mm/memory_set/mapping.rs)、[fault](../os/src/mm/memory_set/fault.rs) | MM 管理区域、页表、TLB 刷新和页帧回收顺序 |
| 新增文件类型、管道或设备 | [File](../os/src/fs/file.rs)、[VfsInode](../os/src/fs/vfs/mod.rs)、[devfs](../os/src/fs/devfs.rs) | 先判断需要可打开对象、路径可见节点，还是两者都需要 |
| 修改目录、链接或重命名 | [path](../os/src/fs/path.rs)、[namespace](../os/src/fs/namespace.rs)、[Dentry](../os/src/fs/file_tree.rs) | 路径遍历、命名空间变更、目录项缓存分开维护 |
| 增加进程观测信息 | [procfs](../os/src/fs/procfs/mod.rs)、[映射查询](../os/src/mm/memory_set/query.rs) | 拿快照后格式化，避免持有任务锁或区域锁生成文本 |
| 修复磁盘一致性 | [ext4 适配层](../os/src/ext4fs/vfs.rs)、[页缓存](../os/src/drivers/block/cache.rs)、[BlockDevice](../os/src/drivers/block/block_dev.rs) | 先区分文件逻辑页、设备物理块和实际 I/O 错误 |
| 扩展网络协议 | [socket](../os/src/net/socket/mod.rs)、[net_poll](../os/src/net/mod.rs)、[EthernetDevice](../os/src/drivers/net.rs) | 套接字负责用户可见语义，协议栈处理报文，网卡收发帧 |
| 增加 System V IPC 对象 | [IPCNamespace](../os/src/ipc/namespace.rs)、[MappingLease](../os/src/mm/mod.rs) | 命名空间管理 ID，引用和映射决定对象何时释放 |
| 接入新板卡 | [arch](../os/src/arch/mod.rs)、[drivers](../os/src/drivers/mod.rs)、[启动内存](../os/src/mm/boot_memory.rs) | 将寄存器、地址窗口、中断与硬件差异留在架构和设备层 |

例如给管道补充挂断通知，主体在 `fs/pipe.rs`，还要检查 poll 订阅与唤醒。逐个修改 `read`、`ppoll`、`epoll` 容易让三条路径给出不同答案。

### 给模块增加一个接口

1. 先找拥有该状态的类型。把操作放在该类型或所属模块内，尽量让调用者只传入完成操作所需的数据。例如向 procfs 提供映射快照，区域树和读写锁继续由 MM 持有。
2. 按调用范围选择可见性。同一实现文件用私有函数，模块内部协作用 `pub(super)` 或 `pub(in crate::process)` 等限定，跨模块使用 `pub(crate)`。若调用者需要了解内部文件布局才能导入接口，可参照 [mm/mod.rs](../os/src/mm/mod.rs) 统一重导出。
3. 写清输入单位、返回值、所有权、是否阻塞，以及出错后哪些状态已改变。可失败操作优先返回 `Result<T, crate::errno::Errno>`。[Errno::as_isize](../os/src/errno.rs) 将枚举转成负数，已有接口若直接返回带符号错误码，不要再次取负。多段 I/O 的部分成功处理参照 [partial_io](../os/src/syscall/fs/mod.rs)。
4. 需要向用户态开放时，再在 [syscall](../os/src/syscall/mod.rs) 对应子目录增加参数适配、用户内存访问和错误转换。把内核内部行为放在共享实现中，便于不同入口复用和独立测试。

## 任务与并发

### 取得对象后尽早释放外层锁

[TaskStruct](../os/src/process/task/tcb.rs) 代表一个可调度线程。`gettid()` 返回线程 ID，`getpid()` 返回线程组 ID。内部字段 `pid` 存的是 TID，跨模块按方法语义取值。[进程注册表](../os/src/process/registry.rs) 的 `tid2task` 精确查线程，`get_process` 可在组长退出后找到同组任务。`list_pids` 返回去重后的进程号。

| 接口 | 返回内容 | 使用约束 |
| --- | --- | --- |
| `current_task()` | `Option<Arc<TaskStruct>>` | 启动和空闲阶段可能没有当前任务 |
| `task.mm()`、`try_current_user_mm()` | `Option<Arc<MemorySet>>` | 内核线程可能没有用户地址空间。明确处于用户请求路径时可用 `current_user_mm()` |
| `task.files()`、`task.fs()` | 文件表、文件系统上下文的独立共享句柄 | 前者管理 fd，后者管理工作目录、根目录与 umask |
| `task.cred()`、`task.signal()`、`task.signal_hand()` | 凭据、线程组信号状态、信号处理方式 | 共享策略各自独立。权限判断按操作选择身份，再调用 [PermStat::permissions_for](../os/src/auth/mod.rs) |
| `task.snapshot()` | `TaskSnapshot` | 用于观测。分开读取的凭据和映射可能来自不同时刻 |

[资源访问器](../os/src/process/task/access.rs) 在任务锁内复制句柄。拿到的 `Arc` 延长对象寿命，后续并发修改仍由对象自己的锁保护。例如需要对一个 fd 做 I/O 时，可以采用以下结构。片段用于返回 `Result<_, Errno>` 的内核函数。

```rust
let files = task.files();
let (file, status) = {
    let table = files.exclusive_access();
    let entry = table.fds.get(fd).ok_or(Errno::EBADF)?;
    let file = entry.file.clone().ok_or(Errno::EBADF)?;
    (file, entry.status())
};
// 文件表锁已释放。后续可以固定用户页、访问设备或等待数据。
```

同一 fd 可能在另一个线程中被关闭和复用。一次操作继续使用已取得的 `file`。若要修改表项本身，则需在表锁保护下确认目标。[close](../os/src/syscall/fs/close.rs) 在锁内摘除表项，在锁外释放文件引用，因为最后一次释放可能触发对端唤醒。

### 新增状态时决定生命周期

| 改动对象 | 派生任务时 | 替换映像与退出时 |
| --- | --- | --- |
| 地址空间 | `CLONE_VM` 共享，其他情况走 [from_existed_user](../os/src/mm/memory_set/fork.rs) | [install_exec_image](../os/src/process/task/exec/install.rs) 安装新地址空间。旧地址仍应交给旧 MM 处理 |
| 文件表和目录 | `CLONE_FILES` 与 `CLONE_FS` 分别控制。复制表后，打开文件对象仍可共享 | exec 处理 `CLOEXEC`。检查持有的是独立表还是共享表 |
| 信号 | `CLONE_SIGHAND` 控制处理表，`CLONE_THREAD` 共享线程组信号状态。子线程有独立待处理集合 | 参照 exec 的处理表重建、掩码和备用栈处理。组级退出只发布一次 |
| 用户登记的线程指针 | 对照 `clear_child_tid`、`robust_list`，避免直接继承父线程地址 | 退出先处理 [robust futex](../os/src/process/futex/robust.rs)，再清 TID 并唤醒。成功 exec 也要清理旧登记 |

新增字段至少检查 [PID 1 构造](../os/src/process/init.rs)、[内核线程构造](../os/src/process/task/worker.rs)、[clone](../os/src/process/task/clone.rs)、[exec 安装](../os/src/process/task/exec/install.rs) 和 [exit](../os/src/process/task/exit.rs)。若需要对外展示，再扩展快照。详见[进程接口](process-interfaces.md)。

### 等待和唤醒必须成对设计

[MPSafeCell](../os/src/sync/mp.rs) 的 `exclusive_access()` 返回自旋锁守卫。不要带着对象锁调用可能重新取得它的等待闭包。参考 [Pipe::read](../os/src/fs/pipe.rs) 和 [block_current_and_run_next_if](../os/src/process/scheduler/wait.rs)。

1. 在对象锁内检查数据、关闭状态和可完成的字节数。若无法完成，释放对象锁，再处理非阻塞和信号分支。
2. 进入条件等待接口。调度器先锁等待队列，再执行闭包复查条件。若条件已改变，返回 `false`，调用者重新尝试。
3. 仍需等待时，调度器标记 `BlockSaving`，入队，释放队列锁，再切换。生产者发布数据后先放开对象锁，再唤醒，避免形成相反的锁顺序。
4. 恢复执行后重新检查数据。信号、超时、对端退出都可能让线程恢复。为每条路径安排等待项清理，避免残留队列引用。

```mermaid
stateDiagram-v2
    Ready --> Running: 运行队列选中
    Running --> Ready: 主动让出
    Running --> BlockSaving: 条件仍成立，准备切换
    BlockSaving --> Blocked: 保存完成，期间没有唤醒
    BlockSaving --> Ready: 保存期间已收到唤醒，由原 CPU 重新入队
    Blocked --> Ready: 唤醒方负责入队
```

图只画阻塞相关状态。[request_wake](../os/src/process/task/sched.rs) 遇到 `BlockSaving` 会设置 `wake_pending`，返回 `false` 也可能表示唤醒已记录。此时强行入队会让两个 CPU 争用同一上下文。调度问题优先记录 TID、CPU、任务状态、`on_rq`、`on_cpu`、`wake_pending`，并核对 [online_cpu_mask](../os/src/process/scheduler/runqueue.rs)。

### 信号、时钟与 IPC

- 当前线程的信号走 [current_add_signal](../os/src/process/signal/delivery.rs)，面向进程的投递走 [send_process_signal](../os/src/process/signal/group.rs)。[prepare_return](../os/src/process/user_trap.rs) 在返回用户态前处理待决信号和终止请求。阻塞操作需决定返回已完成字节数、`EINTR` 或内部重启标记 `ERESTART`。
- [monotonic_now_ns](../os/src/timer/clock.rs) 适合计算相对等待的截止时间。日历时间使用 `current_realtime_ns`，指定时钟使用 `clock_now_ns`。向 [sleep_current_until](../os/src/process/scheduler/nanosleep.rs) 传单调时钟的绝对纳秒值。注意架构计时器也提供微秒接口。
- 通过 `current_ipc_namespace()` 取得命名空间，用 `message_queue(id)` 或 `segment(id)` 取得对象。共享内存的同一次挂接拆成多个区域时共用挂接凭据，fork 时由 `MappingLease::fork` 建立子进程的挂接。测试要覆盖部分解除映射后其余片段仍能访问。

## 地址空间

先选对象。管理一个进程的虚拟地址用 `MemorySet`，持有普通物理页用 `FrameTracker`，处理用户提供的缓冲区用 `UserBuffer`，设备连续内存用 `DmaBuffer`。四者的有效期不同。

### 用户内存访问

[mm::user_access](../os/src/mm/user_access.rs) 接收显式的 `&MemorySet`。访问其他任务或准备中的新映像时，传入目标地址空间。例如 [exec 栈构造](../os/src/process/task/exec/stack.rs) 向尚未安装的新 MM 写入 argv、envp 和辅助向量。

| 需求 | 接口 | 返回与约束 |
| --- | --- | --- |
| 取一个用户值 | `read_user(mm, ptr)` | `Result<T, Errno>`，要求 `T: FromBytes` |
| 写回一个值 | `write_user(mm, ptr, value)` | `Result<(), Errno>`，要求 `T: IntoBytes + Immutable` |
| 有长度上限的 NUL 字符串 | `read_user_string(mm, ptr, max_len)` | 区分 `Invalid` 和 `TooLong`。路径转换为 `EFAULT` / `ENAMETOOLONG`，exec 参数过长为 `E2BIG` |
| 内核从用户缓冲区取数据 | `pin_user_readable(mm, ptr, len)` | 例如写文件。允许只读字符串所在的页 |
| 内核向用户缓冲区填数据 | `pin_user_writable(mm, ptr, len)` | 例如读文件。按写权限处理懒分配和写时复制 |

固定成功后用 [UserBuffer](../os/src/mm/user_buffer.rs) 的 `segments()`、`segments_mut()` 逐段访问。虚拟地址连续不保证物理页连续。普通用户页由缓冲区持有页帧引用，跨页时不能只取第一段，也不能让派生指针活得比缓冲区久。固定页帧不阻止其他线程改写用户数据，决定长度、偏移或权限的字段宜先复制到内核再校验使用。

### 映射、缺页与释放

修改 MM 内部时，先区分三类问题。[VmLayout](../os/src/mm/memory_set/layout.rs) 记录地址范围与堆边界，[VersionedArea](../os/src/mm/memory_set/area.rs) 保护单个区域的权限、后端与驻留页引用，[PageTable](../os/src/mm/page_table.rs) 记录硬件可用的翻译。已登记区域可以还没有有效页表项。区域写入期间版本号为奇数，写守卫释放时恢复偶数，新增变更应保留这一约定。

| 开发目标 | 接口和实现 | 需要维持的性质 |
| --- | --- | --- |
| 增减区域 | [MemorySet::mmap / munmap / mprotect / mremap / brk](../os/src/mm/memory_set/mapping.rs) | 选址和插入受布局写锁保护。拆分区域时保留文件偏移、共享关系和挂接信息 |
| 处理首次访问 | [resolve_user_fault(addr, access)](../os/src/mm/memory_set/fault.rs) | `Resolved` 可继续执行。未处理的缺页转给 [user_trap::page_fault](../os/src/process/user_trap.rs) 检查用户缺页处理器，最后可能投递信号 |
| 查询映射 | [mappings / page_residency](../os/src/mm/memory_set/query.rs) | 前者返回范围与权限快照。后者查询已校验的页对齐范围，未驻留返回 0，未映射空洞返回 `ENOMEM`，查询不补页 |
| 复制地址空间 | [from_existed_user](../os/src/mm/memory_set/fork.rs) | 区分共享页和私有写时复制页。联查父子修改隔离、共享可见性、父进程先退出三种情况 |
| 持有物理页 | [frame_alloc(page_size)](../os/src/mm/frame_allocator.rs) | 返回 `Option<FrameTracker>`，别名为 `Arc<Frame>`。最后一个引用释放后页帧才可回收 |
| 容量与设备预留区 | [memory_stats / dma_region](../os/src/mm/mod.rs) | 总量和空闲量单位为字节。DMA 物理区间为左闭右开 |

**重点检查撤销映射后的先后顺序。** 以固定地址覆盖旧区域为例，[map_region](../os/src/mm/memory_set/mapping.rs) 暂存旧页帧，更新布局后降级锁，刷新目标 CPU 的旧翻译，之后才释放旧页帧。若新功能在刷新前就让分配器复用旧页，多核下另一个 CPU 可能仍按旧翻译访问它。

两种架构的切换点不同。RISC-V 看 [switch_mm](../os/src/arch/riscv/mm/tlb.rs) 和 `replace_current_mm`。LoongArch 看 [enter_user_mm / leave_user_mm / retire_mm](../os/src/arch/la/mm/tlb.rs)，页修改异常还会走 `FaultAccess::Modified`。公共逻辑新增缺页类型时，同时检查两种架构如何解码以及 MM 如何处理。更多入口见[内存接口](mm-interfaces.md)。

## 文件与存储

### 状态应该放在哪一层

以同一路径打开两次，再对第一次打开的 fd 调用 `dup` 为例。两次打开通常各有自己的偏移，复制得到的 fd 与原 fd 共用偏移。三者可以指向同一个 inode。

```text
FileDescriptorTable
  fd 3 ─┐
        ├── Arc<OSInode A>  offset = 64 ─┐
  fd 5 ─┘                                ├── Dentry ── Arc<dyn VfsInode>
  fd 4 ──── Arc<OSInode B>  offset = 0  ─┘                  ▲
  文件映射 ─────────────────────────────── FileMapping ─────┘
```

| 层次 | 放在这里的状态 | 接口约定 |
| --- | --- | --- |
| [FileDescriptor](../os/src/process/task/files.rs) | 单个 fd 的 `CLOEXEC`，对打开对象和共享状态的引用 | `alloc_fd` 预留槽位，`set_fd` 安装，失败路径用 `clear_fd` 回收。当前上限取 NOFILE 软限制与 1024 的较小值 |
| [File](../os/src/fs/file.rs) | 一个打开对象的行为。管道、终端和套接字也实现此 trait | `readable/writable` 表示打开能力，`poll` 表示当前就绪状态。默认定位操作报 `ESPIPE`，默认 ioctl 报 `ENOTTY` |
| [OSInode](../os/src/fs/inode.rs) | 普通文件打开方式、顺序 I/O 偏移和目录项引用 | `read/write` 按实际传输量更新偏移，`read_at/write_at` 使用指定偏移。部分成功时优先返回已完成字节数 |
| [Dentry](../os/src/fs/file_tree.rs) | 名称、父子关系、正负缓存、挂载覆盖项 | 查找走 `find_tree` 或 `walk`，目录变更放在 [namespace](../os/src/fs/namespace.rs) 中。创建后要让原来的负缓存失效 |
| [VfsInode](../os/src/fs/vfs/mod.rs) | 多次打开共享的对象内容 | 按显式偏移读写内核切片，支持截断的后端实现 `truncate`。附加能力分为元数据、目录、文件页三个 trait |
| [FileMapping](../os/src/fs/mapping.rs) | 映射持有的 inode 与允许写入的权限上限 | `from_file` 可因对象没有目录项或目标为目录返回 `ENODEV`。关闭原 fd 不影响已有映射的后续缺页 |

**选择扩展点。** 只需要 fd 的流式对象参照 [Pipe](../os/src/fs/pipe.rs)。需要通过路径访问的节点参照 [tmpfs](../os/src/fs/tmpfs/mod.rs) 或 [devfs](../os/src/fs/devfs.rs)。元数据归 [InodeMetadata](../os/src/fs/vfs/metadata.rs)，目录查找与枚举归 [InodeDirectory](../os/src/fs/vfs/directory.rs)，共享映射归 [InodePages](../os/src/fs/vfs/pages.rs)。普通文件权限由 `get_stat().permissions()` 派生。

### 例一 · 给 procfs 增加一个进程只读节点

以新增展示进程内存统计的节点为例，现有 [ProcMapsInode](../os/src/fs/procfs/maps.rs) 可作为最小参照。

1. 在 MM 增加只读查询或复用已有快照。约定统计的是映射字节数还是驻留页数，不能将整段惰性映射计作物理占用。
2. 节点保存 PID 和 inode 号。读时按 PID 重新查任务，再取得 `task.mm()`。定义任务退出或缺少 MM 时的行为，避免为一个已打开的观察文件长期持有整个任务。
3. 在 [ProcPidDirInode](../os/src/fs/procfs/process.rs) 同时更新 `find` 和 `getdents`。只改第一处会出现按路径可读、目录枚举不可见的现象。
4. 在锁外格式化快照，使用 [read_slice](../os/src/fs/procfs/mod.rs) 按 offset 与输出切片长度返回内容。验证小缓冲分次读、EOF、并发退出、直接打开和目录枚举。将断言放入 `virtual_fs_regression`。

### 从文件页到磁盘块

[ext4fs::vfs](../os/src/ext4fs/vfs.rs) 把 inode 访问转换为文件系统操作。[PageCacheManager](../os/src/drivers/block/cache.rs) 维护设备块索引和文件逻辑页索引。排查“普通读和映射读内容不同”时，记录设备、inode 号、文件逻辑页号和实际块号，核对两个入口是否取得同一个缓存页。

- `get_file_page` 做只读查找，稀疏空洞可返回 `Ok(None)`。`get_shared_page` 允许为可写共享映射分配块。读取出错时保留错误，避免被解释为全零页。
- [BlockDevice](../os/src/drivers/block/block_dev.rs) 的 `raw_read_block/raw_write_block` 返回 `Result<(), Errno>`。上层的 `read_block/write_block` 经过缓存。排查写入丢失时分别确认缓存修改、写回和底层设备结果。
- `PageCache::sync` 写回失败后回到 Dirty，成功才清脏。新增缓存回收策略要保留重试能力。部分 ext4 元数据访问仍没有完整错误返回通路，不能假设底层错误一定传到调用者。

## 网络与设备

| 任务 | 入口 | 实现要点 |
| --- | --- | --- |
| 接入网卡 | [EthernetDevice](../os/src/drivers/net.rs)、[SmoltcpDevice](../os/src/net/mod.rs) | 驱动提供 MAC、收发能力和帧 I/O。适配器将帧交给 smoltcp |
| 修改 TCP、UDP 或本地通信 | [stream](../os/src/net/socket/stream.rs)、[datagram](../os/src/net/socket/datagram.rs)、[unix](../os/src/net/socket/unix.rs) | 同时检查收发、非阻塞、超时、poll 就绪、最后一个引用释放。Unix 套接字走本地对象路径 |
| 推进网络与唤醒 | [net_poll](../os/src/net/mod.rs) | 轮询回环和以太网接口，再检查套接字就绪状态。当前单次轮询预算为 32 轮。调用前先释放 `SOCKET_SET` 守卫，避免再次获取同一把锁 |
| 增加 DMA 缓冲 | [DmaMemManager](../os/src/drivers/dma.rs) | 分配单位是页。设备使用物理地址，CPU 从 `cached_ptr/uncached_ptr` 选择平台要求的窗口。设备停止访问后再按原地址和页数回收 |
| 增加板级差异 | [RISC-V](../os/src/arch/riscv/mod.rs)、[LoongArch](../os/src/arch/la/mod.rs)、[架构转发](../os/src/arch/mod.rs) | 先核对链接地址、RAM、DMA、设备枚举和中断入口。上层通过公共接口调用，板级实现负责寄存器细节 |

**例二 · 单流 UDP 正常，多流超时。** 从 [UdpSocket::connect](../os/src/net/socket/datagram.rs) 检查绑定与 peer，再读仓库内 smoltcp 的 [UDP 接收条件](../os/vendor/smoltcp/src/socket/udp.rs) 和 [process_udp](../os/vendor/smoltcp/src/iface/interface/mod.rs)。同一端口可能有多个套接字，分发时优先命中指定对端的连接，其次使用未连接的接收者。若数据已进入正确套接字而读取仍阻塞，再检查 `net_poll` 和接收等待队列。用 iperf 的单流、并行、反向三组对照验证。

## 跨模块实例

下面三条路径适合第一次走读源码。每条都从用户可见现象出发，主要看对象在模块之间怎样传递。

### 读空管道为什么会睡眠

[read](../os/src/syscall/fs/read.rs) 从文件表取得打开对象和状态，放开表锁，固定可写用户缓冲区，然后调用 `File::read`。普通文件走 `OSInode`，管道走 `Pipe`。对非零长度的管道读取，结果由下表决定。

| 管道状态 | 当前读操作 | 需要检查的另一端 |
| --- | --- | --- |
| 有数据 | 最多取请求长度，返回实际字节数 | 释放空间后通知写者和写就绪订阅者 |
| 无数据，所有写端已关闭 | 返回 0，表示 EOF | 检查 fork、dup 后有没有额外写端引用 |
| 无数据，仍有写端，非阻塞 | 返回 `EAGAIN` | 检查文件状态标志的共享方式 |
| 无数据，仍有写端，阻塞 | 处理待决信号后按条件入队，唤醒后重查 | 写入和最后一个写端的 `Drop` 都应发出通知 |

若 `read` 能醒而 `ppoll` 一直睡，优先检查独立的 poll 等待队列。[block_on_poll_queues](../os/src/syscall/poll/mod.rs) 注册后会再次执行就绪检查，覆盖首次查询到注册完成之间的窗口。新文件对象应一起实现 `poll`、`poll_wait_queues` 和状态变化后的通知。

### 关闭 fd 后为什么仍能访问文件映射

1. [openat](../os/src/syscall/fs/openat.rs) 通过 [path_base](../os/src/syscall/fs/path.rs) 选择起始目录，`open_file` 取得目录项并包装为打开对象，文件表分配 fd。
2. [mmap](../os/src/syscall/mm/mmap.rs) 检查文件和权限，把 `FileMapping` 交给 MM。`map_region` 先登记范围和文件页偏移，首次访问时再补页。
3. `close` 移除 fd。触发缺页后，[resolve_user_fault](../os/src/mm/memory_set/fault.rs) 使用映射持有的后端取得文件页，无需回查已经关闭的 fd。
4. 验证时刻意先关闭 fd，再首次读页。随后复用同一 fd 号打开另一个文件，原映射应继续指向原 inode。共享写入可见性与私有写入隔离要分别测。

### 创建子进程后谁负责回收

[clone](../os/src/syscall/process/clone.rs) 先把两种架构不同的 TLS 与子 TID 参数顺序统一，交给 `TaskStruct::do_clone`。子任务准备好上下文和必要的用户写回后才由 `add_task` 注册入队。[exec](../os/src/process/task/exec/mod.rs) 解析脚本或 ELF，构造新栈并安装映像。成功后沿原任务返回用户态，执行新入口。

最后一个线程退出时，[exit](../os/src/process/task/exit.rs) 发布线程组退出结果并通知父进程。[wait4](../os/src/syscall/process/wait4.rs) 与 [waitid](../os/src/syscall/process/waitid.rs) 共用 [wait_child](../os/src/process/child_wait.rs)。消费式等待先占用结果，锁外写回用户空间，成功才移除子进程引用。写回失败会恢复可等待状态。可用“第一次传无效地址，第二次传有效地址”验证退出结果没有被提前消费。

## 按故障现象定位

先记录最后一个成功的阶段和第一个异常。尽量一次只改变架构、核数、libc 或入口中的一项。下表中的现象用于选择第一处观测点，仍需用日志或最小用例验证原因。

| 现象 | 第一处观测点 | 下一步 |
| --- | --- | --- |
| 没到用户态 | `rust_main`、`boot::start`、`start_tasks`、`run_tasks` | 核对主核、内存区间、设备枚举、根目录和 PID 1 是否入队。能列目录只说明根文件系统可读 |
| 文件存在，启动报 `ENOENT`、`EACCES` 或 `ENOEXEC` | [脚本解析](../os/src/process/task/exec/script.rs)、[ELF 加载](../os/src/mm/memory_set/elf.rs) | 分别核对脚本路径、执行位、首行解释器、ELF 架构和动态加载器。当前安装路径可能把加载失败汇总为 `ENOEXEC` |
| 用户缺页反复出现在同一 PC | 两个架构的 [RV](../os/src/arch/riscv/trap/mod.rs) / [LA](../os/src/arch/la/trap/mod.rs) 异常解码、`resolve_user_fault` | 记录 PID、TID、PC、故障地址、访问类型，用 `debug_dump_areas` 查范围与权限。首次补页、COW 和越界应分开判断 |
| 单核通过，多核偶发挂起 | [finish_slice](../os/src/process/task/sched.rs)、`request_wake`、`select_task_rq` | 对齐同一 TID 在两个 CPU 上的事件顺序，查条件复检、队列归属、亲和性和在线 CPU 掩码 |
| 线程退出后 join 或互斥锁等待超时 | [退出清理](../os/src/process/task/exit.rs)、[futex 队列](../os/src/process/futex.rs) | 区分 TID 清零与 robust 锁持有者死亡。比较等待、唤醒两端生成的 `FutexKey`，核对私有与共享映射 |
| 父进程一直等不到退出 | [unregister](../os/src/process/registry.rs)、`wait_child` | 检查是否仍有组内线程、目标 PID 或进程组是否匹配、写回失败后结果是否已释放占用 |
| 同一用例在 sh 正常，默认入口失败 | [PID 1](../user/src/bin/initproc.rs)、`rootfs_profile`、`start_tasks` | 先对比脚本、解释器、当前目录、后台工作线程和内存配置，再查业务逻辑 |

### 记录一次可复现的故障

在根目录用 `make test-rv INIT=sh RV_SMP=2 LOG=INFO` 观察交互环境。[日志级别](../os/src/logging.rs) 在构建时选择，套件目标固定使用 `LOG=OFF`。性能复测前撤掉热路径的临时打印，直接调用 `println!` 不受日志级别过滤。

需要停在启动阶段时，可以在两个终端分别运行 `make debug-rv INIT=sh RV_SMP=2 RV_MEM=2G` 和 `make gdb-rv`。前者用 `-S` 等待 GDB，连接后可执行 `break rust_main`、`continue`。**当前 `debug-la` 直接使用 `sdcard-la.img`，没有 `-snapshot`**。需要保护原始镜像时使用带快照的 `test-la` 或套件目标。若要用 LoongArch GDB，先给实际 QEMU 命令补上快照选项或指定磁盘副本。

## 赛前回归

在仓库根目录使用 [指定工具链](../rust-toolchain.toml) 和未压缩 raw 镜像。当前 `test-*`、`regression-*` 与 `suites-*` 的 QEMU 路径使用快照。每次对比记录 commit、镜像、架构、libc、INIT、核数、内存、日志等级和超时。

```sh
# 基础检查，两种架构都要能跑到 MM_CLONE_REGRESSION pass
make regression-rv
make regression-la

# 确认当前镜像实际提供的脚本
make list-suites-rv
make list-suites-la

# 示例，针对文件与网络改动分别复现
make suites-rv SUITES=basic,busybox SUITE_LIBC=musl SUITE_SMP=2
make suites-la SUITES=iperf,netperf SUITE_LIBC=glibc SUITE_SMP=2
```

给 [initproc_mmtest.rs](../user/src/bin/initproc_mmtest.rs) 增加回归时，把测试函数接入 `main`，失败时打印关键参数和实际值并提前返回。成功标记 `MM_CLONE_REGRESSION pass` 必须在所有检查之后打印，宿主收到它就会结束 QEMU。当前运行器还会核对 `BLOCK_CACHE`、`SOCKET` 和 `IPC` 的通过标记。仅新增一个打印失败信息但仍允许主流程继续的函数，可能造成误报。

| 改动 | [内置回归](../user/src/bin/initproc_mmtest.rs) 中先看 | 随后做的对照 |
| --- | --- | --- |
| 地址空间、用户缓冲区 | `user_access_regression`、`mapping_query_regression`、`mremap_zero_copy_regression` | 跨页、只读页、未映射空洞、单核与多核。当前 `memfd_frame_regression` 只在 RISC-V 运行 |
| 文件、缓存、目录 | `path_regression`、`inode_io_regression`、`virtual_fs_regression`、启动期 [cache::regression](../os/src/drivers/block/cache.rs) | tmpfs 与 ext4、关闭重开、写回失败后重试、Basic 和 IOzone |
| 进程、信号、等待 | `child_wait_regression`、`robust_regression`、`limit_regression` | 父子退出顺序、信号打断、线程取消、libctest、cyclictest |
| 文件就绪、网络、IPC | `poll_regression`、`socket_regression`、`ipc_regression` | 关闭对端、超时、并行流、iperf 和 netperf |

**判定测试结果时保留原始串口日志。** [运行器](../scripts/image_suites.py) 会写入 `target/image-suites/rv/` 和 `target/image-suites/la/`，同名日志会被下一次运行覆盖。脚本退出码 0 可能掩盖子项错误，查看组起止标记、用例数量、明确失败行和最后一个有输出的阶段。当前镜像的 LTP 脚本对返回 0 的程序也打印 `FAIL LTP CASE`，分析时读取末尾数值并核对用例自身输出。

### 提交前检查

- **入口与产物**　核对当届评测要求、PID 1 调用路径和脚本是否存在。用目标配置重新构建根目录的 `kernel-rv`、`kernel-la`，确认提交运行的是刚构建的文件。当前默认入口没有遍历初赛 12 套脚本。
- **配置差异**　套件默认双核、2 GiB、日志关闭。根目录 `test-rv` 当前固定 16 GiB，`test-la` 固定读取 `sdcard-la.img`。评测条件不同就按实际参数复测，尤其检查单核、低内存和超时。
- **兼容分支**　[脚本执行例外](../os/src/process/task/exec/script.rs)、[Basic 内存挂载](../os/src/fs/namespace.rs) 和 [UnixBench 替代输入](../os/src/fs/rootfs/compat.rs) 都依赖特定镜像。赛前逐项核对比赛规则和新镜像，单独记录兼容结果。内存挂载没有验证 VFAT，替代输入的吞吐量不能作标准成绩。
- **回归证据**　保留修复前失败用例、修复后最小回归和双架构结果。将功能失败、环境缺失、超时、跳过和性能波动分开。详细命令见[测试说明](image-suites.md)，旧镜像数据见[测试记录](image-suites-results.md)。

更深入的实现说明可从[内存接口](mm-interfaces.md)、[进程接口](process-interfaces.md)和[子系统边界](subsystem-boundaries.md)继续阅读。旧文档中的接口数量对应各自的统计基线。
