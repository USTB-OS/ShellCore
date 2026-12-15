//! linux_dirent64 记录的读写。名称长度可变，不能把缓冲区转换成固定大小的结构体。
pub(super) struct DirEntry<'a> {
    pub ino: u64,
    pub name: &'a [u8],
    pub len: usize,
}

impl<'a> DirEntry<'a> {
    pub fn parse(buf: &'a [u8]) -> Option<Self> {
        let len = u16::from_ne_bytes(buf.get(16..18)?.try_into().ok()?) as usize;
        if len < 20 || len % 8 != 0 {
            return None;
        }
        let names = buf.get(19..len)?;
        let end = names.iter().position(|&b| b == 0)?;
        Some(Self {
            ino: u64::from_ne_bytes(buf[..8].try_into().ok()?),
            name: &names[..end],
            len,
        })
    }
}

// 判断文件类型的函数，返回值对应 Linux dirent 结构体中的 d_type 字段
pub(super) fn dirent_type_from_mode(mode: u32) -> u8 {
    match mode & 0o170000 {
        0o010000 => 1,  // FIFO / named pipe -> DT_FIFO
        0o020000 => 2,  // character device -> DT_CHR
        0o040000 => 4,  // directory -> DT_DIR
        0o060000 => 6,  // block device -> DT_BLK
        0o100000 => 8,  // regular file -> DT_REG
        0o120000 => 10, // symbolic link -> DT_LNK
        0o140000 => 12, // Unix domain socket -> DT_SOCK
        _ => 0,
    }
}
// 把目录项写到用户缓冲区的函数，返回写了多少字节
pub(super) fn append_dirent_record(
    buf: &mut [u8],
    buf_offset: usize,
    inode_id: u64,
    next_offset: i64,
    d_type: u8,
    name_bytes: &[u8],
) -> Option<usize> {
    let name_len = name_bytes.len().min(255);
    let total_len = 19 + name_len + 1;
    let d_reclen = (total_len + 7) & !7;
    let end = buf_offset.checked_add(d_reclen)?;
    if end > buf.len() {
        return None;
    }

    buf[buf_offset..buf_offset + 8].copy_from_slice(&inode_id.to_ne_bytes());
    buf[buf_offset + 8..buf_offset + 16].copy_from_slice(&next_offset.to_ne_bytes());
    buf[buf_offset + 16..buf_offset + 18].copy_from_slice(&(d_reclen as u16).to_ne_bytes());
    buf[buf_offset + 18] = d_type;
    buf[buf_offset + 19..buf_offset + 19 + name_len].copy_from_slice(&name_bytes[..name_len]);
    buf[buf_offset + 19 + name_len..end].fill(0);
    Some(d_reclen)
}
