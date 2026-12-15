use super::*;

impl InodeMetadata for Ext4Inode {
    fn get_size(&self) -> usize {
        self.size_snapshot() as usize
    }
    fn get_stat(&self) -> crate::fs::Stat {
        self.with_disk_inode(|disk_inode| crate::fs::Stat {
            dev: 0,
            ino: self.inode_id as u64,
            mode: disk_inode.i_mode as u32,
            nlink: disk_inode.i_links_count as u32,
            uid: disk_inode.i_uid as u32,
            gid: disk_inode.i_gid as u32,
            rdev: 0,
            size: self.size_snapshot() as i64,
            blksize: 512,
            blocks: disk_inode.i_blocks_lo as i64,
            atime_sec: disk_inode.i_atime as i64,
            mtime_sec: disk_inode.i_mtime as i64,
            ctime_sec: disk_inode.i_ctime as i64,
            ..Default::default()
        })
    }
    fn ino(&self) -> u64 {
        self.inode_id as u64
    }
    fn dec_link_count(&self) {
        self.fs.decrease_link_count(self.inode_id);
    }
    fn get_statx(&self) -> crate::fs::Statx {
        self.with_disk_inode(|disk_inode| crate::fs::Statx {
            stx_mask: 0,
            stx_blksize: 512,
            stx_attributes: 0,
            stx_nlink: disk_inode.i_links_count as u32,
            stx_uid: disk_inode.i_uid as u32,
            stx_gid: disk_inode.i_gid as u32,
            stx_mode: disk_inode.i_mode as u16,
            stx_ino: self.inode_id as u64,
            stx_size: self.size_snapshot(),
            stx_blocks: disk_inode.i_blocks_lo as u64,
            stx_attributes_mask: 0,
            stx_atime: crate::fs::StatxTimestamp {
                tv_sec: disk_inode.i_atime as i64,
                tv_nsec: 0, // ext4 Inode 没有 atime 的纳秒部分
                __reserved: 0,
            },
            stx_btime: crate::fs::StatxTimestamp {
                tv_sec: 0, // ext4 Inode 没有 btime
                tv_nsec: 0,
                __reserved: 0,
            },
            stx_ctime: crate::fs::StatxTimestamp {
                tv_sec: disk_inode.i_ctime as i64,
                tv_nsec: 0, // ext4 Inode 没有 ctime 的纳秒部分
                __reserved: 0,
            },
            stx_mtime: crate::fs::StatxTimestamp {
                tv_sec: disk_inode.i_mtime as i64,
                tv_nsec: 0, // ext4 Inode 没有 mtime 的纳秒部分
                __reserved: 0,
            },
            stx_rdev_major: 0,
            stx_rdev_minor: 0,
            stx_dev_major: 0,
            stx_dev_minor: 0,
            ..Default::default()
        })
    }
    fn set_perm(&self, perm: crate::auth::PermStat) -> Result<(), Errno> {
        self.modify_disk_inode(|disk_inode| {
            disk_inode.i_mode = perm.mode.bits() as u16;
            disk_inode.i_uid = perm.uid as u16;
            disk_inode.i_gid = perm.gid as u16;
        });
        Ok(())
    }
    fn set_time(&self, atime: &TimeSpec, mtime: &TimeSpec) -> Result<(), Errno> {
        self.modify_disk_inode(|disk_inode| {
            let old_atime = { disk_inode.i_atime };
            let old_mtime = { disk_inode.i_mtime };
            debug!("Ext4Inode::set_time: ino={}, old_atime={}, old_mtime={}, new_atime={}, new_mtime={}",
                self.inode_id, old_atime, old_mtime, atime.tv_sec, mtime.tv_sec);
            unsafe {
                core::ptr::addr_of_mut!(disk_inode.i_atime).write_unaligned(atime.tv_sec as u32);
                core::ptr::addr_of_mut!(disk_inode.i_mtime).write_unaligned(mtime.tv_sec as u32);
            }
        });
        Ok(())
    }
    fn statfs(&self) -> Statfs {
        // 拿到你定义的真实的超级块
        let sb = &self.fs.superblock;

        Statfs {
            f_type: 0xEF53,                   // Ext4 的标准魔数
            f_bsize: sb.block_size as u64,    // 动态获取块大小
            f_blocks: sb.total_blocks as u64, // 动态获取总块数

            // 临时设置为总块数的一半，实际应根据文件系统的使用情况计算
            f_bfree: (sb.total_blocks / 2) as u64,
            f_bavail: (sb.total_blocks / 2) as u64,

            f_files: sb.total_inodes as u64, // 动态获取总 Inode 数
            f_ffree: (sb.total_inodes / 2) as u64, // 同理，暂时给一半

            f_fsid: [0, 0],
            f_namelen: 255,
            f_frsize: sb.block_size as u64,
            f_flags: 0,
            f_spare: [0; 4],
        }
    }
}
