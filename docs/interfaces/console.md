# console · 串口输出与内核日志

[模块索引](README.md) · [源码入口](../../os/src/console.rs) · [调用实例](#调用实例)

控制台把格式化文本发送到架构提供的 `console_putchar`，同时记录内核输出。用户终端回显、内核日志和用户程序标准输出共用串口时，三类内容应保持各自的记录规则。

## 接口

| 接口 | 语义 |
| --- | --- |
| `print!`、`println!` | 内核宏，调用 `console::print(format_args!(…))`。换行由板级配置决定 |
| `print(args: fmt::Arguments)` | 持有 `CONSOLE_LOCK` 完成一次格式化输出，并把内容写入日志环 |
| `echo(args: fmt::Arguments)` | 串口回显，跳过内核日志环。[tty](tty.md) 在消费输入时使用 |
| `log_tail(limit: usize) -> Vec<u8>` | 按时间顺序复制最近至多 limit 字节，最多 `LOG_CAPACITY` 即 16 KiB |
| `CONSOLE_LOCK` | 串口输出互斥锁。[标准输出](../../os/src/fs/stdio.rs) 也用这把锁，锁内不能再调用打印宏 |

## 使用约束

日志环本体是固定数组，允许在堆初始化前记录。`log_tail` 返回新分配的字节向量，需在堆可用后调用。截取按字节进行，首字节可能处于一段多字节文本中。输出大量调试信息时，旧记录会被覆盖。

**验证**　交互终端输入一段独特文本，观察回显，再用 BusyBox 的 dmesg 检查内核消息。只经 `echo` 输出的字符不应新增内核日志。

## 调用实例

### 将内核日志复制到用户缓冲区

先取得日志快照，再固定用户页。这样在发生缺页时不持有日志锁，短读返回实际字节数。见 [`syscall/system/syslog.rs`](../../os/src/syscall/system/syslog.rs#L17-L25)。

```rust
let bytes = crate::console::log_tail(len as u32 as usize);
if bytes.is_empty() {
    return 0;
}
let Ok(mut dst) = crate::mm::pin_user_writable(&current_user_mm(), buf as *mut u8, bytes.len()) else {
    return EFAULT.as_isize();
};
dst.write(&bytes);
bytes.len() as isize
```
