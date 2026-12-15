# 进程管理接口与审核指南

本次以 `e4946ee` 为比较基线，覆盖进程管理 P0 到 P4。建议先看子进程等待和线程组退出，再看调度状态转换，最后检查目录迁移。

## 接口范围

按 Rust 源码中 `impl TaskStruct` 的方法声明统计，包含两种架构的条件编译项，排除其他类型的方法。可见性按声明统计。

| 项目 | 基线 | 本次 |
|---|---:|---:|
| `pub fn` | 11 | 6 |
| `pub(crate) fn` | 2 | 37 |
| `TaskStruct` 对进程模块外公开的字段 | 4 | 0 |
| `process/mod.rs` 行数 | 344 | 31 |
| `syscall/process/mod.rs` 行数 | 1208 | 94 |

`pub` 方法保留 `getpid`、`gettid`、`nofile_limit`、`get_policy_and_priority`、`do_clone` 和 `do_exec`。新增的内核内部方法取代跨模块持有任务锁的代码，方法总数增加。原有 `gettgid` 与 `getpid` 返回相同的线程组 ID，调用统一到 `getpid`。线程 ID 仍用 `gettid`。

[TaskStructInner](../os/src/process/task/tcb.rs) 和获取其可变锁守卫的接口仅在 `process` 内可见。线程上下文和内核栈保留在顶层，其余状态按亲缘关系、调度、资源、信号、生命周期分组，仍使用同一把任务锁。资源本身沿用原有共享和锁机制。

| 调用方 | 入口 | 审核重点 |
|---|---|---|
| fs、IPC、系统调用、异常处理 | [task/access.rs](../os/src/process/task/access.rs) | 在锁内复制资源句柄，取到句柄后释放任务锁。文件表和凭证仍可独立共享 |
| procfs | [procfs/process.rs](../os/src/fs/procfs/process.rs) | 进程状态、父 PID 和内存计数取自任务快照。凭证在释放任务锁后读取，跨资源不保证同一时刻的一致性 |
| 信号、定时器、管道 | [signal/control.rs](../os/src/process/signal/control.rs)、[signal/group.rs](../os/src/process/signal/group.rs) | 区分线程私有和线程组共享的待处理信号，释放任务锁后再唤醒 |
| poll、调度系统调用 | [task/sched.rs](../os/src/process/task/sched.rs) | 策略和优先级在同一临界区校验和更新，保留原有调度算法 |
| futex、线程退出 | [futex.rs](../os/src/process/futex.rs) | 队列映射、等待者位置、超时清理和 TID 清零留在进程层 |

## 优先审核的行为

1. [child_wait.rs](../os/src/process/child_wait.rs) 统一选择、阻塞条件和回收。最后一个线程退出后才发布可等待状态。消费式等待先占用退出结果，释放任务锁后写回用户空间。写回失败恢复可等待状态并唤醒等待者。`WNOWAIT` 只观察，`WNOHANG` 区分没有匹配子进程和匹配子进程尚未退出。ABI 编码分别保留在 [wait4](../os/src/syscall/process/wait4.rs) 和 [waitid](../os/src/syscall/process/waitid.rs)。
2. [exit.rs](../os/src/process/task/exit.rs) 统一普通退出和线程组退出。由 [registry.rs](../os/src/process/registry.rs) 在同一个临界区注销线程并判断是否为最后一个线程。线程组退出码由首次请求确定，最后退出的线程清理进程级定时器并通知父进程。父进程回收时只移除自己持有的子进程引用。
3. [clone.rs](../os/src/process/task/clone.rs) 按标志分别复制或共享地址空间、文件表、工作目录、凭证、信号状态。子任务在 TID 写回成功后才注册和入队。调度实体继承策略并重置运行时统计。
4. [exec](../os/src/process/task/exec/mod.rs) 拆为脚本解析、[用户栈构造](../os/src/process/task/exec/stack.rs) 和[映像安装](../os/src/process/task/exec/install.rs)。准备新映像和参数栈后再终止同组线程，提交前重新检查 SIGKILL。检查 CLOEXEC 和 vfork 完成通知的先后顺序。
5. [调度器](../os/src/process/scheduler/processor.rs) 切出时在任务锁内结算时间片。如果切出前收到唤醒，`BlockSaving` 状态下先记录唤醒 CPU，由切出 CPU 负责重新入队。已经稳定阻塞的任务由唤醒 CPU 入队。删除空置的 stop、idle 队列占位和未使用的队列操作，保留空闲 CPU 负载均衡和 SCHED_IDLE 用户任务。
6. [系统调用入口](../os/src/syscall/mod.rs) 按 fs、mm、poll、time、signal、sched、cred、system 和 process 分发。对比前后源码，179 个 `pub fn sys_*` 声明名称和数量一致。公共错误类型在 [errno.rs](../os/src/errno.rs)，保留 `syscall::errno` 兼容导出。

## 回归入口与范围

- [initproc_mmtest](../user/src/bin/initproc_mmtest.rs) 新增 `CHILD_WAIT_REGRESSION` 和 `SIGNAL_SCHED_REGRESSION`，检查等待写回失败、重试、重复回收、信号消费及调度参数。
- [initproc_ctidtest](../user/src/bin/initproc_ctidtest.rs) 在 RISC-V 上检查 TID 清零与唤醒、写时复制，以及非主线程发起 `exit_group` 后父进程读取退出码。
- 使用工程的 `INIT=mmtest` 和 `INIT=ctidtest` 选择入口。内核嵌入的用户程序需要与测试源码同步编译。

现有等待机制仍按调用线程持有的子进程列表匹配，未扩展为线程组内任意线程都能回收其他线程创建的子进程。未新增停止、继续事件等待或完整的 FUTEX_WAKE_OP 语义。`/proc/<pid>/status` 中的 VmLck 使用现有内存计数，精度取决于映射和解除映射路径对该计数的维护。
