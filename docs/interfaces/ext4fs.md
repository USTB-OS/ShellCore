# ext4fs · ext4 挂载与磁盘 inode

[模块索引](README.md) · [源码入口](../../os/src/ext4fs/mod.rs) · [调用实例](#调用实例)

挂载方只需提供 [块设备](drivers.md)。打开根 inode 后，由 [fs](fs.md) 建立目录树，后续读写、目录和映射操作走 VFS trait。

## 跨模块接口

| 接口 | 返回值与副作用 |
| --- | --- |
| `root_inode(device: Arc<dyn BlockDevice>) -> Arc<dyn VfsInode>` | 调用 `Ext4FS::open`，取该文件系统的 2 号 inode。调用方负责构造挂载点或根目录项 |
| `inode_limit(device: Arc<dyn BlockDevice>) -> u64` | 从超级块读取 `total_inodes`，供虚拟文件分配 inode 号。这个值是总容量，无法据此判断剩余空间 |

两个入口均为 `pub(crate)`，都没有返回 `Result`。修改挂载失败处理时需同步检查 [Ext4FS::open](../../os/src/ext4fs/ext4.rs) 和调用方，不能假设底层错误已传到挂载层。

## 修改实现时从哪里进入

| 场景 | 实现与约束 |
| --- | --- |
| 文件内容与映射 | [vfs](../../os/src/ext4fs/vfs.rs) 实现 `read_at`、`write_at` 和页访问。区分只读查询空洞与可写共享映射分配块 |
| 目录和元数据 | 从 [目录操作](../../os/src/ext4fs/vfs/directory.rs) 和 [元数据](../../os/src/ext4fs/vfs/metadata.rs) 进入。更新磁盘 inode 时检查 `block_modify_inode_raw` 是否按完整 inode 长度更新校验和并标脏 |
| 文件增长与截断 | 对照 [extent](../../os/src/ext4fs/ext4inode/extents.rs)、[分配器](../../os/src/ext4fs/ext4/allocation.rs) 和 [截断](../../os/src/ext4fs/ext4inode/truncate.rs)，同步检查块归属、文件大小与缓存失效 |
| 文件系统打开和日志 | 查看 [超级块](../../os/src/ext4fs/superblock.rs) 与 [日志](../../os/src/ext4fs/ext4/journal.rs)，在此处理磁盘格式细节 |

**验证**　用 `inode_io_regression` 覆盖文件 I/O。再检查跨块写后截断、关闭重开、稀疏页读和虚拟文件编号。

## 调用实例

### 构造根目录项

根目录项持有根 inode，父目录使用空弱引用。见 [`fs/file_tree.rs`](../../os/src/fs/file_tree.rs#L261-L270)。

```rust
lazy_static! {
    pub static ref ROOT_DENTRY: Arc<Dentry> = {
        let vfs_inode = crate::ext4fs::root_inode(BLOCK_DEVICE.clone());
        Dentry::new(
            String::from("/"),
            vfs_inode,
            Weak::new(),
        )
    };
}
```

### 为虚拟文件确定起始编号

首次使用计数器时读取磁盘 inode 上限，从上限加一开始分配。见 [`fs/ino.rs`](../../os/src/fs/ino.rs#L10-L18)。

```rust
lazy_static! {
    /// 用于虚拟文件的ino分配，只增不减，没有回收机制
    pub static ref INO_COUNTER: AtomicU64 = AtomicU64::new(get_disk_ino_max() + 1);
}

/// 读取磁盘inode号上限（从超级块中）
pub fn get_disk_ino_max() -> u64 {
    crate::ext4fs::inode_limit(BLOCK_DEVICE.clone())
}
```
