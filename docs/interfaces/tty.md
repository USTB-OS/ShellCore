# tty · 终端输入与前台进程组

[模块索引](README.md) · [源码入口](../../os/src/tty.rs) · [调用实例](#调用实例)

`tty` 维护一个全局输入缓冲区、终端属性和前台进程组。串口轮询、标准输入读取与 poll 共享同一批字符。输出与回显由 [console](console.md) 完成。

## 接口

| 接口 | 数据与副作用 |
| --- | --- |
| `poll_input()` | 以 try_lock 避免两个轮询者同时消费串口。应用 ICRNL 转换和控制字符处理，将普通字节入队，再唤醒输入等待者 |
| `readable() -> bool` | 缓冲为空时会主动轮询，不取走字符，也不触发普通字符回显 |
| `read_char() -> Option<u8>` | 消费一个字节，按 ECHO 回显。与其他读者竞争后仍可能得到 None |
| `input_wait_queue() -> Arc<MPSafeCell<WaitQueue>>` | 提供给就绪订阅者。注册后需重新检查可读性 |
| `get_termios / set_termios` | 读写全局 `ConsoleTermios` 快照。[ioctl](../../os/src/syscall/fs/ioctl.rs) 负责用户结构转换 |
| `tty_foreground_pgrp / set_tty_foreground_pgrp` | 读取或设置前台 PGID。0 表示尚未设置 |
| `note_stdin_reader()` | 记录最近读标准输入的进程组，作为未设前台组时的回退目标 |

## 使用约束

启用 ISIG 且字符等于 VINTR 时，行规程消费该字节并调用 `interrupt_group`。不要把保存了某个 termios 字段等同于已实现对应行规程行为。默认入口没有单独的控制台工作线程，读取路径仍能主动轮询。

**验证**　交互环境分别测普通字符、回车、Ctrl-C、关闭回显和空队列非阻塞读。多个 poll 查询不应重复回显同一个字节。

## 调用实例

### 在标准输入读取中处理信号与非阻塞模式

读者先登记进程组，再判断待决信号。空读时非阻塞分支返回 `EAGAIN`，阻塞分支在这里主动让出 CPU。见 [`fs/stdio.rs`](../../os/src/fs/stdio.rs#L39-L52)。

```rust
let ch = loop {
    tty::note_stdin_reader();
    // Ctrl-C is process-directed and therefore lives in the shared
    // pending set. Check both shared and thread-local pending signals.
    if crate::process::check_pending_signal() {
        return Err(Errno::EINTR);
    }

    if let Some(ch) = tty::read_char() {
        break ch;
    }
    if nonblock { return Err(Errno::EAGAIN); }
    suspend_current_and_run_next();
};
```

### 在后台轮询串口

非默认入口的控制台工作线程每次轮询后按微秒间隔休眠。见 [`process/task/worker.rs`](../../os/src/process/task/worker.rs#L137-L144)。

```rust
pub fn console_kernel_worker() -> ! {
    const CONSOLE_POLL_INTERVAL_US: usize = 50_000;

    loop {
        crate::tty::poll_input();
        sleep_current_for_us(CONSOLE_POLL_INTERVAL_US);
    }
}
```
