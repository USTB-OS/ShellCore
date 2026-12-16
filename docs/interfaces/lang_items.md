# lang_items · 内核 panic 处理

[模块索引](README.md) · [源码入口](../../os/src/lang_items.rs) · [调用实例](#调用实例)

该模块通过 `#[panic_handler]` 接入 Rust 的 no_std 运行环境。没有供普通模块直接调用的公共函数。调用者使用 `panic!` 或断言，编译器把不可恢复的失败交给此处。

## 处理约定

| 入口或状态 | 行为 |
| --- | --- |
| `panic(info: &PanicInfo) -> !` | 私有语言入口。若能获取源码位置，记录文件、行号和消息 |
| `PANICKING` | 原子标记只允许首个 panic 进入完整处理流程。后续进入者自旋 |
| `cfg(debug_assertions)` | 打印后自旋，便于调试器查看现场 |
| `cfg(not(debug_assertions))` | 尝试同步共享页缓存，忽略同步返回值，然后调用平台 `shutdown`。若关机返回则自旋 |

## 使用约束

此路径可能发生在锁尚未释放时，不能依赖正常调度、完整的设备状态或成功写回。用户地址错误、文件缺失、队列已满等可恢复情况用 [Errno](errno.md) 传递。内存分配失败入口另见 [heap_allocator](../../os/src/mm/heap_allocator.rs)。

**验证**　读取串口中第一条 `[kernel] Panicked` 及前面的退出状态。当前 PID 1 正常结束也会进入这一流程，测试判定要结合用例完成标志和退出码。

## 调用实例

### 识别 PID 1 的结束路径

`IDLE_PID` 在该文件中为 1。这段代码解释了为何看见完成消息后仍可能出现 panic 输出。普通子进程不走此分支。见 [`process/task/exit.rs`](../../os/src/process/task/exit.rs#L47-L53)。

```rust
if pid == IDLE_PID {
    println!(
        "[kernel] Idle process exit with exit_code {} ...",
        exit_code
    );
    panic!("All applications completed!");
}
```
