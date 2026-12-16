# 内核子系统边界

开发流程见[内核开发者指南](developer-guide.md)。查找各模块的入口、调用约束和源码示例，请打开[内核模块接口手册](interfaces/README.md)。[内存接口](mm-interfaces.md)和[进程接口](process-interfaces.md)提供更详细的实现说明。下表列出跨模块调用时应从哪里进入，以及哪些细节由实现层维护。

| 调用场景 | 入口 | 职责 |
| --- | --- | --- |
| 启动 | [boot](../os/src/boot.rs)、[hart](../os/src/arch/hart.rs) | 主核建立内存、设备和文件系统环境，平台代码启动从核。进程模块先注册 PID 1，再注册工作线程 |
| 用户态异常 | [user_trap](../os/src/process/user_trap.rs) | 架构层解码异常原因，MM 处理映射，未解决的缺页交给 userfaultfd 或信号路径。返回用户态前统一检查信号 |
| 等待与唤醒 | [scheduler/wait](../os/src/process/scheduler/wait.rs) | 持有队列锁复查等待条件并入队。批量唤醒先取走当前队列，再释放锁并调度 |
| System V IPC | [IPCNamespace](../os/src/ipc/namespace.rs) | 命名空间维护 ID 和对象索引，消息队列独立检查权限及阻塞条件。系统调用层处理用户数据和 errno 返回值 |
| 权限检查 | [PermStat](../os/src/auth/mod.rs) | 调用方选择真实或有效身份。权限模块按属主、属组、其他用户的顺序匹配一组位 |
| 网络 | [socket](../os/src/net/socket/mod.rs) | TCP、UDP、Unix 和 Raw 各自实现文件操作。协议层持有 smoltcp 套接字集合锁，Unix 套接字保存过滤器引用 |
| 存储 | [BlockDevice](../os/src/drivers/block/block_dev.rs)、[cache](../os/src/drivers/block/cache.rs) | 驱动执行整块 I/O，缓存按设备和块号定位。文件页索引额外记录 inode 和逻辑块号 |
| ext4 | [ext4fs](../os/src/ext4fs/mod.rs) | 向挂载路径提供根 inode 和 inode 上限。日志、位图分配、extent、目录和截断逻辑在模块内部维护 |
| 时钟 | [timer](../os/src/timer/mod.rs) | 时钟源与时间 ABI 独立。睡眠队列使用单调时间，POSIX 定时器按照创建时选择的时钟计算到期时间 |
| 终端 | [tty](../os/src/tty.rs)、[console](../os/src/console.rs) | TTY 处理行规程、输入队列和前台组选择，进程模块负责投递信号。控制台负责输出 |

## 审核时重点检查

- 共享内存的每次挂接对应一个引用计数对象。区域拆分后各片段共享它，fork 为子进程复制挂接。解除挂接只释放仍属于这次挂接的区域。
- 页缓存写回失败后保留脏标记，回收路径跳过该页。部分 ext4 元数据读取仍使用要求成功的缓存接口，设备错误还无法全部传递给用户进程。
- 权限判断使用调用方选定的 UID 和 GID。普通文件即使由 root 执行，通用权限检查也要求至少一个执行位。[exec](../os/src/process/task/exec/mod.rs) 对竞赛镜像中几个指定的 0644 脚本另有受限例外，见[脚本路径](../os/src/process/task/exec/script.rs)。
- userfaultfd 仍为每个描述符保留一个待处理事件，多个并发缺页需要重试。LoongArch 的非对齐访问模拟留在 [ale.rs](../os/src/arch/la/trap/ale.rs)。

使用[双架构回归和镜像测试](image-suites.md)复查这些改动。镜像脚本的退出码和脚本内部子用例的结果需要分开核对。
