# sync · 自旋锁、读写锁与等待队列

[模块索引](README.md) · [源码入口](../../os/src/sync/mod.rs) · [调用实例](#调用实例)

`sync` 提供保护共享状态的基本类型。进入阻塞、唤醒及重新入队的流程由 [process](process.md) 维护。选择锁之前，先确认临界区是否包含用户内存访问、等待或回调。

## 接口

| 类型 | 操作 | 语义 |
| --- | --- | --- |
| [`MPSafeCell<T>`](../../os/src/sync/mp.rs) | `new(value)`、`exclusive_access()` | 包装 spin 互斥锁，返回 `MPSafeGuard` 对应的锁守卫。守卫离开作用域时解锁 |
| [`RwLock<T>`](../../os/src/sync/rw.rs) | `new`、`read`、`write` | 写者优先自旋读写锁。只读查询可并发，写操作独占 |
| `RwLockWriteGuard` | `downgrade(self)` | 将独占写守卫降为读守卫，保持数据受保护，中间不开放其他写者 |
| [WaitQueue](../../os/src/sync/wait_queue.rs) | `new`、`push_back`、`pop_front`、`is_empty`、`remove_by_tid` | 保存任务的 Arc 引用。调用方提供外部锁和唤醒条件 |

## 锁与等待

1. 在对象锁内修改状态，然后放开对象锁，再唤醒等待者。条件等待闭包会在队列锁内复查对象，持有对象锁再等队列锁容易形成反向依赖。
2. 可能阻塞的路径优先调用 [block_current_and_run_next_if](../../os/src/process/scheduler/wait.rs)。返回 false 表示复查时不需阻塞。恢复后仍需重查条件。
3. 避免递归取得同一把锁。已有写者等待时，再次获取读锁可能使当前读者无法退出。超时和信号提前唤醒时，检查对应等待项是否已移除。

**验证**　用双核对照“生产者先通知”“消费者先睡眠”和“最后一个写端关闭”三种次序。检查同一线程只被重新入队一次。

## 调用实例

### 在管道读端复查空队列与 EOF

调用前已经释放缓冲区锁。只有仍无数据且写端仍存在才阻塞。恢复后按 TID 清理等待项。见 [`fs/pipe.rs`](../../os/src/fs/pipe.rs#L272-L277)。

```rust
if block_current_and_run_next_if(&self.read_waiters, || {
    let ring = self.buffer.exclusive_access();
    ring.available_read() == 0 && !ring.all_write_ends_closed()
}) {
    self.read_waiters.exclusive_access().remove_by_tid(crate::task::current_task().unwrap().gettid());
}
```

### 批量唤醒且不在队列锁内调度

`mem::take` 摘走本轮快照。之后入队的任务留给下一次通知，返回值统计唤醒接口报告成功的任务。见 [`process/scheduler/wait.rs`](../../os/src/process/scheduler/wait.rs#L89-L98)。

```rust
pub fn wake_up_all(queue: &MPSafeCell<WaitQueue>) -> usize {
    let mut tasks = core::mem::take(&mut *queue.exclusive_access());
    let mut count = 0;
    while let Some(task) = tasks.pop_front() {
        if wake_up_task(task) {
            count += 1;
        }
    }
    count
}
```
