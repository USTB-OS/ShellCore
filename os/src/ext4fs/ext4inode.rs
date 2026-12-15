mod directory;
mod extents;
mod truncate;
use super::{checksum, ext4::Ext4FS, ext4_dir_entry::Ext4DirEntry, get_block_cache};
use crate::drivers::block::cache::PageCache;
use crate::errno::Errno;
use crate::ext4fs::BLOCK_SZ;
use crate::fs::VfsInode;
use alloc::string::String;
use alloc::vec;
use alloc::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
    vec::Vec,
};
use core::sync::atomic::{AtomicU64, Ordering};
use spin::Mutex;
use xmas_elf::header;
use zerocopy::{FromBytes, Immutable, IntoBytes, KnownLayout};

use core::arch::asm;

#[repr(C, packed)]
#[derive(Debug, Clone, Copy)]
pub struct Ext4InodeDisk {
    pub i_mode: u16,        // File mode
    pub i_uid: u16,         // Low 16 bits of Owner Uid
    pub i_size_lo: u32,     // Size in bytes
    pub i_atime: u32,       // Access time
    pub i_ctime: u32,       // Creation time
    pub i_mtime: u32,       // Modification time
    pub i_dtime: u32,       // Deletion Time
    pub i_gid: u16,         // Low 16 bits of Group Id
    pub i_links_count: u16, // Links count
    pub i_blocks_lo: u32,   // Blocks count
    pub i_flags: u32,       // File flags
    pub l_i_osd1: u32,
    // 定义为u8数组便于后续的引用（否则会导致对齐问题）
    pub i_block: [u8; 60],  // Pointers to blocks
    pub i_generation: u32,  // File version (for NFS)
    pub i_file_acl_lo: u32, // File ACL
    pub i_size_high: u32,
    pub i_obso_faddr: u32,
    pub l_i_osd2: [u8; 12],
}

/// The directory index is deliberately a positive cache: a miss still falls
/// back to ext4's on-disk directory scan, so it cannot turn a later create
/// into a stale ENOENT.  A directory may have arbitrarily many entries, but
/// keeping every name for every live inode is not acceptable in the kernel.
/// Clearing at the bound is simple, deterministic, and releases all retained
/// name storage before starting the next cache epoch.
const EXT4_DIR_LOOKUP_CACHE_CAPACITY: usize = 2048;

#[derive(Clone, Copy)]
struct CachedDirEntry {
    inode_id: u32,
    file_type: u8,
}

struct DirLookupCache {
    /// Advanced after a directory mutation commits. Readers capture it before
    /// scanning and only publish entries while it still matches, preventing a
    /// concurrent getdents/find scan from repopulating invalidated entries.
    generation: u64,
    entries: BTreeMap<Vec<u8>, CachedDirEntry>,
}

impl DirLookupCache {
    fn new() -> Self {
        Self {
            generation: 0,
            entries: BTreeMap::new(),
        }
    }

    fn remember(&mut self, name: &[u8], inode_id: u32, file_type: u8) {
        if name.is_empty() {
            return;
        }

        if let Some(entry) = self.entries.get_mut(name) {
            *entry = CachedDirEntry {
                inode_id,
                file_type,
            };
            return;
        }

        if self.entries.len() >= EXT4_DIR_LOOKUP_CACHE_CAPACITY {
            self.entries.clear();
        }
        self.entries.insert(
            name.to_vec(),
            CachedDirEntry {
                inode_id,
                file_type,
            },
        );
    }
}

#[repr(C, packed)]
#[derive(Debug, Clone, Copy, FromBytes, Immutable, KnownLayout, IntoBytes)]
pub struct Ext4ExtentHeader {
    pub eh_magic: u16,      // 魔数 0xF30A
    pub eh_entries: u16,    // 当前节点中的有效条目数
    pub eh_max: u16,        // 本节点最多能容纳的条目数
    pub eh_depth: u16,      // 树的深度（0 = 叶子节点）
    pub eh_generation: u32, // 版本号
}
/// Ext4 Extent 叶子节点条目 (12 bytes)
/// 定义了一个连续物理块区间的映射关系
#[repr(C, packed)]
#[derive(Debug, Clone, Copy, FromBytes, Immutable, KnownLayout, IntoBytes)]
pub struct Ext4ExtentLeaf {
    pub ee_block: u32,    // 该 extent 覆盖的首个逻辑块号
    pub ee_len: u16,      // 覆盖的块数（>32768 表示未初始化）
    pub ee_start_hi: u16, // 物理块号的高 16 位
    pub ee_start_lo: u32, // 物理块号的低 32 位
}
impl Ext4ExtentLeaf {
    /// 返回实际块数（去掉未初始化标记位）
    pub fn actual_len(&self) -> u32 {
        if self.ee_len > 32768 {
            (self.ee_len - 32768) as u32
        } else {
            self.ee_len as u32
        }
    }

    /// 起始物理块号（48 位）
    pub fn start_phys(&self) -> u64 {
        ((self.ee_start_hi as u64) << 32) | (self.ee_start_lo as u64)
    }

    /// 物理结束位置（不含）
    pub fn phys_end(&self) -> u64 {
        self.start_phys() + self.actual_len() as u64
    }

    /// 逻辑结束位置（不含）
    pub fn logical_end(&self) -> u32 {
        self.ee_block + self.actual_len()
    }

    /// 序列化为 12 字节数组（小端），可直接写回 i_block
    pub fn to_bytes(&self) -> [u8; 12] {
        let mut buf = [0u8; 12];
        buf[0..4].copy_from_slice(&self.ee_block.to_le_bytes());
        buf[4..6].copy_from_slice(&self.ee_len.to_le_bytes());
        buf[6..8].copy_from_slice(&self.ee_start_hi.to_le_bytes());
        buf[8..12].copy_from_slice(&self.ee_start_lo.to_le_bytes());
        buf
    }
}
/// Ext4 Extent 索引节点条目 (12 bytes)
/// 指向下一层级的 extent 节点块
#[repr(C, packed)]
#[derive(Debug, Clone, Copy, FromBytes, Immutable, KnownLayout, IntoBytes)]
pub struct Ext4ExtentIndex {
    pub ei_block: u32,   // 该索引覆盖的首个逻辑块号
    pub ei_leaf_lo: u32, // 下一级节点物理块号的低 32 位
    pub ei_leaf_hi: u16, // 下一级节点物理块号的高 16 位
    pub ei_unused: u16,  // 未使用（填充）
}
impl Ext4ExtentIndex {
    /// 下一级节点的物理块号（48 位）
    pub fn leaf_phys(&self) -> u64 {
        ((self.ei_leaf_hi as u64) << 32) | (self.ei_leaf_lo as u64)
    }
}

#[repr(C, packed)]
#[derive(Debug, Clone, Copy, FromBytes, Immutable, KnownLayout, IntoBytes)]
struct Ext4ExtentEntry {
    pub _bytes: [u8; 12],
}

impl Ext4InodeDisk {
    pub fn is_dir(&self) -> bool {
        self.i_mode & 0xF000 == 0x4000
    }

    pub fn is_file(&self) -> bool {
        self.i_mode & 0xF000 == 0x8000
    }

    pub fn size(&self) -> u64 {
        ((self.i_size_high as u64) << 32) | (self.i_size_lo as u64)
    }

    fn uses_inline_symlink_storage(&self, size: u64) -> bool {
        self.i_mode & 0xF000 == 0xA000 && size <= self.i_block.len() as u64 && self.i_blocks_lo == 0
    }
}

/// 活跃 inode 持有其磁盘记录所在的 inode-table 页，阻止该页被淘汰。
/// 只有持有页锁时，才能临时借用页内的磁盘 inode 记录。
struct PinnedDiskInode {
    page: Arc<PageCache>,
    offset: usize,
}

pub struct Ext4Inode {
    /// Inode 编号
    pub inode_id: u32,
    /// 文件大小快照；写者在更新磁盘 inode 后发布，读者无需获取 inode 页锁。
    size: AtomicU64,
    /// 写入锁：原子化文件内容的写入操作，避免多个线程同时修改文件数据
    pub write_lock: Mutex<()>,
    /// 块映射锁：原子化逻辑块到物理块映射的查找、分配和删除操作
    pub block_map_lock: Mutex<()>,
    /// Serializes a whole directory read-modify-write operation.  The file
    /// write lock alone only protects the final write, leaving two directory
    /// scanners able to commit stale snapshots over each other.
    dir_mutation_lock: Mutex<()>,
    /// 被固定的 inode-table 页及 inode 在页内的字节偏移。
    disk_inode: PinnedDiskInode,
    /// inode 代数：记录创建时的磁盘代数，防止 ino 被释放并复用后，
    /// 失效的旧对象误释放新文件
    generation: u32,
    /// 块设备
    pub fs: Arc<Ext4FS>,
    /// 父目录 Inode 编号（可选）
    pub parent: Option<u32>,
    /// A bounded, byte-exact cache for names recently enumerated or looked up
    /// in this directory.  ext4 filenames are byte strings, not Rust strings.
    dir_lookup_cache: Mutex<DirLookupCache>,
}

pub const EXT4_EXTENTS_FL: u32 = 0x80000;
pub const EXT4_INDEX_FL: u32 = 0x1000;

impl Ext4Inode {
    const EXT4_FEATURE_RO_COMPAT_METADATA_CSUM: u32 = 0x0400;
    fn ext4_checksum_seed(&self) -> u32 {
        self.fs.superblock.metadata_checksum_seed()
    }

    pub fn new(inode_id: u32, fs: Arc<Ext4FS>, parent: Option<u32>) -> Self {
        let (inode_table_block, inode_offset) = fs.get_inode_pos(inode_id);
        let inode_page = get_block_cache(inode_table_block as usize, fs.block_dev.clone());
        let (size, generation) = {
            let page = inode_page.lock();
            let disk_inode = page.get_ref::<Ext4InodeDisk>(inode_offset);
            (disk_inode.size(), disk_inode.i_generation)
        };
        Self {
            inode_id,
            size: AtomicU64::new(size),
            write_lock: Mutex::new(()),
            block_map_lock: Mutex::new(()),
            dir_mutation_lock: Mutex::new(()),
            disk_inode: PinnedDiskInode {
                page: inode_page,
                offset: inode_offset,
            },
            generation,
            fs,
            parent,
            dir_lookup_cache: Mutex::new(DirLookupCache::new()),
        }
    }

    /// 在固定的 inode-table 页锁保护下直接读取磁盘 inode。
    pub(crate) fn with_disk_inode<R>(&self, f: impl FnOnce(&Ext4InodeDisk) -> R) -> R {
        let page = self.disk_inode.page.lock();
        f(page.get_ref::<Ext4InodeDisk>(self.disk_inode.offset))
    }

    /// 在固定页锁保护下，原子完成磁盘 inode、校验和、脏页状态及大小快照更新。
    pub(crate) fn modify_disk_inode(&self, f: impl FnOnce(&mut Ext4InodeDisk)) {
        let mut page = self.disk_inode.page.lock();
        let inode_size = self.fs.superblock.inode_size as usize;
        let offset = self.disk_inode.offset;
        let raw_inode = &mut page.frame.get_bytes_array()[offset..offset + inode_size];
        let (old_size, new_size) = {
            let disk_inode = unsafe { &mut *(raw_inode.as_mut_ptr() as *mut Ext4InodeDisk) };
            let old_size = disk_inode.size();
            f(disk_inode);
            (old_size, disk_inode.size())
        };
        if self.fs.superblock.has_metadata_csum() {
            let _ =
                checksum::set_inode_checksum(self.ext4_checksum_seed(), self.inode_id, raw_inode);
        }
        page.dirty = true;
        page.state = crate::drivers::block::cache::CacheState::Dirty;
        if new_size != old_size {
            self.size.store(new_size, Ordering::Release);
        }
    }

    /// 获取已发布的文件大小快照；与写者的 Release 发布配对。
    pub(crate) fn size_snapshot(&self) -> u64 {
        self.size.load(Ordering::Acquire)
    }

    /// 定义一个高层接口，专门用于解析目录项
    pub fn is_dir(&self) -> bool {
        self.with_disk_inode(Ext4InodeDisk::is_dir)
    }

    pub fn is_file(&self) -> bool {
        self.with_disk_inode(Ext4InodeDisk::is_file)
    }

    pub fn is_symlink(&self) -> bool {
        self.with_disk_inode(|disk_inode| disk_inode.i_mode & 0xF000 == 0xA000)
    }

    /// 内联符号链接直接将目标保存在 `i_block` 中；仅凭长度无法判断，
    /// 因为已有 ext4 镜像中的短符号链接也可能使用数据块存储。
    pub(crate) fn is_fast_symlink(&self) -> bool {
        self.with_disk_inode(|disk_inode| {
            disk_inode.uses_inline_symlink_storage(self.size_snapshot())
        })
    }

    pub(crate) fn can_write_fast_symlink(&self, end: usize) -> bool {
        self.with_disk_inode(|disk_inode| {
            disk_inode.uses_inline_symlink_storage(self.size_snapshot())
                && end <= disk_inode.i_block.len()
        })
    }

    pub(crate) fn read_fast_symlink_at(&self, offset: usize, buf: &mut [u8]) -> usize {
        self.with_disk_inode(|disk_inode| {
            let link_len = self.size_snapshot() as usize;
            if offset >= link_len {
                return 0;
            }
            let read_end = core::cmp::min(link_len, disk_inode.i_block.len());
            if offset >= read_end {
                return 0;
            }
            let read_len = core::cmp::min(buf.len(), read_end - offset);
            buf[..read_len].copy_from_slice(&disk_inode.i_block[offset..offset + read_len]);
            read_len
        })
    }

    /// 仅内联符号链接可绕过文件页缓存，调用方持有 write_lock。
    pub(super) fn write_fast_symlink(&self, offset: usize, buf: &[u8]) -> usize {
        let end = offset + buf.len();
        let old_size = self.size_snapshot() as usize;
        self.modify_disk_inode(|disk_inode| {
            disk_inode.i_block[offset..end].copy_from_slice(buf);
            if end > old_size {
                disk_inode.i_size_lo = end as u32;
                disk_inode.i_size_high = 0;
            }
        });
        buf.len()
    }
}

impl Drop for Ext4Inode {
    fn drop(&mut self) {
        // 在 inode 缓存（ino -> Weak）下，本对象是全局唯一的，因此 drop 一定发生在
        // 最后一个引用释放时。此时只有当磁盘链接数已经为 0（unlink/rmdir/rename-over）
        // 且该磁盘 inode 仍属于本对象创建时的代数时才真正回收：
        // - 链接数不为 0：文件仍被目录引用，不能释放；
        // - 代数不匹配：同一 ino 已经被释放并重新分配（或已被另一个对象回收），
        //   失效的旧对象不能释放新文件，也不能重复归还位图。
        let (links, generation, inline_symlink) = self.with_disk_inode(|disk_inode| {
            (
                disk_inode.i_links_count,
                disk_inode.i_generation,
                disk_inode.uses_inline_symlink_storage(self.size_snapshot()),
            )
        });
        if links != 0 || generation != self.generation {
            return;
        }

        // 内联符号链接将目标保存在 i_block 中，不占用数据块；不能对它执行
        // truncate，否则目标文本会被误当作块号解析。
        if !inline_symlink {
            // 释放全部数据块并清空 extent 树（i_size / i_blocks 一并归零）
            if self.truncate(0).is_err() {
                // Do not return the inode bitmap slot while its data blocks
                // are still owned.  Leaving a zero-link inode is recoverable
                // by fsck; freeing it here would create allocated blocks with
                // no owning inode and can turn a failed cleanup into damage.
                warn!(
                    "[ext4] retaining zero-link inode {} after failed truncate",
                    self.inode_id
                );
                return;
            }
        }
        info!(
            "Ext4Inode::drop: ino={} links=0, releasing data blocks and inode slot",
            self.inode_id
        );

        // Clear the inode before returning its bitmap slot.  A nonzero
        // i_dtime is overloaded by ext4 orphan handling; leaving a synthetic
        // value there makes e2fsck treat an already-freed inode as a corrupt
        // orphan-chain member.
        self.modify_disk_inode(|d| {
            d.i_dtime = 0;
            d.i_generation = d.i_generation.wrapping_add(1);
            d.i_mode = 0;
        });

        // 归还 inode 位图
        self.fs.dealloc_inode(self.inode_id);
    }
}
