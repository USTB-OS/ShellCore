use super::Metadata;
use crate::auth::PermStat;
use crate::fs::{InodeDirectory, InodeMetadata, InodePages, Stat, TimeSpec, VfsInode};
use crate::syscall::errno::Errno;
use crate::{
    mm::{frame_alloc, FrameTracker, PageSize::Page4K},
    PAGE_SIZE,
};
use alloc::{collections::BTreeMap, sync::Arc};
use spin::Mutex;

/// 临时文件inode
pub struct TmpfsFileInode {
    pages: Mutex<BTreeMap<usize, FrameTracker>>,
    size: Mutex<usize>,
    stat: Metadata,
}

impl TmpfsFileInode {
    pub fn new(mode: u32) -> Self {
        Self::with_size(mode, 0)
    }

    pub(crate) fn with_size(mode: u32, size: usize) -> Self {
        let file_type = mode & 0o170000;
        let full_mode = if file_type == 0 {
            0o100000 | (mode & 0o7777)
        } else {
            file_type | (mode & 0o7777)
        };
        Self {
            pages: Mutex::new(BTreeMap::new()),
            size: Mutex::new(size),
            stat: Metadata::new(full_mode, 1, 4096),
        }
    }

    fn page_for_write(
        pages: &mut BTreeMap<usize, FrameTracker>,
        index: usize,
    ) -> Option<&FrameTracker> {
        use alloc::collections::btree_map::Entry;
        Some(match pages.entry(index) {
            Entry::Occupied(entry) => entry.into_mut(),
            Entry::Vacant(entry) => entry.insert(frame_alloc(Page4K)?),
        })
    }

    pub fn new_with_data(data: &[u8]) -> Self {
        let inode = Self::new(0o777);
        assert_eq!(
            inode.write_at(0, data),
            Ok(data.len()),
            "incomplete tmpfs boot file"
        );
        inode
    }
}

impl VfsInode for TmpfsFileInode {
    fn read_at(&self, offset: usize, buf: &mut [u8]) -> Result<usize, Errno> {
        let size = *self.size.lock();
        if offset >= size {
            return Ok(0);
        }
        let read_len = core::cmp::min(buf.len(), size - offset);

        let pages = self.pages.lock();
        let mut current_offset = offset;
        let mut buf_idx = 0;

        while buf_idx < read_len {
            let page_idx = current_offset / PAGE_SIZE;
            let page_inner_offset = current_offset % PAGE_SIZE;
            let bytes_to_read = core::cmp::min(read_len - buf_idx, PAGE_SIZE - page_inner_offset);

            if let Some(frame) = pages.get(&page_idx) {
                let src =
                    &frame.get_bytes_array()[page_inner_offset..page_inner_offset + bytes_to_read];
                buf[buf_idx..buf_idx + bytes_to_read].copy_from_slice(src);
            } else {
                // 稀疏文件未分配页则填 0
                buf[buf_idx..buf_idx + bytes_to_read].fill(0);
            }

            current_offset += bytes_to_read;
            buf_idx += bytes_to_read;
        }
        Ok(read_len)
    }
    // 2. 适配页缓存的文件写入（支持动态自动扩容分配物理页）
    fn write_at(&self, offset: usize, buf: &[u8]) -> Result<usize, Errno> {
        if buf.is_empty() {
            return Ok(0);
        }
        offset.checked_add(buf.len()).ok_or(Errno::EFBIG)?;
        let mut size = self.size.lock();
        let mut pages = self.pages.lock();
        let mut written = 0;
        while written < buf.len() {
            let pos = offset + written;
            let start = pos % PAGE_SIZE;
            let n = (buf.len() - written).min(PAGE_SIZE - start);
            let Some(frame) = Self::page_for_write(&mut pages, pos / PAGE_SIZE) else {
                if written == 0 {
                    return Err(Errno::ENOMEM);
                }
                break;
            };
            frame.get_bytes_array()[start..start + n].copy_from_slice(&buf[written..written + n]);
            written += n;
        }
        *size = (*size).max(offset + written);
        Ok(written)
    }
    fn truncate(&self, len: usize) -> Result<(), Errno> {
        let mut size = self.size.lock();
        let mut pages = self.pages.lock();
        let old_size = *size;
        // 更新大小信息
        *size = len;

        if len < old_size {
            // 收缩：释放超出部分的物理页
            let new_end_page = len.div_ceil(PAGE_SIZE);
            if len % PAGE_SIZE != 0 {
                if let Some(page) = pages.get(&(len / PAGE_SIZE)) {
                    page.get_bytes_array()[len % PAGE_SIZE..].fill(0);
                }
            }
            pages.retain(|&page_idx, _| page_idx < new_end_page);
        }
        // 扩张：tmpfs 用惰性分配策略，跳过
        Ok(())
    }
}

impl InodeMetadata for TmpfsFileInode {
    fn get_size(&self) -> usize {
        *self.size.lock()
    }
    fn ino(&self) -> u64 {
        self.stat.ino()
    }
    fn get_stat(&self) -> Stat {
        let file_size = self.get_size() as i64;
        let mut stat = self.stat.snapshot();
        stat.size = file_size;
        stat.blocks = (file_size + 511) / 512;
        stat
    }
    fn set_perm(&self, perm: PermStat) -> Result<(), Errno> {
        self.stat.set_perm(perm);
        Ok(())
    }
    fn set_time(&self, atime: &TimeSpec, mtime: &TimeSpec) -> Result<(), Errno> {
        self.stat.set_time(atime, mtime);
        Ok(())
    }
}

impl InodeDirectory for TmpfsFileInode {}

impl InodePages for TmpfsFileInode {
    fn get_shared_page(&self, page_offset: usize) -> Result<Arc<crate::fs::PageCache>, Errno> {
        let mut frames = self.pages.lock();
        // 如果 mmap 映射的页超出了当前文件大小，Linux 允许直接分配空白页给它
        let frame = Self::page_for_write(&mut frames, page_offset).ok_or(Errno::ENOMEM)?;
        let page_cache = crate::fs::PageCache::from_frame(frame.clone());
        Ok(Arc::new(page_cache))
    }
    fn get_file_page(
        &self,
        page_offset: usize,
    ) -> Result<Option<Arc<crate::fs::PageCache>>, Errno> {
        let frame = self.pages.lock().get(&page_offset).cloned();
        Ok(frame.map(|frame| Arc::new(crate::fs::PageCache::from_frame(frame))))
    }
}
