# fs · 文件、目录与映射后端

[模块索引](README.md) · [源码入口](../../os/src/fs/mod.rs) · [调用实例](#调用实例)

从 fd 操作已打开的对象时用 `File`。按名称查找用 `Dentry`。实现一个文件系统时实现 `VfsInode` 及其父 trait。普通文件由 [OSInode](../../os/src/fs/inode.rs) 将目录项与打开状态、顺序偏移连接起来，管道和套接字可以直接实现 `File`。

## 查找与打开

| 接口 | 职责 |
| --- | --- |
| [Dentry::find_tree(path, follow_final)](../../os/src/fs/path.rs) | 返回 `Result<Arc<Dentry>, Errno>`。布尔参数只控制末尾符号链接。相对链接从所在目录继续解析，缺失返回 `ENOENT` |
| [open_file(base, path, flags, mode)](../../os/src/fs/inode.rs) | 接收起点 `Arc<Dentry>`、路径 `&str`、`OpenFlags` 和 `u32` 模式，返回 `Result<Arc<OSInode>, Errno>`。调用者处理 umask、截断条件和 fd 安装 |
| [ROOT_DENTRY](../../os/src/fs/file_tree.rs)、[rootfs](../../os/src/fs/rootfs/mod.rs) | 前者建立 [ext4](ext4fs.md) 根目录，后者组织启动挂载。修改挂载可见性时检查 [namespace](../../os/src/fs/namespace.rs) |

新增伪文件时可对照 [procfs](../../os/src/fs/procfs/mod.rs) 和 [devfs](../../os/src/fs/devfs.rs)，内存文件参考 [tmpfs](../../os/src/fs/tmpfs/mod.rs) 和 [memfd](../../os/src/fs/memfd.rs)。

## 实现可打开对象

[File](../../os/src/fs/file.rs) 的 I/O 方法返回 `Result<usize, Errno>`。取得部分进展时返回已完成的字节数，读到 EOF 返回 `Ok(0)`，非阻塞且暂时无进展时返回 `EAGAIN`。

| 方法 | 语义与默认行为 |
| --- | --- |
| `readable / writable`、`get_stat` | 返回打开权限和元数据快照，权限位由 `Stat::permissions` 推导 |
| `read(UserBuffer, nonblock)`、`write(UserBuffer, OpenFlags)` | 默认 `EINVAL`。允许阻塞，调用前释放 fd 表锁 |
| `read_at / write_at`、`lseek` | 定位 I/O 不改变共享偏移，`lseek` 改变偏移。默认 `ESPIPE` |
| `getdents`、`ioctl`、`get_dentry` | 默认依次为 `ENOTDIR`、`ENOTTY`、`None` |
| `poll`、`poll_wait_queues` | 前者查当前就绪事件，后者提供等待队列。动态就绪对象需覆盖默认实现，注册等待后复查状态，参考 [pipe](../../os/src/fs/pipe.rs) |

## 文件系统后端

- [VfsInode](../../os/src/fs/vfs/mod.rs) 用内核切片按偏移读写。`write_at` 和 `truncate` 默认返回 `EROFS`。元数据、目录和文件页分别由 [InodeMetadata](../../os/src/fs/vfs/metadata.rs)、[InodeDirectory](../../os/src/fs/vfs/directory.rs)、[InodePages](../../os/src/fs/vfs/pages.rs) 处理。
- [FileMapping::from_file](../../os/src/fs/mapping.rs) 独立持有 inode，关闭 fd 后仍能缺页。目录和没有目录项的对象返回 `ENODEV`。`get_file_page` 只读查找，空洞返回 `Ok(None)`，`get_shared_page` 允许分配块。

**验证**　运行 `path_regression`、`inode_io_regression`、`virtual_fs_regression`，对照 tmpfs 与 ext4 的路径、短读写、截断和关闭后映射行为。

## 调用实例

### 打开文件并保留具体错误

创建模式先应用 umask。调用成功后还需检查类型和打开标志，最后安装 fd。见 [`syscall/fs/openat.rs`](../../os/src/syscall/fs/openat.rs#L64-L69)。

```rust
let open_flags = OpenFlags::from_bits_truncate(flags);
let mask = mode & !current_umask();
let inode = match open_file(start_dentry, path_str.as_str(), open_flags, mask) {
    Ok(inode) => inode,
    Err(err) => return err.as_isize(),
};
```

### 从打开文件读入用户缓冲区

在 fd 表锁内取得文件引用和状态，释放锁后再固定目标页和执行可能阻塞的读取。见 [`syscall/fs/read.rs`](../../os/src/syscall/fs/read.rs#L18-L29)。

```rust
let file = file.clone();
let status = inner.fds[fd].status();
drop(inner);
if !file.readable() {
    return EBADF.as_isize();
}
let nonblock = status & (O_NONBLOCK | O_NDELAY) != 0;
let Ok(user_buffer) = crate::mm::pin_user_writable(&mm, buf as *mut u8, len) else {
    return EFAULT.as_isize();
};
file.read(user_buffer, nonblock)
    .map_or_else(|err| err.as_isize(), |n| n as isize)
```
