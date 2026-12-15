use super::*;

impl Ext4Inode {
    pub fn update_dir_block_checksum_if_needed(&self, block_buf: &mut [u8]) {
        if !self.is_dir() {
            return;
        }
        if (self.fs.superblock.ro_compat_features & Self::EXT4_FEATURE_RO_COMPAT_METADATA_CSUM) == 0
        {
            return;
        }
        if block_buf.len() < BLOCK_SZ {
            return;
        }

        let tail_off = BLOCK_SZ - 12;
        let rec_len = u16::from_le_bytes([block_buf[tail_off + 4], block_buf[tail_off + 5]]);
        let reserved_zero2 = block_buf[tail_off + 6];
        let reserved_ft = block_buf[tail_off + 7];
        if rec_len != 12 || reserved_zero2 != 0 || reserved_ft != 0xDE {
            return;
        }

        // 清零 checksum 字段后重新计算，避免把旧值带入。
        block_buf[tail_off + 8..tail_off + 12].fill(0);

        let generation = self.with_disk_inode(|disk_inode| disk_inode.i_generation);
        let mut crc = self.ext4_checksum_seed();
        crc = checksum::crc32c(crc, &self.inode_id.to_le_bytes());
        crc = checksum::crc32c(crc, &generation.to_le_bytes());
        // ext4 dir block checksum covers bytes before the 12-byte fake tail.
        crc = checksum::crc32c(crc, &block_buf[..tail_off]);

        block_buf[tail_off + 8..tail_off + 12].copy_from_slice(&crc.to_le_bytes());
    }

    /// Return a cached positive directory lookup by raw filename bytes.
    pub(crate) fn cached_dir_entry(&self, name: &[u8]) -> Option<(u32, u8)> {
        if !self.is_dir() || name.is_empty() {
            return None;
        }
        self.dir_lookup_cache
            .lock()
            .entries
            .get(name)
            .map(|entry| (entry.inode_id, entry.file_type))
    }

    /// Capture the cache generation before an on-disk directory scan.
    pub(crate) fn dir_lookup_cache_generation(&self) -> u64 {
        self.dir_lookup_cache.lock().generation
    }

    /// Publish an entry only if no directory mutation occurred since `generation`.
    pub(crate) fn remember_dir_entry_if_current(
        &self,
        generation: u64,
        name: &[u8],
        inode_id: u32,
        file_type: u8,
    ) {
        if !self.is_dir() || name.is_empty() {
            return;
        }
        let mut cache = self.dir_lookup_cache.lock();
        if cache.generation == generation {
            cache.remember(name, inode_id, file_type);
        }
    }

    /// Drop all cached names after a directory mutation commits. Scans that
    /// started before this generation change cannot publish their old result.
    pub(crate) fn invalidate_dir_lookup_cache(&self) {
        if !self.is_dir() {
            return;
        }
        let mut cache = self.dir_lookup_cache.lock();
        cache.generation = cache.generation.wrapping_add(1);
        cache.entries.clear();
    }

    /// Commit a mutation and retain its newly valid positive entry.
    pub(crate) fn commit_dir_lookup_cache_entry(&self, name: &[u8], inode_id: u32, file_type: u8) {
        if !self.is_dir() {
            return;
        }
        let mut cache = self.dir_lookup_cache.lock();
        cache.generation = cache.generation.wrapping_add(1);
        cache.entries.clear();
        if !name.is_empty() {
            cache.remember(name, inode_id, file_type);
        }
    }

    /// Convert a shallow HTree directory to the ordinary linear layout before
    /// changing an entry.  The on-disk leaf blocks are already ordinary
    /// directory blocks; only logical block 0 contains dx metadata.  Clearing
    /// `EXT4_INDEX_FL` after normalizing that root makes Linux scan the same
    /// leaves linearly.
    ///
    /// We intentionally accept only depth-zero trees.  A deeper HTree has
    /// dx-node blocks which are not valid linear directory blocks, so treating
    /// it as linear would corrupt the namespace.
    fn prepare_directory_for_mutation(&self) -> bool {
        let (indexed, is_dir) = self.with_disk_inode(|disk_inode| {
            (disk_inode.i_flags & EXT4_INDEX_FL != 0, disk_inode.is_dir())
        });
        if !indexed {
            return true;
        }
        if !is_dir || self.size_snapshot() < BLOCK_SZ as u64 {
            return false;
        }

        let mut root = [0u8; BLOCK_SZ];
        if self.read_at(0, &mut root) != Ok(BLOCK_SZ) {
            return false;
        }

        let Some(dot) = Ext4DirEntry::from_bytes(&root) else {
            return false;
        };
        if dot.inode() == 0 || dot.name_bytes() != b"." || dot.rec_len() as usize != 12 {
            return false;
        }
        let dotdot_offset = dot.rec_len() as usize;
        let Some(dotdot) = Ext4DirEntry::from_bytes(&root[dotdot_offset..]) else {
            return false;
        };
        if dotdot.inode() == 0
            || dotdot.name_bytes() != b".."
            || dotdot.real_len() as usize != 12
            || dotdot_offset + dotdot.rec_len() as usize != BLOCK_SZ
        {
            return false;
        }

        // struct dx_root_info starts directly after the canonical `..` name.
        let dx_info_offset = dotdot_offset + dotdot.real_len() as usize;
        if dx_info_offset + 8 > BLOCK_SZ
            || root[dx_info_offset..dx_info_offset + 4] != [0, 0, 0, 0]
            || root[dx_info_offset + 5] != 8
            || root[dx_info_offset + 6] != 0
        {
            warn!(
                "[ext4] refusing indexed directory ino={} with unsupported HTree depth",
                self.inode_id
            );
            return false;
        }

        // An indexed root does not end in an `ext4_dir_entry_tail`: when
        // metadata checksums are enabled, it has a four-byte `dx_tail`
        // checksum at the very end instead.  The root will become an ordinary
        // directory block below, so replace that dx tail with the normal
        // twelve-byte directory tail instead of requiring one to exist.
        let tail_size = if self.fs.superblock.has_metadata_csum() {
            12
        } else {
            0
        };
        let tail_offset = BLOCK_SZ - tail_size;
        if dx_info_offset + 8 > tail_offset {
            return false;
        }

        let linear_dotdot_len = tail_offset - dotdot_offset;
        if linear_dotdot_len > u16::MAX as usize
            || !Ext4DirEntry::set_rec_len(&mut root[dotdot_offset..], linear_dotdot_len as u16)
        {
            return false;
        }
        // Retire the dx root payload rather than leaving it as directory-entry
        // slack.  The normal tail is re-created below when metadata_csum is on.
        root[dx_info_offset..tail_offset].fill(0);
        if tail_size != 0 {
            root[tail_offset..].fill(0);
            root[tail_offset + 4..tail_offset + 6].copy_from_slice(&12u16.to_le_bytes());
            root[tail_offset + 7] = 0xde;
            self.update_dir_block_checksum_if_needed(&mut root);
        }
        if self.write_at(0, &root) != Ok(BLOCK_SZ) {
            return false;
        }

        self.modify_disk_inode(|inode| {
            inode.i_flags &= !EXT4_INDEX_FL;
        });
        self.invalidate_dir_lookup_cache();
        true
    }

    pub fn add_dir_entry(&self, name: &str, inode_id: u32, file_type: u8) -> Result<(), Errno> {
        let _directory_guard = self.dir_mutation_lock.lock();
        if !self.prepare_directory_for_mutation() {
            return Err(Errno::EIO);
        }
        let file_size_bytes = self.size_snapshot() as usize;
        let name_bytes = name.as_bytes();
        let Some(needed_len) = Ext4DirEntry::record_len(name_bytes.len()) else {
            return Err(Errno::ENAMETOOLONG);
        };

        // 检查是否有同名目录项
        let mut offset = 0;
        let mut buf = alloc::vec![0u8; BLOCK_SZ];
        while offset < file_size_bytes {
            let read_len = self.read_at(offset, &mut buf)?;
            if read_len == 0 {
                return Err(Errno::EIO);
            }
            let mut block_offset = 0;
            while block_offset < read_len {
                let Some(dirent) = Ext4DirEntry::from_bytes(&buf[block_offset..read_len]) else {
                    return Err(Errno::EIO);
                };
                let rec_len = dirent.rec_len() as usize;
                if dirent.inode() != 0 && dirent.name_bytes() == name_bytes {
                    return Err(Errno::EEXIST);
                }
                block_offset += rec_len;
            }
            offset += BLOCK_SZ;
        }

        // 尝试插入
        offset = 0;
        while offset < file_size_bytes {
            let read_len = self.read_at(offset, &mut buf)?;
            if read_len == 0 {
                return Err(Errno::EIO);
            }
            buf[read_len..].fill(0);

            let mut block_offset = 0;
            while block_offset < read_len {
                let (rec_len, real_len, is_checksum_tail) = {
                    let Some(dirent) = Ext4DirEntry::from_bytes(&buf[block_offset..read_len])
                    else {
                        return Err(Errno::EIO);
                    };
                    (
                        dirent.rec_len() as usize,
                        dirent.real_len() as usize,
                        dirent.is_checksum_tail(),
                    )
                };

                if !is_checksum_tail && rec_len >= real_len + needed_len {
                    let new_offset = block_offset + real_len;
                    let new_rec_len = (rec_len - real_len) as u16;
                    if !Ext4DirEntry::set_rec_len(&mut buf[block_offset..read_len], real_len as u16)
                        || !Ext4DirEntry::write_to(
                            &mut buf[new_offset..read_len],
                            inode_id,
                            new_rec_len,
                            name_bytes,
                            file_type,
                        )
                    {
                        return Err(Errno::EIO);
                    }

                    self.update_dir_block_checksum_if_needed(&mut buf);
                    return self.commit_dir_block(offset, &buf, name_bytes, inode_id, file_type);
                }

                block_offset += rec_len;
            }
            offset += BLOCK_SZ;
        }

        // 所有现有块都已满，分配新块，扩展目录
        // 写入一个 rec_len = BLOCK_SZ 的目录项作为新块的哨兵条目
        let mut new_buf = alloc::vec![0u8; BLOCK_SZ];
        let tail_size = if self.fs.superblock.has_metadata_csum() {
            12
        } else {
            0
        };
        let entry_rec_len = (BLOCK_SZ - tail_size) as u16;
        if !Ext4DirEntry::write_to(&mut new_buf, inode_id, entry_rec_len, name_bytes, file_type) {
            return Err(Errno::EIO);
        }
        if tail_size != 0 {
            let tail_off = BLOCK_SZ - tail_size;
            new_buf[tail_off..].fill(0);
            new_buf[tail_off + 4..tail_off + 6].copy_from_slice(&12u16.to_le_bytes());
            new_buf[tail_off + 7] = 0xde;
        }
        self.update_dir_block_checksum_if_needed(&mut new_buf);
        self.commit_dir_block(file_size_bytes, &new_buf, name_bytes, inode_id, file_type)
    }

    fn commit_dir_block(
        &self,
        offset: usize,
        block: &[u8],
        name: &[u8],
        inode_id: u32,
        file_type: u8,
    ) -> Result<(), Errno> {
        let result = self.write_at(offset, block);
        if result == Ok(BLOCK_SZ) {
            self.commit_dir_lookup_cache_entry(name, inode_id, file_type);
            Ok(())
        } else {
            self.invalidate_dir_lookup_cache();
            Err(result.err().unwrap_or(Errno::EIO))
        }
    }

    /// Find a directory entry while preserving malformed/short-read failures.
    ///
    /// The legacy `lookup_dir_entry` wrapper intentionally still returns an
    /// `Option` for old callers. Dentry lookup uses this checked form so it
    /// can cache only a definitive on-disk miss.
    pub(crate) fn lookup_dir_entry_checked(&self, name: &str) -> Result<Option<(u32, u8)>, Errno> {
        let name_bytes = name.as_bytes();
        if let Some(entry) = self.cached_dir_entry(name_bytes) {
            return Ok(Some(entry));
        }

        let cache_generation = self.dir_lookup_cache_generation();
        let file_size_bytes = self.size_snapshot() as usize;
        let mut offset = 0;
        let mut buf = alloc::vec![0u8; BLOCK_SZ];
        while offset < file_size_bytes {
            let expected_read_len = core::cmp::min(BLOCK_SZ, file_size_bytes - offset);
            let read_len = self.read_at(offset, &mut buf[..expected_read_len])?;
            if read_len != expected_read_len {
                return Err(Errno::EIO);
            }
            let mut block_offset = 0;
            while block_offset < read_len {
                if read_len - block_offset < 8 {
                    return Err(Errno::EIO);
                }
                let dirent =
                    Ext4DirEntry::from_bytes(&buf[block_offset..read_len]).ok_or(Errno::EIO)?;
                let rec_len = dirent.rec_len() as usize;
                if dirent.inode() != 0 && dirent.name_bytes() == name_bytes {
                    let entry = (dirent.inode(), dirent.file_type());
                    self.remember_dir_entry_if_current(
                        cache_generation,
                        name_bytes,
                        entry.0,
                        entry.1,
                    );
                    return Ok(Some(entry));
                }
                block_offset += rec_len;
            }
            offset += expected_read_len;
        }
        Ok(None)
    }

    pub fn lookup_dir_entry(&self, name: &str) -> Option<(u32, u8)> {
        self.lookup_dir_entry_checked(name).ok().flatten()
    }

    /// 移除目录项，但不修改 inode 链接计数
    pub fn remove_dir_entry_only(&self, name: &str) -> Result<(u32, u8), Errno> {
        let _directory_guard = self.dir_mutation_lock.lock();
        if !self.prepare_directory_for_mutation() {
            return Err(Errno::EIO);
        }
        let file_size_bytes = self.size_snapshot() as usize;
        let name_bytes = name.as_bytes();
        let mut offset = 0;
        let mut buf = alloc::vec![0u8; BLOCK_SZ];
        while offset < file_size_bytes {
            let read_len = self.read_at(offset, &mut buf)?;
            if read_len == 0 {
                return Err(Errno::EIO);
            }
            buf[read_len..].fill(0);
            let mut block_offset = 0;
            let mut prev_offset = None;
            while block_offset + 8 <= read_len {
                let (rec_len, inode, file_type, matches_name) = {
                    let dirent =
                        Ext4DirEntry::from_bytes(&buf[block_offset..read_len]).ok_or(Errno::EIO)?;
                    (
                        dirent.rec_len() as usize,
                        dirent.inode(),
                        dirent.file_type(),
                        dirent.inode() != 0 && dirent.name_bytes() == name_bytes,
                    )
                };
                if matches_name {
                    let removed = (inode, file_type);
                    if let Some(previous) = prev_offset {
                        let previous_len = {
                            let previous_entry = Ext4DirEntry::from_bytes(&buf[previous..read_len])
                                .ok_or(Errno::EIO)?;
                            if previous_entry.is_checksum_tail() {
                                return Err(Errno::EIO);
                            }
                            previous_entry.rec_len() as usize
                        };
                        let merged_len = previous_len.checked_add(rec_len).ok_or(Errno::EIO)?;
                        if merged_len > read_len - previous
                            || !Ext4DirEntry::set_rec_len(
                                &mut buf[previous..read_len],
                                merged_len as u16,
                            )
                        {
                            return Err(Errno::EIO);
                        }
                    } else if !Ext4DirEntry::set_inode(&mut buf[block_offset..read_len], 0) {
                        return Err(Errno::EIO);
                    }
                    self.update_dir_block_checksum_if_needed(&mut buf);
                    let written = self.write_at(offset, &buf);
                    if written == Ok(BLOCK_SZ) {
                        self.invalidate_dir_lookup_cache();
                        return Ok(removed);
                    }
                    self.invalidate_dir_lookup_cache();
                    return Err(written.err().unwrap_or(Errno::EIO));
                }
                prev_offset = Some(block_offset);
                block_offset += rec_len;
            }
            if block_offset != read_len {
                return Err(Errno::EIO);
            }
            offset += BLOCK_SZ;
        }
        Err(Errno::ENOENT)
    }

    /// Change the inode referenced by an existing name, returning the old target.
    pub fn replace_dir_entry(
        &self,
        name: &str,
        inode_id: u32,
        file_type: u8,
    ) -> Result<(u32, u8), Errno> {
        let _directory_guard = self.dir_mutation_lock.lock();
        if !self.prepare_directory_for_mutation() {
            return Err(Errno::EIO);
        }
        let file_size_bytes = self.size_snapshot() as usize;
        let name_bytes = name.as_bytes();
        let mut offset = 0;
        let mut buf = alloc::vec![0u8; BLOCK_SZ];
        while offset < file_size_bytes {
            let read_len = self.read_at(offset, &mut buf)?;
            if read_len == 0 {
                return Err(Errno::EIO);
            }
            buf[read_len..].fill(0);
            let mut block_offset = 0;
            while block_offset + 8 <= read_len {
                let (rec_len, old_inode, old_file_type, matches_name) = {
                    let dirent =
                        Ext4DirEntry::from_bytes(&buf[block_offset..read_len]).ok_or(Errno::EIO)?;
                    (
                        dirent.rec_len() as usize,
                        dirent.inode(),
                        dirent.file_type(),
                        dirent.inode() != 0 && dirent.name_bytes() == name_bytes,
                    )
                };
                if matches_name {
                    let replaced = (old_inode, old_file_type);
                    if !Ext4DirEntry::set_inode(&mut buf[block_offset..read_len], inode_id)
                        || !Ext4DirEntry::set_file_type(&mut buf[block_offset..read_len], file_type)
                    {
                        return Err(Errno::EIO);
                    }
                    self.update_dir_block_checksum_if_needed(&mut buf);
                    let written = self.write_at(offset, &buf);
                    if written == Ok(BLOCK_SZ) {
                        self.commit_dir_lookup_cache_entry(name_bytes, inode_id, file_type);
                        return Ok(replaced);
                    }
                    self.invalidate_dir_lookup_cache();
                    return Err(written.err().unwrap_or(Errno::EIO));
                }
                block_offset += rec_len;
            }
            if block_offset != read_len {
                return Err(Errno::EIO);
            }
            offset += BLOCK_SZ;
        }
        Err(Errno::ENOENT)
    }

    pub fn directory_is_empty(&self) -> Result<bool, Errno> {
        let file_size_bytes = self.size_snapshot() as usize;
        let mut offset = 0;
        let mut buf = alloc::vec![0u8; BLOCK_SZ];
        while offset < file_size_bytes {
            let read_len = self.read_at(offset, &mut buf)?;
            if read_len == 0 {
                return Err(Errno::EIO);
            }
            let mut block_offset = 0;
            while block_offset + 8 <= read_len {
                let Some(dirent) = Ext4DirEntry::from_bytes(&buf[block_offset..read_len]) else {
                    return Err(Errno::EIO);
                };
                let rec_len = dirent.rec_len() as usize;
                if dirent.inode() != 0 {
                    let entry_name = dirent.name_bytes();
                    if entry_name != b"." && entry_name != b".." {
                        return Ok(false);
                    }
                }
                block_offset += rec_len;
            }
            if block_offset != read_len {
                return Err(Errno::EIO);
            }
            offset += BLOCK_SZ;
        }
        Ok(true)
    }

    pub fn delete_dir_entry(&self, name: &str) -> Result<u32, Errno> {
        let (target_inode_id, _) = self.remove_dir_entry_only(name)?;
        let links = self.fs.decrease_link_count(target_inode_id);
        if links == 0 {
            // 磁盘链接数归零：真正的回收（数据块 + inode 位图）由 Ext4Inode::drop
            // 在最后一个引用释放时执行。这里强制实例化一次并立即丢弃，确保即使
            // 该 ino 此前从未被打开过（内存中没有对象），也会触发 Drop 完成回收。
            let _orphan = self.fs.get_inode(target_inode_id);
            info!("Inode {} link count is zero; data blocks and inode slot will be released when the last reference is dropped", target_inode_id);
        }
        Ok(target_inode_id)
    }
}
