use crate::auth::{FileMode, PermStat};

/// 文件状态结构体 (musl riscv64 `struct stat` ABI)
#[repr(C)]
#[derive(zerocopy::IntoBytes, zerocopy::Immutable, Debug, Default, Clone, Copy)]
pub struct Stat {
    /// ID of device containing file
    pub dev: u64,
    /// inode number
    pub ino: u64,
    /// file type and mode
    pub mode: u32,
    /// number of hard links
    pub nlink: u32,
    /// user ID of owner
    pub uid: u32,
    /// group ID of owner
    pub gid: u32,
    /// device ID (if special file)
    pub rdev: u64,
    /// padding
    pub __pad: u64,
    /// total size, in bytes
    pub size: i64,
    /// blocksize for filesystem I/O
    pub blksize: i32,
    /// padding
    pub __pad2: i32,
    /// number of 512B blocks allocated
    pub blocks: i64,
    /// time of last access
    pub atime_sec: i64,
    /// time of last access (nanoseconds)
    pub atime_nsec: i64,
    /// time of last modification
    pub mtime_sec: i64,
    /// time of last modification (nanoseconds)
    pub mtime_nsec: i64,
    /// time of last status change
    pub ctime_sec: i64,
    /// time of last status change (nanoseconds)
    pub ctime_nsec: i64,
    /// padding (musl: unsigned __unused[2] = 8 bytes)
    pub __unused: [u32; 2],
}
#[repr(C)]
#[derive(zerocopy::IntoBytes, zerocopy::Immutable, Debug, Default, Clone, Copy)]
pub struct Statx {
    pub stx_mask: u32,
    pub stx_blksize: u32,
    pub stx_attributes: u64,
    pub stx_nlink: u32,
    pub stx_uid: u32,
    pub stx_gid: u32,
    pub stx_mode: u16, // 注意：statx 中 mode 是 u16
    pub __spare0: [u16; 1],
    pub stx_ino: u64,
    pub stx_size: u64,
    pub stx_blocks: u64,
    pub stx_attributes_mask: u64,
    pub stx_atime: StatxTimestamp,
    pub stx_btime: StatxTimestamp,
    pub stx_ctime: StatxTimestamp,
    pub stx_mtime: StatxTimestamp,
    pub stx_rdev_major: u32,
    pub stx_rdev_minor: u32,
    pub stx_dev_major: u32,
    pub stx_dev_minor: u32,
    pub __spare2: [u64; 14],
}

#[repr(C)]
#[derive(zerocopy::IntoBytes, zerocopy::Immutable, Debug, Default, Clone, Copy)]
pub struct StatxTimestamp {
    pub tv_sec: i64,
    pub tv_nsec: u32,
    pub __reserved: i32,
}

impl Stat {
    pub(crate) fn permissions(&self) -> PermStat {
        PermStat {
            mode: FileMode::from_bits_truncate(self.mode as u16),
            uid: self.uid,
            gid: self.gid,
        }
    }
}

pub fn stat_to_statx(stat: Stat) -> Statx {
    // Linux dev_t splits major and minor into low and extended fields.
    fn major(dev: u64) -> u32 {
        ((dev >> 8) & 0xfff | (dev >> 32) & 0xfffff000) as u32
    }
    fn minor(dev: u64) -> u32 {
        (dev & 0xff | (dev >> 12) & 0xffffff00) as u32
    }
    Statx {
        stx_mask: 0,
        stx_blksize: stat.blksize as u32,
        stx_attributes: 0,
        stx_nlink: stat.nlink,
        stx_uid: stat.uid,
        stx_gid: stat.gid,
        stx_mode: stat.mode as u16,
        __spare0: [0; 1],
        stx_ino: stat.ino,
        stx_size: stat.size as u64,
        stx_blocks: stat.blocks as u64,
        stx_attributes_mask: 0,
        stx_atime: StatxTimestamp {
            tv_sec: stat.atime_sec,
            tv_nsec: stat.atime_nsec as u32,
            __reserved: 0,
        },
        stx_btime: StatxTimestamp {
            tv_sec: 0,
            tv_nsec: 0,
            __reserved: 0,
        },
        stx_ctime: StatxTimestamp {
            tv_sec: stat.ctime_sec,
            tv_nsec: stat.ctime_nsec as u32,
            __reserved: 0,
        },
        stx_mtime: StatxTimestamp {
            tv_sec: stat.mtime_sec,
            tv_nsec: stat.mtime_nsec as u32,
            __reserved: 0,
        },
        stx_rdev_major: major(stat.rdev),
        stx_rdev_minor: minor(stat.rdev),
        stx_dev_major: major(stat.dev),
        stx_dev_minor: minor(stat.dev),
        __spare2: [0; 14],
    }
}

/// 文件系统容量和挂载属性的用户态 ABI。
#[repr(C)]
#[derive(zerocopy::IntoBytes, zerocopy::Immutable, Debug, Clone, Copy)]
pub struct Statfs {
    pub f_type: u64,       // 文件系统类型
    pub f_bsize: u64,      // 最佳传输块大小 (通常 4096)
    pub f_blocks: u64,     // 磁盘总块数
    pub f_bfree: u64,      // 剩余块数
    pub f_bavail: u64,     // 普通用户可用的剩余块数
    pub f_files: u64,      // 总 inode 节点数
    pub f_ffree: u64,      // 剩余 inode 节点数
    pub f_fsid: [u32; 2],  // 文件系统 ID
    pub f_namelen: u64,    // 最大文件名长度
    pub f_frsize: u64,     // 碎片大小
    pub f_flags: u64,      // 挂载标志
    pub f_spare: [u64; 4], // 保留字段
}
