# auth · 文件身份与权限位

[模块索引](README.md) · [源码入口](../../os/src/auth/mod.rs) · [调用实例](#调用实例)

`PermStat` 保存模式、属主 UID 和属组 GID。调用方先选择要使用的身份，再交给权限模块计算 `PermSet { r, w, x }`。取当前身份、解释操作标志、决定拒绝时的错误码都留给调用者。

## 接口

| 接口 | 语义 |
| --- | --- |
| `PermStat::new(mode: FileMode, uid: u32, gid: u32) -> Self` | 从对象元数据构造权限值。文件通常使用 [Stat::permissions](../../os/src/fs/stat.rs) |
| `permissions_for(uid, gid) -> PermSet` | 按属主、属组、其他用户顺序选中一组权限位，不把多组权限相加 |
| `set_uid`、`set_gid`、`set_mode` | 修改当前权限值。需要持久化时交给 [InodeMetadata::set_perm](../../os/src/fs/vfs/metadata.rs) 并处理返回错误 |
| `FileMode::file_type / is_regular_file / is_dir / is_symlink` | 提取类型位，区分普通文件、目录和符号链接 |

## 使用约束

- [accessat](../../os/src/syscall/fs/accessat.rs) 根据 `AT_EACCESS` 选真实身份或有效身份。[exec](../../os/src/process/task/exec/mod.rs) 使用 fsuid、fsgid。当前方法只接收一个 GID。
- UID 0 对没有任何执行位的普通文件得到读写权限。特定比赛脚本的执行例外位于 [exec 的脚本识别](../../os/src/process/task/exec/script.rs)，不应写进通用权限计算。
- [IPC](ipc.md) 也借用权限位计算，删除和修改对象的归属检查另走 `IpcPerm::owned_by`。

**验证**　覆盖属主命中但其他用户权限更宽、仅属组命中、UID 0 执行无执行位普通文件三种情况。

## 调用实例

### 按真实或有效身份检查访问

先在凭据锁内取出 UID 和 GID，再检查请求的每一位。任一请求位不足就返回 `EACCES`。见 [`syscall/fs/accessat.rs`](../../os/src/syscall/fs/accessat.rs#L31-L47)。

```rust
let cred = task.cred();
let (uid, gid) = {
    let cred = cred.exclusive_access();
    if flags & AT_EACCESS != 0 {
        (cred.euid(), cred.egid())
    } else {
        (cred.uid(), cred.gid())
    }
};
let allowed = stat.permissions().permissions_for(uid, gid);
if (mode & 4 != 0 && !allowed.r)
    || (mode & 2 != 0 && !allowed.w)
    || (mode & 1 != 0 && !allowed.x)
{
    return EACCES.as_isize();
}
0
```
