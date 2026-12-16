# timer · 时钟、时间结构与闹钟

[模块索引](README.md) · [源码入口](../../os/src/timer/mod.rs) · [调用实例](#调用实例)

架构提供基础时钟，`timer` 负责时间换算、用户时间结构和进程闹钟。线程睡眠由 [scheduler::nanosleep](../../os/src/process/scheduler/nanosleep.rs) 负责，POSIX 定时器的对象和投递由 [process::timer](../../os/src/process/timer.rs) 管理。

## 时间接口

| 接口 | 单位与约定 |
| --- | --- |
| [monotonic_now_ns](../../os/src/timer/clock.rs) | 单调时间，返回 `usize` 纳秒。当前使用微秒计时值乘 1000，返回单位不代表硬件分辨率 |
| `current_realtime_ns() -> i64`、`current_wallclock_sec()` | 实时时钟，分别以纳秒和秒表示。墙钟调整可能改变结果 |
| `clock_now_ns(id) -> Option<usize>` | 支持 REALTIME、MONOTONIC 及二者的 COARSE 形式。未知 ID 返回 None |
| [TimeSpec::to_ns / checked_ns](../../os/src/timer/abi.rs) | 前者检查纳秒分量并返回 `Option<u128>`，后者额外检查是否能放入 usize |
| `TimeSpec::from_ns(ns: u128)` | 拆分秒和纳秒，秒分量超范围时饱和 |

## 闹钟接口

[TimerManager](../../os/src/timer/alarm.rs) 以 PID 跟踪闹钟。`set_alarm(pid, current_ms, delay_ms)` 返回旧闹钟的剩余毫秒数，延时为 0 时取消。单独调用 `cancel_alarm(pid)` 返回原到期时间点，缺失时为 0。`tick(now_ms)` 取走到期 PID，`check_timers()` 在锁外处理 POSIX 定时器和 SIGALRM 投递。

**验证**　测试零延时、覆盖闹钟、纳秒分量恰为十亿、时间换算溢出。排查超时时先核对相对时长与绝对时间点，再核对单位。

## 调用实例

### 读取指定时钟并写回时间结构

时钟号错误和用户地址错误分别处理，转换到 `TimeSpec` 后再写回。见 [`syscall/time/clock_gettime.rs`](../../os/src/syscall/time/clock_gettime.rs#L8-L16)。

```rust
let Some(now) = clock_now_ns(clock_id) else {
    return EINVAL.as_isize();
};
let mm = current_user_mm();
let time_spec = TimeSpec::from_ns(now as u128);
if write_user(&mm, tp, time_spec).is_err() {
    return EFAULT.as_isize();
}
0
```

### 驱动到期检查

定时器工作线程用微秒描述轮询间隔。检查到期的逻辑本身使用各计时器约定的时钟。见 [`process/task/worker.rs`](../../os/src/process/task/worker.rs#L119-L126)。

```rust
pub fn timer_kernel_worker() -> ! {
    const TIMER_CHECK_INTERVAL_US: usize = 10_000;

    loop {
        crate::timer::check_timers();
        sleep_current_for_us(TIMER_CHECK_INTERVAL_US);
    }
}
```
