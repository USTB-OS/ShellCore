mod directory;
mod metadata;
use super::ext4_dir_entry::Ext4DirEntry;
use super::ext4inode::{Ext4Inode, Ext4InodeDisk, EXT4_EXTENTS_FL};
use super::Ext4FS;
use super::{block_modify_inode, block_modify_inode_raw};
use crate::errno::Errno;
use crate::ext4fs::BLOCK_SZ;
use crate::fs::Statfs;
use crate::fs::TimeSpec;
use crate::fs::VfsInode;
use crate::fs::{InodeDirectory, InodeMetadata, InodePages};
use alloc::sync::Arc;
use alloc::vec;

impl Ext4Inode {
    fn writable_page(&self, logical_block: usize) -> Result<Arc<crate::fs::PageCache>, Errno> {
        let _block_map_guard = self.block_map_lock.lock();
        let uses_extents =
            self.with_disk_inode(|disk_inode| disk_inode.i_flags & EXT4_EXTENTS_FL != 0);

        // Fast targets are written directly by `write_at`. A zero-sized new
        // symlink can still be growing into a block-backed target here, so do
        // not reject it based on its pre-write on-disk size.
        if let Some(cache) = crate::fs::SHARED_PAGE_CACHE_MANAGER.get_cached_file_page(
            &self.fs.block_dev,
            self.inode_id as u64,
            logical_block,
        ) {
            return Ok(cache);
        }

        let logical = u32::try_from(logical_block).map_err(|_| Errno::EFBIG)?;
        let mut physical_block = self.find_physical_block(logical);
        let mut frame = None;
        if physical_block == 0 {
            frame = Some(crate::mm::frame_alloc(crate::mm::PageSize::Page4K).ok_or(Errno::ENOMEM)?);
            if !uses_extents {
                // 传统直接块仅支持前 12 个逻辑块。
                if logical_block >= 12 {
                    return Err(Errno::EFBIG);
                }
                let new_block = self.fs.alloc_block().ok_or(Errno::ENOSPC)?;
                self.modify_disk_inode(|disk_inode| {
                    let base = logical_block * 4;
                    disk_inode.i_block[base..base + 4].copy_from_slice(&new_block.to_le_bytes());
                    disk_inode.i_blocks_lo += (BLOCK_SZ / 512) as u32;
                });
                physical_block = new_block;
            } else {
                let new_block = self.fs.alloc_block().ok_or(Errno::ENOSPC)?;
                physical_block = match self.add_extent_entry(logical, new_block) {
                    Some(block) => block,
                    None => {
                        self.fs.dealloc_block(new_block);
                        return Err(Errno::EIO);
                    }
                };
            }
        }
        crate::fs::SHARED_PAGE_CACHE_MANAGER.get_page_cache(
            self.inode_id as u64,
            logical_block,
            physical_block as u64,
            self.fs.block_dev.clone(),
            frame,
        )
    }
}

impl VfsInode for Ext4Inode {
    /// 带页缓存的读取
    fn read_at(&self, offset: usize, buf: &mut [u8]) -> Result<usize, Errno> {
        if self.is_fast_symlink() {
            return Ok(self.read_fast_symlink_at(offset, buf));
        }

        let page_size = crate::PAGE_SIZE;
        let file_size = self.size_snapshot() as usize;
        if buf.is_empty() || offset >= file_size {
            return Ok(0);
        }
        let read_end = core::cmp::min(offset.saturating_add(buf.len()), file_size);
        let start_page = offset / page_size;
        let end_page = (read_end - 1) / page_size;

        let mut buf_offset = 0;
        for page_idx in start_page..=end_page {
            let page_off = if page_idx == start_page {
                offset % page_size
            } else {
                0
            };
            let copy_len = core::cmp::min(
                page_size - page_off,
                read_end - (page_idx * page_size + page_off),
            );

            let cache_manager = &crate::fs::SHARED_PAGE_CACHE_MANAGER;
            let cache = if let Some(cache) = cache_manager.get_cached_file_page(
                &self.fs.block_dev,
                self.inode_id as u64,
                page_idx,
            ) {
                cache
            } else {
                let Ok(logical) = u32::try_from(page_idx) else {
                    if buf_offset == 0 {
                        return Err(Errno::EFBIG);
                    }
                    break;
                };
                let physical_block = self.find_physical_block(logical);
                if physical_block == 0 {
                    // Sparse-file holes read as zeroes. A read must never
                    // allocate blocks or mutate the extent tree.
                    buf[buf_offset..buf_offset + copy_len].fill(0);
                    buf_offset += copy_len;
                    continue;
                }
                match cache_manager.get_page_cache(
                    self.inode_id as u64,
                    page_idx,
                    physical_block as u64,
                    self.fs.block_dev.clone(),
                    None,
                ) {
                    Ok(cache) => cache,
                    Err(err) if buf_offset == 0 => return Err(err),
                    Err(_) => break,
                }
            };
            let page = cache.lock();
            // clone FrameTracker：持有期间物理页不会被释放
            let _guard = page.frame.clone();
            let src = &page.frame.get_bytes_array()[page_off..page_off + copy_len];
            buf[buf_offset..buf_offset + copy_len].copy_from_slice(src);
            buf_offset += copy_len;
        }
        Ok(buf_offset)
    }
    /// 带页缓存的写入
    fn write_at(&self, offset: usize, buf: &[u8]) -> Result<usize, Errno> {
        let _write_guard = self.write_lock.lock();
        if buf.is_empty() {
            return Ok(0);
        }

        let write_end = offset.checked_add(buf.len()).ok_or(Errno::EFBIG)?;
        if self.can_write_fast_symlink(write_end) {
            return Ok(self.write_fast_symlink(offset, buf));
        }

        let page_size = crate::PAGE_SIZE;
        let start_page = offset / page_size;
        let end_page = (write_end - 1) / page_size;

        let mut buf_offset = 0;
        for page_idx in start_page..=end_page {
            let page_off = if page_idx == start_page {
                offset % page_size
            } else {
                0
            };
            let copy_len = core::cmp::min(
                page_size - page_off,
                write_end - (page_idx * page_size + page_off),
            );

            let cache = match self.writable_page(page_idx) {
                Ok(cache) => cache,
                Err(err) if buf_offset == 0 => return Err(err),
                Err(_) => break,
            };
            let mut page = cache.lock();
            // clone FrameTracker：持有期间物理页不会被释放
            let _guard = page.frame.clone();
            let dst = &mut page.frame.get_bytes_array()[page_off..page_off + copy_len];
            dst.copy_from_slice(&buf[buf_offset..buf_offset + copy_len]);
            page.dirty = true;
            buf_offset += copy_len;
        }

        // 更新文件大小（如果需要）
        let new_end = offset + buf_offset;
        let old_size = self.get_size();
        if new_end > old_size {
            self.modify_disk_inode(|disk_inode: &mut Ext4InodeDisk| {
                disk_inode.i_size_lo = new_end as u32;
                disk_inode.i_size_high = (new_end >> 32) as u32;
            });
        }

        Ok(buf_offset)
    }
    fn truncate(&self, len: usize) -> Result<(), Errno> {
        let _write_guard = self.write_lock.lock();
        let _block_map_guard = self.block_map_lock.lock();
        Ext4Inode::truncate(self, len)
    }
}

impl InodePages for Ext4Inode {
    fn write_back_page(&self, page: usize) {
        if let Some(cache) = crate::fs::SHARED_PAGE_CACHE_MANAGER.get_cached_file_page(
            &self.fs.block_dev,
            self.ino(),
            page,
        ) {
            if let Err(e) = cache.sync() {
                error!("ext4 page writeback: {:?}", e);
            }
        }
    }

    fn get_shared_page(&self, logical_block: usize) -> Result<Arc<crate::fs::PageCache>, Errno> {
        self.writable_page(logical_block)
    }
    fn get_file_page(
        &self,
        logical_block: usize,
    ) -> Result<Option<Arc<crate::fs::PageCache>>, Errno> {
        let _block_map_guard = self.block_map_lock.lock();
        if let Some(cache) = crate::fs::SHARED_PAGE_CACHE_MANAGER.get_cached_file_page(
            &self.fs.block_dev,
            self.inode_id as u64,
            logical_block,
        ) {
            return Ok(Some(cache));
        }
        let physical_block =
            self.find_physical_block(u32::try_from(logical_block).map_err(|_| Errno::EFBIG)?);
        if physical_block == 0 {
            // A read-only executable mapping must not allocate an ext4 block
            // merely because a sparse-file page is faulted in.
            return Ok(None);
        }
        crate::fs::SHARED_PAGE_CACHE_MANAGER
            .get_page_cache(
                self.inode_id as u64,
                logical_block,
                physical_block as u64,
                self.fs.block_dev.clone(),
                None,
            )
            .map(Some)
    }
}
