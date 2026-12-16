# drivers · 块设备、DMA 与网卡

[模块索引](README.md) · [源码入口](../../os/src/drivers/mod.rs) · [调用实例](#调用实例)

平台实现从 [arch](arch.md) 导入。文件系统通过 `Arc<dyn BlockDevice>` 使用设备，网络栈通过 `EthernetDevice` 交换帧。主块设备入口为 [BLOCK_DEVICE](../../os/src/drivers/block/mod.rs)。

## 块设备与缓存

| 接口 | 调用约定 |
| --- | --- |
| [BlockDevice](../../os/src/drivers/block/block_dev.rs) 的 `raw_read_block(block_id, &mut [u8])`、`raw_write_block(block_id, &[u8])` | 平台驱动实现整块 I/O，返回 `Result<(), Errno>`。`BLOCK_SZ` 为 4096 字节，传入块号 |
| `read_block`、`write_block`、`write_data_block` | 在 `Arc<dyn BlockDevice>` 上调用。缓冲区至多一块，从块首复制。写入修改缓存，这三个接口都不返回写回结果 |
| [get_block_cache / get_data_block_cache](../../os/src/drivers/block/cache.rs) | 按块号和设备取得 `Arc<PageCache>`。当前实现加载失败会触发 `expect`。通过 `lock()` 访问块内容，用 `modify` 标脏，释放守卫后再调用 `sync() -> Result<(), Errno>` |
| `tick_sync()`、`next_sync_delay_ms()` | 执行周期写回并获取下一次延时。写回失败的脏块需要保留以便重试。需要同步所有共享缓存时调用 `sync_shared_page_cache() -> Result<(), Errno>` |
| [LOOP_DEVICE_MANAGER](../../os/src/drivers/loopdev.rs) | `create_loop_device` 用可选后端 inode、偏移和大小创建块设备，`remove_loop_device` 按 ID 移除 |

## 设备内存与网络

- [DMA_MEMORY](../../os/src/drivers/dma.rs) 在独占访问下提供 `alloc(pages) -> Option<DmaBuffer>`。通过 `phys_addr` 取设备地址，`cached_ptr`、`uncached_ptr` 供 CPU 访问。设备停止使用后，按原物理地址和页数显式 `dealloc`，检查布尔结果。
- [EthernetDevice](../../os/src/drivers/net.rs) 提供 `mac_address`、`can_receive`、`can_transmit`。`receive_frame` 返回实际长度，`transmit_frame` 成功返回 `()`，错误类型为 `EthernetError`。协议处理见 [net](net.md)。

**验证**　检查同一块在两个设备上的缓存隔离、写回失败后重试，以及 DMA 分配和释放页数一致性。

## 调用实例

### 工作线程定期写回缓存

将毫秒转换为调度器要求的微秒，至少等待 1 毫秒。见 [`process/task/worker.rs`](../../os/src/process/task/worker.rs#L146-L154)。

```rust
pub fn writeback_kernel_worker() -> ! {
    loop {
        crate::drivers::block::cache::tick_sync();
        let delay_us = crate::drivers::block::cache::next_sync_delay_ms()
            .max(1)
            .saturating_mul(1_000);
        sleep_current_for_us(delay_us);
    }
}
```

### LoongArch VirtIO 分配并释放 DMA 页

这个 HAL 把分配失败视为致命错误，释放时把布尔结果转成设备接口的返回码。见 [`arch/la/drivers/board/virt/virtio_blk.rs`](../../os/src/arch/la/drivers/board/virt/virtio_blk.rs#L57-L74)。

```rust
fn dma_alloc(pages: usize, _direction: BufferDirection) -> (VirtioPhysAddr, NonNull<u8>) {
    let buffer = DMA_MEMORY
        .exclusive_access()
        .alloc(pages)
        .unwrap_or_else(|| panic!("virtio DMA region exhausted for {} pages", pages));
    buffer.zero();
    (
        buffer.phys_addr().0 as VirtioPhysAddr,
        NonNull::new(buffer.uncached_ptr()).expect("DMA address must not be zero"),
    )
}
unsafe fn dma_dealloc(paddr: VirtioPhysAddr, _vaddr: NonNull<u8>, pages: usize) -> i32 {
    DMA_MEMORY
        .exclusive_access()
        .dealloc(PhysAddr::from(paddr as usize), pages)
        .then_some(0)
        .unwrap_or(-1)
}
```
