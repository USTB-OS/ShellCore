mod allocation;
mod journal;
use super::ext4inode::EXT4_EXTENTS_FL;
use super::*;
use alloc::collections::BTreeMap;
use alloc::sync::{Arc, Weak};
use alloc::vec::Vec;
use spin::Mutex;

#[allow(dead_code)]
pub struct Ext4FS {
    pub block_dev: Arc<dyn BlockDevice>,
    pub superblock: Ext4SuperBlock,
    pub block_groups: Vec<Arc<Mutex<Ext4Group>>>,
    /// Serialize allocation and raw metadata updates.  ext4 metadata is a
    /// cross-block transaction even when this implementation has no journal.
    pub metadata_lock: Mutex<()>,
    /// inode 缓存表：ino -> Weak<Ext4Inode>
    ///
    /// 从磁盘读取 inode 前先查表；
    /// 从磁盘中读取一个 inode 时，会将其注册（缓存）到表中；
    /// 后续访问时，若缓存中存在则直接使用。
    /// 所有已注册表项不应当被主动删除。
    pub inodes: Mutex<BTreeMap<u32, Weak<Ext4Inode>>>,
}

impl Ext4FS {
    pub fn open(block_dev: Arc<dyn BlockDevice>) -> Self {
        let superblock = Ext4SuperBlock::new(Ext4SuperBlockDisk::new(block_dev.clone()));
        if superblock.has_bigalloc() {
            panic!("[ext4] bigalloc filesystems are not supported for writable mounts");
        }
        if superblock.block_size as usize != BLOCK_SZ {
            panic!(
                "[ext4] unsupported block size {}; this driver requires {}",
                superblock.block_size, BLOCK_SZ,
            );
        }
        if superblock.incompat_features & 0x0010 != 0 {
            panic!("[ext4] META_BG filesystems are not supported for writable mounts");
        }
        let group_num = superblock.group_num();
        let mut block_groups = Vec::new();

        let desc_size = superblock.desc_size as usize;
        if desc_size < 32 || desc_size > BLOCK_SZ || BLOCK_SZ % desc_size != 0 {
            panic!("[ext4] unsupported group descriptor size {}", desc_size);
        }
        // 组描述符表可能跨多个块，全部读入内核缓冲区再解析
        let desc_blocks = (group_num as usize * desc_size + BLOCK_SZ - 1) / BLOCK_SZ;
        let mut buf = alloc::vec![0u8; desc_blocks * BLOCK_SZ];
        let gdt_start_block = superblock.first_data_block as usize + 1;
        for b in 0..desc_blocks {
            block_dev.read_block(
                gdt_start_block + b,
                &mut buf[b * BLOCK_SZ..(b + 1) * BLOCK_SZ],
            );
        }

        for i in 0..group_num {
            let offset = i as usize * desc_size;
            let group = Ext4Group::new(i, &buf[offset..offset + desc_size]);
            debug!(
                "[Ext4] Group {}: block_bitmap={}, inode_bitmap={}, inode_table={}, free_blocks={}",
                i,
                group.block_bitmap_id,
                group.inode_bitmap_id,
                group.inode_table_id,
                group.free_blocks_count
            );
            block_groups.push(Arc::new(Mutex::new(group)));
        }

        let mut fs = Self {
            block_dev,
            superblock,
            block_groups,
            metadata_lock: Mutex::new(()),
            inodes: Mutex::new(BTreeMap::new()),
        };
        if fs.superblock.needs_recovery() {
            warn!(
                "[ext4] journal recovery requested; mounting from primary metadata and discarding unreplayed JBD2 transactions"
            );
            fs.discard_unreplayed_journal();
        }
        fs
    }

    pub fn get_inode_pos(&self, inode_id: u32) -> (u32, usize) {
        // 获取参数
        let inode_size = self.superblock.inode_size;
        let inodes_per_group = self.superblock.inodes_per_group;
        let block_size = self.superblock.block_size;
        // 计算块组号和组内索引
        let group_idx = (inode_id - 1) / inodes_per_group; //组号（节点x在第几个块组）
        let inode_idx = (inode_id - 1) % inodes_per_group; //组内偏移（节点x在该块组所有节点中排第几个）

        let group = self.block_groups[group_idx as usize].lock(); //获取块组
        let inode_table_start = group.inode_table_id; //获取 inode 表起始块号 注意：这里不是组内偏移，而是全局块号

        let byte_offset = (inode_idx as u32) * inode_size; //计算 inode 在 inode 表中的字节偏移
        let block_offset = byte_offset / block_size; //计算 inode 所在的块偏移，即第几个块
        let offset_in_block = byte_offset % block_size; //计算 inode 在块内的偏移

        (inode_table_start + block_offset, offset_in_block as usize)
    }
    pub fn get_disk_inode(&self, inode_id: u32) -> Ext4InodeDisk {
        let (block_id, offset) = self.get_inode_pos(inode_id);
        block_read(&self.block_dev, block_id as usize, offset)
    }
    /// 获取 inode 对象，若缓存中不存在则从磁盘读取并创建新对象
    pub fn get_inode(self: &Arc<Self>, inode_id: u32) -> Arc<Ext4Inode> {
        let mut inodes = self.inodes.lock();
        // 命中缓存：所有引用者共享同一个 Arc，Arc 引用计数即该 ino 的内存引用数
        if let Some(arc) = inodes.get(&inode_id).and_then(|w| w.upgrade()) {
            return arc;
        }
        // 缓存缺失或 Weak 已失效：在锁内固定 inode-table 页并重建，
        // 避免并发 miss 产生重复对象。
        let arc = Arc::new(Ext4Inode::new(inode_id, self.clone(), None));
        inodes.insert(inode_id, Arc::downgrade(&arc));
        arc
    }

    pub fn decrease_link_count(self: &Arc<Self>, inode_id: u32) -> u16 {
        block_modify_inode(self, inode_id, |disk_inode: &mut Ext4InodeDisk| {
            if disk_inode.i_links_count > 0 {
                disk_inode.i_links_count -= 1;
            }
        });
        self.get_disk_inode(inode_id).i_links_count
    }

    pub fn adjust_link_count(self: &Arc<Self>, inode_id: u32, delta: i16) {
        block_modify_inode(self, inode_id, |disk_inode: &mut Ext4InodeDisk| {
            if delta >= 0 {
                disk_inode.i_links_count = disk_inode.i_links_count.saturating_add(delta as u16);
            } else {
                disk_inode.i_links_count = disk_inode.i_links_count.saturating_sub((-delta) as u16);
            }
        });
    }
}
