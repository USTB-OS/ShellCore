//! 目录流与打开文件共享生命周期。目录偏移由 OSInode 的同一把锁保护。
use super::{
    dir_entry::{append_dirent_record, dirent_type_from_mode},
    Dentry,
};
use crate::syscall::errno::Errno;
use alloc::{boxed::Box, string::String, sync::Arc};

/// 普通文件只占用一个指针，首次遍历时才创建挂载快照。
#[derive(Default)]
pub(super) struct DirectoryStream(Option<Box<DirentOverlayCursor>>);

impl DirectoryStream {
    pub(super) fn read(
        &mut self,
        entry: &Arc<Dentry>,
        offset: &mut usize,
        buf: &mut [u8],
    ) -> Result<usize, Errno> {
        let cursor = self.0.get_or_insert_with(|| {
            let mounted = {
                let _guard = entry.namespace_lock.lock();
                entry.mounted_children_with_names_snapshot()
            };
            Box::new(DirentOverlayCursor::new(mounted))
        });
        cursor.read(entry, offset, buf)
    }

    /// 挂载项与底层目录使用不同的游标，合并后的目录只支持回绕。
    pub(super) fn seek(&mut self, entry: &Dentry, offset: usize) -> Result<(), Errno> {
        if offset != 0
            && entry.inode.get_stat().permissions().mode.is_dir()
            && (self
                .0
                .as_ref()
                .is_some_and(|cursor| !cursor.mounted_children.is_empty())
                || !entry.mounted_children.lock().is_empty())
        {
            return Err(Errno::EINVAL);
        }
        self.0 = None;
        Ok(())
    }
}

/// Per-open-directory enumeration state. The mount snapshot makes one
/// `getdents` stream internally consistent even if the namespace changes
/// while userspace is draining it.
struct DirentOverlayCursor {
    mounted_children: alloc::vec::Vec<(String, Arc<Dentry>)>,
    /// A lower record with this name has already been rewritten to represent
    /// the mount, so it must not be appended again after lower enumeration.
    shadowed: alloc::vec::Vec<bool>,
    lower_done: bool,
    mounted_offset: usize,
}

impl DirentOverlayCursor {
    fn new(mounted_children: alloc::vec::Vec<(String, Arc<Dentry>)>) -> Self {
        Self {
            shadowed: alloc::vec![false; mounted_children.len()],
            mounted_children,
            lower_done: false,
            mounted_offset: 0,
        }
    }
}
/// Validate packed linux_dirent64-compatible records produced by a lower
/// filesystem. The caller must not advance its cursor before this succeeds.
fn validate_dirent_records(buf: &[u8], byte_len: usize) -> bool {
    let Some(mut data) = buf.get(..byte_len) else {
        return false;
    };
    while !data.is_empty() {
        let Some(entry) = super::dir_entry::DirEntry::parse(data) else {
            return false;
        };
        data = &data[entry.len..];
    }
    true
}

/// Replace lower records masked by a mounted child in place. Keeping the
/// lower record's name, reclen, and next cookie preserves enumeration order
/// and avoids a duplicate mount entry at the end of the directory stream.
fn overlay_mounted_dirent_records(
    buf: &mut [u8],
    byte_len: usize,
    mounted_children: &[(String, Arc<Dentry>)],
    shadowed: &mut [bool],
) {
    let mut offset = 0usize;
    while offset < byte_len {
        let entry = super::dir_entry::DirEntry::parse(&buf[offset..byte_len])
            .expect("validated directory record");
        let end = offset + entry.len;
        if let Some(index) = mounted_children
            .iter()
            .position(|(name, _)| name.as_bytes() == entry.name)
        {
            let stat = mounted_children[index].1.inode.get_stat();
            buf[offset..offset + 8].copy_from_slice(&stat.ino.to_ne_bytes());
            buf[offset + 18] = dirent_type_from_mode(stat.mode);
            shadowed[index] = true;
        }
        offset = end;
    }
}

impl DirentOverlayCursor {
    fn read(&mut self, entry: &Dentry, offset: &mut usize, buf: &mut [u8]) -> Result<usize, Errno> {
        let mut buf_offset = 0usize;
        if !self.lower_done {
            // Do not publish a new lower cursor until the packed result is
            // fully validated. A malformed lower implementation cannot make
            // us silently skip records on the next call.
            let mut next_offset = *offset;
            let read_bytes = entry.inode.getdents(&mut next_offset, buf)?;
            if !validate_dirent_records(buf, read_bytes) {
                return Err(Errno::EIO);
            }

            if read_bytes != 0 {
                overlay_mounted_dirent_records(
                    buf,
                    read_bytes,
                    &self.mounted_children,
                    &mut self.shadowed,
                );
                *offset = next_offset;
                buf_offset = read_bytes;

                // Ext4 exposes a byte-size end marker. Zero-size virtual
                // directories use opaque entry-index cookies, so only a
                // following zero-byte read confirms their lower EOF.
                let lower_size = entry.inode.get_size();
                if lower_size == 0 || next_offset < lower_size {
                    return Ok(buf_offset);
                }
                self.lower_done = true;
            } else {
                let lower_size = entry.inode.get_size();
                // A zero-sized userspace buffer can make ext4 return zero
                // without advancing. It is not lower EOF and must not expose
                // mounts ahead of lower entries.
                if lower_size != 0 && next_offset < lower_size && next_offset == *offset {
                    return Ok(0);
                }
                *offset = next_offset;
                self.lower_done = true;
            }
        }

        let lower_size = entry.inode.get_size();
        while self.mounted_offset < self.mounted_children.len() {
            let mount_index = self.mounted_offset;
            if self.shadowed[mount_index] {
                self.mounted_offset += 1;
                continue;
            }

            let (name, child) = &self.mounted_children[mount_index];
            let stat = child.inode.get_stat();
            let next_offset = lower_size.saturating_add(mount_index).saturating_add(1) as i64;
            let Some(written) = append_dirent_record(
                buf,
                buf_offset,
                stat.ino,
                next_offset,
                dirent_type_from_mode(stat.mode),
                name.as_bytes(),
            ) else {
                break;
            };
            buf_offset += written;
            self.mounted_offset += 1;
        }

        if buf_offset == 0 && self.mounted_offset < self.mounted_children.len() {
            Err(Errno::EINVAL)
        } else {
            Ok(buf_offset)
        }
    }
}
