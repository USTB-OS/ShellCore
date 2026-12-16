# process · 任务、资源与调度

[模块索引](README.md) · [源码入口](../../os/src/process/mod.rs) · [调用实例](#调用实例)

用 `Arc<TaskStruct>` 表示一个线程。`gettid()` 取线程 ID，`getpid()` 取线程组 ID。修改线程共享资源时先确认 [clone](../../os/src/process/task/clone.rs) 如何复制或共享该资源。内部状态拆分见[进程接口详解](../process-interfaces.md)。

## 任务查找与资源访问

| 需求 | 接口与约束 |
| --- | --- |
| 当前执行上下文 | [current_task()](../../os/src/process/scheduler/processor.rs) 返回 `Option<Arc<TaskStruct>>`。启动期和内核线程应考虑没有用户地址空间的情况，用 `try_current_user_mm()`。只有确认存在时才用 `current_user_mm()` |
| 查找其他任务 | [tid2task(tid) / get_process(pid)](../../os/src/process/registry.rs) 返回可选任务引用。后者优先找组长，也可返回同组其他线程。`list_pids()` 枚举进程 |
| 取得资源 | [TaskStruct](../../os/src/process/task/access.rs) 的 `mm()` 返回 `Option<Arc<MemorySet>>`。`fs / files / cred / nsproxy / signal / signal_hand` 返回相应共享引用。取引用后再锁资源，执行阻塞 I/O 前释放锁 |
| 查询状态 | `snapshot()` 供 procfs 读取状态和父进程等信息。展示时使用快照，修改状态时通过对应的资源或生命周期接口 |

## 生命周期

- `do_clone(flags, stack, ptid, ctid, tls) -> isize` 使用内核统一参数顺序。`add_task` 负责注册新任务并入队。
- [do_exec(path, args, envs)](../../os/src/process/task/exec/mod.rs) 返回 `isize`。装载解释器、构造栈和安装地址空间见 [install_exec_image](../../os/src/process/task/exec/install.rs)。成功后调用方须重新获取陷阱上下文。
- [退出清理](../../os/src/process/task/exit.rs) 与 [wait_child(target, nohang, nowait, report)](../../os/src/process/child_wait.rs) 配合。后者返回 `Result<usize, Errno>`。`report` 写回失败会撤销回收占用，`nowait` 只报告状态。无匹配子进程返回 `ECHILD`。

## 等待、信号和唤醒

[block_current_and_run_next_if](../../os/src/process/scheduler/wait.rs) 在等待队列锁内复查条件并入队。返回 `false` 表示未阻塞，`true` 表示已经唤醒，恢复后仍需重新检查资源。唤醒方用 `wake_up_one / wake_up_all`。`BlockSaving` 阶段只记录唤醒请求，待原核保存上下文后处理，避免重复入队。

[进程信号](../../os/src/process/signal/group.rs) 通过 `send_process_signal` 投递，`current_add_signal` 面向当前任务。阻塞操作由 `check_pending_signal` 和 `pending_signal_should_restart` 区分中断与重启。另见 [futex](../../os/src/process/futex.rs) 和 [POSIX 定时器](../../os/src/process/timer.rs)。

**验证**　运行 `child_wait_regression`、`robust_regression`、`limit_regression`，在双核上检查退出与等待并发、信号打断和重复唤醒。

## 调用实例

### procfs 读取状态快照

目标退出时允许查找失败。获得快照后再做文本格式化。见 [`fs/procfs/process.rs`](../../os/src/fs/procfs/process.rs#L105-L110)。

```rust
let Some(task) = get_task(self.pid) else {
    return Err(Errno::ESRCH);
};
let snapshot = task.snapshot();
let ppid = snapshot.ppid;
let state = proc_state_char(snapshot.state);
```

### 管道在阻塞前检查信号

已读数据、EOF 和非阻塞分支优先。若没有待处理信号，再按条件阻塞，具体入队过程见 [sync](sync.md#调用实例)。见 [`fs/pipe.rs`](../../os/src/fs/pipe.rs#L264-L271)。

```rust
// 数据和 EOF 优先于并发到达的信号。
if check_pending_signal() {
    return Err(if pending_signal_should_restart() {
        Errno::ERESTART
    } else {
        Errno::EINTR
    });
}
```

### 批量唤醒到期任务

在锁内收集到期任务，释放睡眠队列锁后逐个唤醒。见 [`process/scheduler/nanosleep.rs`](../../os/src/process/scheduler/nanosleep.rs#L127-L135)。

```rust
pub fn wake_expired_sleep_tasks() {
    let tasks = {
        let now_ns = monotonic_now_ns();
        SLEEP_QUEUE.exclusive_access().pop_all_expired(now_ns)
    };
    for task in tasks {
        wake_up_task(task);
    }
}
```

### 报告子进程退出状态

把向用户空间写回的结果交给 `wait_child`。若写回遇到 `EFAULT`，父进程仍可再次等待该子进程。见 [`syscall/process/wait4.rs`](../../os/src/syscall/process/wait4.rs#L13-L31)。

```rust
task.wait_child(target, options & WNOHANG as usize != 0, false, |event| {
    let Some(event) = event else { return Ok(()) };
    if exit_code_ptr.is_null() {
        return Ok(());
    }
    let status = if event.code >= 0 {
        (event.code & 0xff) << 8
    } else {
        let signal = event.code.wrapping_neg();
        (signal & 0x7f)
            | if matches!(signal, 4 | 5 | 6 | 8 | 11 | 24 | 25 | 31) {
                0x80
            } else {
                0
            }
    };
    write_user(&current_user_mm(), exit_code_ptr, status)
})
.map_or_else(|e| e.as_isize(), |pid| pid as isize)
```
