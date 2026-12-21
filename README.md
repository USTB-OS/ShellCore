# ShellCore

![ShellCore logo](docs/ustb-logo.png)

## 内核开发

开发请阅读[内核开发者指南](docs/developer-guide.md)。可以按[开发任务](docs/developer-guide.md#按开发任务选择入口)找到模块接口，按[故障现象](docs/developer-guide.md#按故障现象定位)选择排查路径。提交前核对[启动入口](docs/developer-guide.md#启动与评测)和[双架构回归](docs/developer-guide.md#赛前回归)。

## 项目介绍

项目结构如下：

```
.
├── Makefile                      # 顶层构建入口：make test-rv / test-la / debug-* 等
├── os/                           # 内核主体（RISC-V 与 LoongArch 双架构）
│   ├── src/
│   │   ├── arch/                 # 架构相关代码（riscv/、la/）
│   │   ├── boot.rs               # 主核初始化与从核调度入口
│   │   ├── drivers/              # 设备驱动、块缓存与共享文件页缓存
│   │   ├── ext4fs/               # ext4 文件系统实现
│   │   ├── fs/                   # VFS、文件映射和虚拟文件系统
│   │   ├── mm/                   # 内存管理：地址空间、页表、RCU 等
│   │   ├── process/              # 线程组 / 进程模型与调度器
│   │   ├── sync/                 # 锁、等待队列等同步原语
│   │   ├── ipc/                  # 进程间通信
│   │   ├── net/                  # 网络协议栈
│   │   ├── syscall/              # 系统调用层
│   │   ├── timer/                # 时钟、时间 ABI 和闹钟管理
│   │   ├── tty.rs                # 终端输入、行规程和前台进程组
│   │   ├── auth/                 # 权限与用户身份
│   │   └── ...
│   ├── build.rs
│   └── Cargo.toml
├── user/                         # 用户态程序与初始化程序
│   └── src/bin/                  # initproc 等初始化程序
├── boot/                         # uImage 打包脚本等启动相关内容
├── toolkits/                     # 开发板烧写、测评镜像制作等工具
├── tests/                        # 双架构用户态测试程序与构建工具
│   ├── cases/                    # 功能测试
│   └── benchmarks/               # 性能基准、运行脚本与历史结果
├── docs/                         # 参赛文档、日志与测试结果
├── images/                       # 初赛镜像、下载脚本和版本校验清单
├── kernel-la                     # 构建产物：LoongArch 内核镜像（构建后生成，不入库）
└── ...
```

---

相较于rCore，我们的内核增加了以下特性：

1. 完善的多核并行处理支持，通过锁与原子变量结合各类边界情况约束，保证多核并行的正确性。
2. 具备 COW 语义的 **exec 按需加载与代码段零拷贝**，支持懒分配与完整的 page fault 处理。
3. 地址空间翻译的 **pin 机制**，以及内存管理模型的初步 **RCU 语义**。
4. futex、epoll、ppoll 基于等待队列实现真正阻塞，替代了初赛阶段“睡眠轮询”的过渡语义。
5. **内核工作线程**：将磁盘回写、软件计时器 tick、网络 poll 等周期性工作交由独立的内核工作线程执行，不再占用普通用户进程的 trap 流程。
6. 合并页缓存与块缓存管理，减少磁盘访问的一次拷贝；用更快的**近似 LRU** 替换原有 LRU 算法。
7. 彻底重构 pcb + tcb 的进程线程模型：参考 Linux 的线程模型，删除 pcb 包装，任务通过`线程组`组织为`进程`，跨线程共享的资源以`Arc`管理，并在 clone 时依据 flags 参数决定保留的资源与新旧任务关系。
8. 完整的类 Linux 多队列调度，含 CFS、FIFO 等调度类型，并实现基于“主动任务窃取”和“任务唤醒时优先选择空闲核 + IPI 休眠唤醒”的**负载均衡**模型。
9. 基于核间 IPI 的 **TLB 跨核刷新与按需刷新**。RISC-V 实现用户态共享内核页表：将内核映射至高半地址空间，用户页表除映射用户页外，还通过复制内核高半根页表引用内核页表，以减少 satp 切换及相应的 TLB 刷新开销。
10. 细化各类锁的粒度，实现写者优先（区别于`spin`库的写者不公平策略）的读写锁`RwLock`，并广泛用于页缓存、内存管理结构等读多写少路径，替换原有的`Mutex`。
11. 完成 ext4fs 的多线程并发安全适配与元数据校验码更新。

此外，我们已完成对龙芯和 RISC-V 两款开发板的适配，实现了磁盘与网络驱动，在两款板卡上**成功启动 busybox shell**，并**通过了大部分初赛测例**。特别地，我们研究并解决了龙芯开发板上与 qemu 行为不同的 ALE 问题。

---

在[docs](docs/)下有项目参与[全国大学生计算机系统能力大赛](https://os.educg.net/#/)时期的文档，其中有对项目技术细节/历史优化的详细介绍，这里不再赘述。

## 使用说明

1. 克隆源码
```bash
git clone https://github.com/via-crucis462/_2026os.git
```
2. 用 VS Code 打开仓库，安装 Dev Containers 扩展，按 `Ctrl+Shift+P` 执行 `Dev Containers: Reopen in Container`。已有容器可执行 `Dev Containers: Rebuild Container`。

   首次构建需要联网。Docker BuildKit 按 `rust-toolchain.toml` 安装 Rust 工具链，默认使用 RsProxy。出现 `downloading 10 components` 后，每 15 秒会打印下载缓存目录的大小。这个数字包含之前的缓存，安装时可能下降。单次安装最长 10 分钟，失败后重试一次，再尝试 Rust 官方源。中断后可直接重新构建，保留 BuildKit 缓存即可复用已下载的数据。

   如需查看完整构建日志，在仓库根目录运行 `docker build --progress=plain -f .devcontainer/Dockerfile .`。可通过构建参数 `RUSTUP_DIST_SERVER` 和 `RUSTUP_UPDATE_ROOT` 指定其他镜像。工具链和 `cargo-binutils` 安装完成后，内核和用户程序从 `os/vendor` 离线读取 Cargo 依赖。

3. 将比赛方提供的 `sdcard-rv.img.xz` 和 `sdcard-la.img.xz` 放到 `images/`，或使用已发布的 Release 或镜像源。详见[镜像管理](images/README.md)。

```sh
make download-images
make verify-images
```

通过

```sh
RV_SMP=8 INIT=sh make test-rv
```

和

```sh
LA_SMP=12 INIT=sh make test-la
```

可分别编译 RISC-V 与 LoongArch 版本的用户程序及内核，并通过 QEMU 启动。

在上述参数下，内核会将 `sdcard-*.img` 镜像（仅支持 ext4 单分区镜像）挂载为 `/`，[初始化程序_shell](user/src/bin/initproc_sh.rs) 会优先启动镜像中的 `/bin/bash` 作为终端；找不到时，则回退到镜像中的 `/musl/busybox sh`。需要镜像的正确位置有动态链接器和动态链接库。

---

可以通过如下变量调整编译设置：

```makefile
# rv核心数
RV_SMP ?= 8
# la核心数
LA_SMP ?= 12
# 日志等级：ERROR、WARN、INFO、DEBUG、TRACE、OFF
LOG ?= OFF
# default 启动 cagent 和 buildstorm，sh 启动交互式终端，ltp 运行选定用例
INIT ?= default
```

### 自动回归与镜像脚本

```sh
make regression-rv
make regression-la
make list-suites-rv
make suites-la SUITES=basic,busybox
```

`make suites-rv` 和 `make suites-la` 默认检查旧版 12 套测试。镜像中的脚本可能不同，使用 `SUITES=all` 可运行实际发现的脚本。详见[镜像测试说明](docs/image-suites.md)和[内核子系统边界](docs/subsystem-boundaries.md)。

---

此外，还可以通过以下命令启动调试或连接 gdb（需根据实际情况调整参数）：

```sh
make debug-rv

make debug-la

make gdb-rv

make gdb-la
```

在两个终端中先运行对应架构的 `make debug-*`，再运行 `make gdb-*`。**当前 `debug-la` 没有启用快照**，对原始镜像的写入会保留。调试前请给 QEMU 命令加上 `-snapshot` 或使用单独的磁盘副本。
