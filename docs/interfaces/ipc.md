# ipc · System V 消息队列与共享内存

[模块索引](README.md) · [源码入口](../../os/src/ipc/mod.rs) · [调用实例](#调用实例)

从 [current_ipc_namespace()](../../os/src/ipc/namespace.rs) 取得 `Arc<IPCNamespace>`。它依赖当前任务的 `nsproxy()`，没有当前任务时会在 `unwrap` 处失败。对象 ID 仅在所属命名空间内有意义。

## 查找和管理对象

| `IPCNamespace` 接口 | 语义 |
| --- | --- |
| `msgget(key: u32, flags: usize, uid, gid)` | 按键取得或创建队列，权限来自标志低 9 位，返回 `Result<u32, Errno>` |
| `message_queue(id)`、`remove_queue(id, uid)` | 查找返回 `Result<Arc<Channel>, Errno>`。删除先解除索引，再调用 `changed()` 通知等待者 |
| `shmget(key: i32, size, flags: i32, pid, uid, gid)` | 取得或创建共享段，返回 `Result<u32, Errno>` |
| `segment(id)`、`remove_segment(id, uid)` | 查找返回 `Result<Arc<Shm>, Errno>`，无效 ID 返回 `EINVAL`。删除交给段管理器处理 |

## 拿到对象后的调用约定

- [Channel](../../os/src/ipc/msg.rs) 的 `send(msg, flags, pid, uid, gid)` 和 `receive(kind, size, flags, pid, uid, gid)` 分别返回 `Result<(), Errno>` 与 `Result<Msg, Errno>`。传入调用者身份，在队列内部检查权限和等待条件。非阻塞接收无匹配消息时返回 `ENOMSG`。阻塞等待期间不持有命名空间索引锁。
- [IpcPerm](../../os/src/ipc/mod.rs) 用 `permissions_for` 判断操作权限，`owned_by` 检查 root、属主或创建者，供管理操作使用。
- [Shm](../../os/src/ipc/shm.rs) 的 `mapping(writable)` 建立文件映射后端，`attach()` 生成一次附加对应的 `MappingLease`。区域分裂共享同一份引用，fork 新建一份，最后一个引用释放时减少附加计数。

**验证**　检查空队列的非阻塞接收、移除队列时唤醒等待者、只读附加以及 fork 和解除映射后的附加计数。

## 调用实例

### 发送已复制到内核的消息

调用方先解析类型并复制正文。查找和发送共用同一条错误返回路径。见 [`syscall/ipc/msgsnd.rs`](../../os/src/syscall/ipc/msgsnd.rs#L36-L43)。

```rust
// 构造消息结构体
let msg = Msg::new(mtype as usize, text);

// 存入队列
current_ipc_namespace()
    .message_queue(msqid as u32)
    .and_then(|queue| queue.send(msg, flags, pid, uid, gid))
    .map_or_else(|e| e.as_isize(), |_| 0)
```

### 将共享段附加到进程地址空间

映射权限与后端可写标志必须一致。映射成功后才写入最近操作的 PID。见 [`syscall/ipc/shmat.rs`](../../os/src/syscall/ipc/shmat.rs#L58-L71)。

```rust
let prot = if is_readonly {
    mmap::MMapProt::PROT_READ
} else {
    mmap::MMapProt::PROT_READ | mmap::MMapProt::PROT_WRITE
};
let mm = current_user_mm();
let result = mm.attach_shared(attach_addr, prot, shm.mapping(!is_readonly), shm.attach());
match result {
    Ok(addr) => {
        shm.set_lpid(current_task().unwrap().getpid());
        addr as isize
    }
    Err(e) => e.as_isize(),
}
```
