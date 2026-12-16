# logging · 分级日志

[模块索引](README.md) · [源码入口](../../os/src/logging.rs) · [调用实例](#调用实例)

`logging` 把 Rust 的 log 宏接到 [console](console.md)。业务模块直接调用 `error!`、`warn!`、`info!`、`debug!` 或 `trace!`，无需创建自己的 logger。

## 入口与配置

| 入口 | 约定 |
| --- | --- |
| `logging::init()` | 主核在清零 BSS 后调用一次。调用 `log::set_logger` 注册静态 logger，重复注册会触发 unwrap 失败 |
| `LOG` | [build.rs](../../os/build.rs) 传入编译期环境值，支持 ERROR、WARN、INFO、DEBUG、TRACE，其他值关闭分级日志 |
| `SimpleLogger::log` | 内部实现，按级别加颜色与前缀，再走控制台打印。`flush` 当前为空 |

## 使用约束

- 常规交互定位可用 `make test-rv INIT=sh RV_SMP=2 LOG=INFO`。镜像套件和内核回归目标显式传入 `LOG=OFF`。更换级别要重新构建。
- `println!` 不受分级过滤。调度、网络轮询和缺页路径中高频打印会改变时序。建议打印状态发生变化的时刻，并带上 CPU、TID 或对象编号。
- 日志参数中避免再次取得已持有的锁。若需输出多个相关字段，先在锁内提取值，再释放锁输出。

**验证**　用 INFO 与 OFF 对照启动。预期带级别的环境识别记录随配置变化，而直接打印的启动内容仍然可见。

## 调用实例

### 记录根文件系统识别结果

先输出识别出的布局，只有未知布局才触发警告。调用方无需关心串口驱动。见 [`fs/rootfs/mod.rs`](../../os/src/fs/rootfs/mod.rs#L210-L222)。

```rust
let root = ROOT_DENTRY.clone();
let profile = rootfs_profile(&root);
info!("[VFS] Setting up rootfs environment: {:?}", profile);
setup_common_env(&root);
setup_network_config(&root);

match profile {
    RootfsProfile::FinalDebian => setup_final_glibc_env(&root),
    RootfsProfile::PreliminaryCompat => setup_preliminary_compat_env(&root),
    RootfsProfile::Unknown => {
        warn!("[VFS] Unknown rootfs layout; installed only non-destructive common environment")
    }
}
```
