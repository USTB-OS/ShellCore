# id_allocator · 可回收整数编号

[模块索引](README.md) · [源码入口](../../os/src/id_allocator.rs) · [调用实例](#调用实例)

`RecycleAllocator` 是 crate 内部的小型编号分配器。实例互相独立，内部只有递增计数器和回收栈。并发保护、上限、所有权与释放时机由外层模块决定。

## 接口

| 方法 | 语义 |
| --- | --- |
| `new() -> Self` | 从 0 开始，适用于允许 0 的编号空间 |
| `new_with_start(start: usize) -> Self` | 第一次分配返回 start。进程编号从 1 开始 |
| `alloc(&mut self) -> usize` | 优先弹出最近回收的编号，否则递增计数器。没有耗尽错误返回值 |
| `dealloc(&mut self, id: usize)` | 断言 id 小于当前计数器且未出现在回收栈，再压栈。重复回收检查需扫描回收栈 |

## 生命周期

分配器不保存初始下界，也不跟踪哪个对象拥有编号。只能归还同一实例实际发出的 ID。推荐参照 [PidHandle](../../os/src/process/id.rs) 把回收放在唯一所有者的 `Drop` 中，多处持有者共享同一个 `Arc`。回收只解决编号复用，索引表删除和并发查找由使用方协调。

**验证**　从 1 连续取两个编号，释放第一个，再取一次应得到 1。另测持有多个句柄时直到最后一个引用释放才允许复用。

## 调用实例

### 分别初始化进程号和内核栈编号

两个编号空间有独立的锁、起点和回收栈。见 [`process/id.rs`](../../os/src/process/id.rs#L23-L29)。

```rust
lazy_static! {
    static ref PID_ALLOCATOR: MPSafeCell<RecycleAllocator> =
        MPSafeCell::new(RecycleAllocator::new_with_start(1));
    static ref KSTACK_ALLOCATOR: MPSafeCell<RecycleAllocator> =
        MPSafeCell::new(RecycleAllocator::new());
    static ref KSTACK_CACHE: MPSafeCell<Vec<usize>> = MPSafeCell::new(Vec::new());
}
```

### 用句柄承担回收责任

创建时分配一次，析构时归还。调用方不再手工释放同一个编号。见 [`process/id.rs`](../../os/src/process/id.rs#L32-L44)。

```rust
pub struct PidHandle(pub usize);

impl Drop for PidHandle {
    fn drop(&mut self) {
        //println!("drop pid {}", self.0);
        PID_ALLOCATOR.exclusive_access().dealloc(self.0);
    }
}

/// Allocate a new PID
pub fn pid_alloc() -> PidHandle {
    PidHandle(PID_ALLOCATOR.exclusive_access().alloc())
}
```
