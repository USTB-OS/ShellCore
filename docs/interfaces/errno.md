# errno · 内核错误与用户返回值

[模块索引](README.md) · [源码入口](../../os/src/errno.rs) · [调用实例](#调用实例)

公共错误类型是 `crate::errno::Errno`。[syscall](../../os/src/syscall/mod.rs) 还重导出 `crate::syscall::errno`。两条路径指向同一枚举，新内核模块可直接导入前者。

## 接口与返回约定

| 场景 | 使用方式 |
| --- | --- |
| 内核内部可失败操作 | `Result<T, Errno>`，通过 `?` 原样传递，只有掌握具体语义的调用者才转换错误 |
| ABI 边界 | `Errno::as_isize(&self) -> isize` 返回负值，例如 `EFAULT` 为 -14。已返回负数的旧接口不可再次取负 |
| 部分读写 | 已传输字节时优先返回进度，未取得进展时再报告错误，参照 [partial_io](../../os/src/syscall/fs/mod.rs) |
| 阻塞被中断 | 按信号和操作语义选择 `EINTR` 或内部 `ERESTART`。后者由异常返回路径回退指令地址 |

## 错误如何选择

- [用户字符串](../../os/src/mm/user_access.rs) 保留 `Invalid` 与 `TooLong`。路径过长映射为 `ENAMETOOLONG`，exec 参数过长映射为 `E2BIG`。
- fd 不存在返回 `EBADF`，对象存在但缺少某项能力要看具体接口，例如默认 `File::lseek` 为 `ESPIPE`。
- 调用号未分发使用 `ENOSYS`。排查时还要检查处理函数本身是否返回了相同错误。

**验证**　给成功分支与失败分支各写一个断言。检查原始返回值的符号，并确认失败没有消耗待回收结果或遗留预留 fd。

## 调用实例

### 按路径语义转换字符串错误

地址错误与长度错误在边界分开，内核内部继续返回 `Result`。见 [`syscall/fs/path.rs`](../../os/src/syscall/fs/path.rs#L8-L13)。

```rust
pub(crate) fn read_path(mm: &MemorySet, ptr: *const u8) -> Result<String, Errno> {
    read_user_string(mm, ptr, PATH_MAX_LEN - 1).map_err(|err| match err {
        UserCStringError::TooLong => Errno::ENAMETOOLONG,
        UserCStringError::Invalid => Errno::EFAULT,
    })
}
```

### 把创建结果转换为用户返回值

成功返回队列编号，失败只转换一次。见 [`syscall/ipc/msgget.rs`](../../os/src/syscall/ipc/msgget.rs#L3-L8)。

```rust
pub fn sys_msgget(key: u32, msgflg: usize) -> isize {
    let (uid, gid) = effective_ids();
    current_ipc_namespace()
        .msgget(key, msgflg, uid, gid)
        .map_or_else(|e| e.as_isize(), |id| id as isize)
}
```
