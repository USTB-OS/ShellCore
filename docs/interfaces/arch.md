# arch · 架构适配与处理器控制

[模块索引](README.md) · [源码入口](../../os/src/arch/mod.rs) · [调用实例](#调用实例)

公共代码通过 `crate::arch` 访问当前目标。`target_arch` 在编译期选择 [riscv](../../os/src/arch/riscv/mod.rs) 或 [la](../../os/src/arch/la/mod.rs)，`board` 再决定具体平台。涉及硬件寄存器的代码放在相应架构目录。

## 接口

| 入口 | 返回值或副作用 | 调用方 |
| --- | --- | --- |
| [hart::get_hart_id](../../os/src/arch/hart.rs) | 当前硬件线程编号 `usize`，根模块重导出为 `crate::get_hart_id` | 运行队列、当前任务查询 |
| `hart::start_secondary_harts(hart_id)` | 按平台启动协议唤醒其他核 | `boot` 的 virt 主核路径 |
| `trap::init()`、`trap::enable_timer_interrupt()` | 为本核安装异常入口、开启时钟中断 | 启动路径 |
| `timer::get_time_us()`、`timer::set_next_trigger(policy)` | 取微秒时间、安排下一次调度时钟 | [timer](timer.md)、调度器 |
| `ipi::send_scheduler_ipi(cpu)`、`acknowledge_scheduler_ipi()` | 请求空闲核返回调度器、确认本核通知 | 运行队列和空闲路径 |
| `cpuinfo::elf_hwcap() -> usize` | 输出用户映像的硬件能力位 | exec 辅助向量 |

## 架构差异

| 改动 | RISC-V | LoongArch |
| --- | --- | --- |
| 异常解码 | [scause / stval](../../os/src/arch/riscv/trap/mod.rs) | [ESTAT 与非对齐访问](../../os/src/arch/la/trap/mod.rs) |
| 地址空间切换 | [switch_mm](../../os/src/arch/riscv/mm/tlb.rs) | [enter_user_mm / leave_user_mm](../../os/src/arch/la/mm/tlb.rs) |
| 配置常量 | [riscv/config.rs](../../os/src/arch/riscv/config.rs) | [la/config.rs](../../os/src/arch/la/config.rs) |

**验证**　不要把 `CPU_CORE_NUM` 作为实际在线核数。用少于编译上限的虚拟 CPU 运行绑核和唤醒测试，检查 [online_cpu_mask](../../os/src/process/scheduler/runqueue.rs)。发布可运行状态后才发 IPI，调度器仍需在进入空闲前复查工作。

## 调用实例

### 唤醒处于空闲状态的 CPU

运行队列在最后一次确认空闲状态时持有门锁，并利用 `ipi_pending` 合并重复通知。见 [`process/scheduler/runqueue.rs`](../../os/src/process/scheduler/runqueue.rs#L460-L465)。

```rust
let _gate = RQ_ARRAY[cpu_id].idle_ipi_gate.exclusive_access();
if view.idle_state.load(Ordering::Acquire) == IdleState::IdleWfi as usize
    && !view.ipi_pending.swap(true, Ordering::SeqCst)
{
    crate::arch::ipi::send_scheduler_ipi(cpu_id);
}
```

### 为每个核配置异常和时钟

异常入口在所有核上安装。共享设备初始化位于主核分支。见 [`boot.rs`](../../os/src/boot.rs#L42-L51)。

```rust
arch::trap::init();
if primary {
    init_devices();
    fs::set_up_env_final();
    fs::mount_procfs();
    fs::list_apps();
    process::init::start_tasks();
}
arch::trap::enable_timer_interrupt();
arch::timer::set_next_trigger(process::scheduler::runqueue::SCHED_OTHER);
```
