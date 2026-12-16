# boot · 主核初始化与从核启动

[模块索引](README.md) · [源码入口](../../os/src/boot.rs) · [调用实例](#调用实例)

[rust_main](../../os/src/main.rs) 在汇编建立初始栈后调用 `boot::start`。启动故障先确定最后完成的阶段，再检查该阶段第一次依赖的资源。

## 入口与顺序

| 接口 | 调用约定 |
| --- | --- |
| `start(hart_id: usize, boot_info: usize) -> !` | 仅父模块可见。每核进入一次。RISC-V 的第二个参数是 DTB 地址，LoongArch 是 EFI 表地址 |
| `clear_bss()` | 私有，仅主核调用。主核选举标记 `PRIMARY_CLAIMED` 位于 .data，避免在清零过程中丢失 |
| `init_devices()` | 私有。LoongArch 先扫描 PCI，随后初始化网卡和接口。2K1000 另有 AHCI 信息输出 |

## 扩展位置

1. 早期平台内存初始化放在 [arch](arch.md)。依赖堆、页帧或内核地址空间的代码放到 `mm::init` 完成后。
2. 每核都需要的异常入口、时钟中断和下一次时钟触发点放在公共路径。共享设备、文件系统环境和 PID 1 在主核路径注册。
3. [start_tasks](../../os/src/process/init.rs) 先分配 PID 1，再创建定时器线程。仅非 `default` 入口额外创建网络、控制台和写回线程。`virt` 主核唤醒从核，所有核最终进入 `run_tasks()`。

**验证**　分别启动单核和双核。检查共享设备只初始化一次、用户程序能运行、各在线核能进入调度。默认入口与交互入口的区别见[开发者指南](../developer-guide.md#启动与评测)。

## 调用实例

### 从 Rust 入口移交控制权

`start` 不返回。修改引导参数时，需同时检查架构汇编传参和 `mm::init` 的解释方式。见 [`main.rs`](../../os/src/main.rs#L49-L52)。

```rust
#[no_mangle]
pub fn rust_main(hart_id: usize, boot_info: usize) -> ! {
    boot::start(hart_id, boot_info)
}
```
