# mm · 用户访问、地址空间与页帧

[模块索引](README.md) · [源码入口](../../os/src/mm/mod.rs) · [调用实例](#调用实例)

由 [process](process.md) 选择目标 `MemorySet`。访问用户指针时显式传入该地址空间，避免在 MM 深处重新取得当前任务。需要了解区域拆分和 TLB 刷新顺序时参阅[内存接口详解](../mm-interfaces.md)。

## 用户内存访问

[五个入口](../../os/src/mm/user_access.rs) 中的“读”和“写”以**内核对用户内存的操作**为准。

| 入口 | 返回与约束 |
| --- | --- |
| `read_user(mm, *const T)` | `Result<T, Errno>`，`T: FromBytes`，适合读取单个 ABI 值 |
| `write_user(mm, *mut T, value)` | `Result<(), Errno>`，`T: IntoBytes + Immutable`。写前先固定整个范围 |
| `read_user_string(mm, *const u8, max_len)` | `Result<String, UserCStringError>`。上限按字节计，不含末尾 NUL。区分 `Invalid` 和 `TooLong`，由调用方选择错误码 |
| `pin_user_readable(mm, *const u8, len)` | `Result<UserBuffer, Errno>`，用于文件写入、发送等读取用户数据的操作 |
| `pin_user_writable(mm, *mut u8, len)` | 同样返回 `Result<UserBuffer, Errno>`，用于文件读取、接收等写入用户页的操作 |

[UserBuffer](../../os/src/mm/user_buffer.rs) 跨页时可以包含多个片段。`read(&mut dst)` 将用户内容复制到内核，`write(src)` 将内核内容写回用户。用 `pin_user_readable` 取得的缓冲区仅用于读取，按需使用 `segments()`，不要假设物理地址连续。

## 地址空间与资源管理

| 场景 | 入口与职责 |
| --- | --- |
| 初始化与分配 | `init(boot_info)` 建立堆、帧池和内核空间。`memory_stats()` 按字节返回总量与空闲量。`dma_region()` 是左闭右开的物理区间。`frame_alloc(PageSize) -> Option<FrameTracker>` 返回清零的页帧，最后一个引用释放时归还 |
| 创建与复制 | [from_elf / from_elf_file_with_interp_loader](../../os/src/mm/memory_set/elf.rs) 分别接收 ELF 字节和文件映射，失败返回 `None`。[from_existed_user](../../os/src/mm/memory_set/fork.rs) 派生新地址空间，处理写时复制 |
| 调整布局 | [MemorySet](../../os/src/mm/memory_set/mapping.rs) 的 `mmap`、`attach_shared` 返回 `Result<usize, Errno>`。`brk`、`munmap`、`mprotect`、`mremap`、`mlock_range` 的错误类型仍为 `isize`，勿重复取负 |
| 查询映射 | [mappings()](../../os/src/mm/memory_set/query.rs) 返回区间及权限快照，`page_residency(start, len)` 接收页对齐起点和字节长度，返回 `Result<Vec<u8>, Errno>`。已映射但未驻留的页为 0，范围中有未映射空洞时返回 `ENOMEM`。使用快照时映射可能已经改变 |
| 缺页与切换 | [resolve_user_fault(addr, access)](../../os/src/mm/memory_set/fault.rs) 处理缺页和写时复制。页表刷新与旧帧释放由 MM 协调。切换入口按架构区分，RISC-V 使用 `switch_mm`，LoongArch 使用 `enter_user_mm / leave_user_mm` |

**验证**　优先运行 `user_access_regression`、`mapping_query_regression`、`mremap_zero_copy_regression`。重点检查跨页、只读源缓冲区和 fork 后写入隔离。

## 调用实例

### 查询驻留状态并写回每页结果

调用方已检查地址对齐和长度。先查询驻留状态，再固定可写的输出缓冲区，避免在布局锁内访问用户指针。见 [`syscall/mm/mincore.rs`](../../os/src/syscall/mm/mincore.rs#L25-L36)。

```rust
let Some(mm) = crate::process::try_current_user_mm() else {
    return ENOMEM.as_isize();
};
let residency = match mm.page_residency(addr, len) {
    Ok(bits) => bits,
    Err(errno) => return errno.as_isize(),
};
let Ok(mut output) = crate::mm::pin_user_writable(&mm, vec, residency.len()) else {
    return EFAULT.as_isize();
};
output.write(&residency);
0
```

### 从只读用户页写入文件

文件写入只读取用户数据，不能要求源缓冲区可写。见 [`syscall/fs/write.rs`](../../os/src/syscall/fs/write.rs#L29-L35)。

```rust
let Ok(user_buffer) = crate::mm::pin_user_readable(&mm, buf, len) else {
    return EFAULT.as_isize();
};

let flags = crate::fs::OpenFlags::from_bits_truncate(status as u32);
file.write(user_buffer, flags)
    .map_or_else(|err| err.as_isize(), |n| n as isize)
```

### 处理用户缺页结果

已处理的缺页直接返回。RISC-V 的总线错误转换为信号，其余未处理的缺页继续走后面的用户缺页通知逻辑。见 [`process/user_trap.rs`](../../os/src/process/user_trap.rs#L17-L26)。

```rust
match mm.resolve_user_fault(address, access) {
    FaultResult::Resolved => return,
    #[cfg(target_arch = "riscv64")]
    FaultResult::BusError => {
        current_add_signal(SignalFlags::SIGBUS);
        return;
    }
    FaultResult::Unhandled => {}
}
drop(mm);
```
