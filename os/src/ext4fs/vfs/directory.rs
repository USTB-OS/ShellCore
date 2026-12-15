use super::*;

fn initialize_new_inode(fs: &Arc<Ext4FS>, inode_id: u32, mode: u32, links: u16) {
    let generation = fs.get_disk_inode(inode_id).i_generation.wrapping_add(1);
    let want_extra_isize = fs.superblock.want_extra_isize;
    let use_extents = (fs.superblock.incompat_features & 0x40) != 0;
    block_modify_inode_raw(fs, inode_id, |raw| {
        // A reused inode must not retain stale ACL, extent, timestamp, or
        // checksum-related extra fields from its previous owner.
        raw.fill(0);
        raw[0..2].copy_from_slice(&(mode as u16).to_le_bytes());
        raw[0x1a..0x1c].copy_from_slice(&links.to_le_bytes());
        raw[0x64..0x68].copy_from_slice(&generation.to_le_bytes());
        if raw.len() >= 0x82 {
            raw[0x80..0x82].copy_from_slice(&want_extra_isize.to_le_bytes());
        }
        if use_extents {
            raw[0x20..0x24].copy_from_slice(&EXT4_EXTENTS_FL.to_le_bytes());
            // struct ext4_extent_header { magic, entries, max, depth, gen }
            raw[0x28..0x34].copy_from_slice(&[
                0x0a, 0xf3, 0x00, 0x00, 0x04, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
            ]);
        }
    });
}

impl InodeDirectory for Ext4Inode {
    fn find(&self, name: &str) -> Result<Arc<dyn VfsInode>, Errno> {
        if !self.is_dir() {
            return Err(Errno::ENOTDIR);
        }
        let (id, _) = self.lookup_dir_entry_checked(name)?.ok_or(Errno::ENOENT)?;
        Ok(self.fs.get_inode(id))
    }
    fn create_file(&self, name: &str, mode: u32) -> Result<Arc<dyn VfsInode>, Errno> {
        match self.find(name) {
            Ok(_) => return Err(Errno::EEXIST),
            Err(Errno::ENOENT) => {}
            Err(err) => return Err(err),
        }
        // 2. 分配 Inode_id
        let new_inode_id = self.fs.alloc_inode().ok_or(Errno::ENOSPC)?;

        // 3. 在磁盘上初始化该 Inode 结构
        initialize_new_inode(&self.fs, new_inode_id, mode, 1);

        // 4. 在父目录的数据块中写入目录项 (文件类型 1)
        if let Err(err) = self.add_dir_entry(name, new_inode_id, 1) {
            block_modify_inode(&self.fs, new_inode_id, |disk_inode| {
                disk_inode.i_mode = 0;
                disk_inode.i_links_count = 0;
            });
            self.fs.dealloc_inode(new_inode_id);
            return Err(err);
        }

        // 5. 更新父目录（当前 Inode）的元数据：确保 size 至少占用了1个块
        self.modify_disk_inode(|p_disk_inode| {
            if p_disk_inode.i_size_lo < 4096 {
                p_disk_inode.i_size_lo = 4096;
            }
        });

        Ok(self.fs.get_inode(new_inode_id))
    }
    fn create_dir(&self, name: &str, mode: u32) -> Result<Arc<dyn VfsInode>, Errno> {
        match self.find(name) {
            Ok(_) => return Err(Errno::EEXIST),
            Err(Errno::ENOENT) => {}
            Err(err) => return Err(err),
        }
        // 2. 分配 Inode_id
        let Some(new_inode_id) = self.fs.alloc_inode() else {
            println!(
                "[ext4-create-dir] inode allocation failed parent ino={} name={}",
                self.inode_id, name
            );
            return Err(Errno::ENOSPC);
        };
        info!(
            "VFS: Creating directory '{}' with inode id {}",
            name, new_inode_id
        );
        // 3. 初始化完整 inode，然后建立合法的目录块。
        initialize_new_inode(&self.fs, new_inode_id, mode, 2);
        let Some(dir_block) = self.fs.alloc_block() else {
            block_modify_inode(&self.fs, new_inode_id, |disk_inode| {
                disk_inode.i_mode = 0;
                disk_inode.i_links_count = 0;
            });
            self.fs.dealloc_inode(new_inode_id);
            return Err(Errno::ENOSPC);
        };
        let new_inode = self.fs.get_inode(new_inode_id);
        let mut dir_buf = [0u8; BLOCK_SZ];
        let tail_size = if self.fs.superblock.has_metadata_csum() {
            12
        } else {
            0
        };
        let dotdot_len = (BLOCK_SZ - 12 - tail_size) as u16;
        if !Ext4DirEntry::write_to(&mut dir_buf, new_inode_id, 12, b".", 2)
            || !Ext4DirEntry::write_to(&mut dir_buf[12..], self.inode_id, dotdot_len, b"..", 2)
        {
            self.fs.dealloc_block(dir_block);
            block_modify_inode(&self.fs, new_inode_id, |disk_inode| {
                disk_inode.i_mode = 0;
                disk_inode.i_links_count = 0;
            });
            self.fs.dealloc_inode(new_inode_id);
            return Err(Errno::EIO);
        }
        if tail_size != 0 {
            let tail_off = BLOCK_SZ - tail_size;
            dir_buf[tail_off..].fill(0);
            dir_buf[tail_off + 4..tail_off + 6].copy_from_slice(&12u16.to_le_bytes());
            dir_buf[tail_off + 7] = 0xde;
            new_inode.update_dir_block_checksum_if_needed(&mut dir_buf);
        }
        self.fs
            .block_dev
            .write_data_block(dir_block as usize, &dir_buf);
        let uses_extents =
            new_inode.with_disk_inode(|disk_inode| disk_inode.i_flags & EXT4_EXTENTS_FL != 0);
        let mapped = if uses_extents {
            new_inode.add_extent_entry(0, dir_block).is_some()
        } else {
            new_inode.modify_disk_inode(|disk_inode| {
                disk_inode.i_block[0..4].copy_from_slice(&dir_block.to_le_bytes());
                disk_inode.i_blocks_lo = (BLOCK_SZ / 512) as u32;
            });
            true
        };
        if !mapped {
            self.fs.dealloc_block(dir_block);
            new_inode.modify_disk_inode(|disk_inode| {
                disk_inode.i_mode = 0;
                disk_inode.i_links_count = 0;
            });
            self.fs.dealloc_inode(new_inode_id);
            return Err(Errno::EIO);
        }
        new_inode.modify_disk_inode(|disk_inode| {
            disk_inode.i_size_lo = BLOCK_SZ as u32;
            disk_inode.i_size_high = 0;
        });

        // 4. 在父目录的数据块中写入目录项 (文件类型 2)
        if let Err(err) = self.add_dir_entry(name, new_inode_id, 2) {
            println!(
                "[ext4-create-dir] add_dir_entry failed parent ino={} new ino={} name={}",
                self.inode_id, new_inode_id, name
            );
            new_inode.truncate(0)?;
            new_inode.modify_disk_inode(|disk_inode| {
                disk_inode.i_mode = 0;
                disk_inode.i_links_count = 0;
            });
            self.fs.dealloc_inode(new_inode_id);
            return Err(err);
        }

        // 5. 更新父目录（当前 Inode）的元数据：链接数 +1，且确保 size 至少占用了1个块
        self.modify_disk_inode(|p_disk_inode| {
            p_disk_inode.i_links_count += 1;
            if p_disk_inode.i_size_lo < 4096 {
                p_disk_inode.i_size_lo = 4096;
            }
        });
        self.fs.adjust_used_dirs(new_inode_id, 1);

        Ok(self.fs.get_inode(new_inode_id))
    }
    fn delete_dir_entry(&self, name: &str) -> Result<u64, Errno> {
        Ext4Inode::delete_dir_entry(self, name).map(u64::from)
    }
    fn directory_is_empty(&self) -> Result<bool, Errno> {
        Ext4Inode::directory_is_empty(self)
    }
    fn directory_unlinked(&self) {
        self.fs.adjust_used_dirs(self.inode_id, -1);
    }
    fn getdents(&self, offset: &mut usize, buf: &mut [u8]) -> Result<usize, Errno> {
        if !self.is_dir() {
            return Err(Errno::ENOTDIR);
        }
        let cache_generation = self.dir_lookup_cache_generation();
        let mut buf_offset = 0;
        let file_size_bytes = self.size_snapshot() as usize;
        let buf_len = buf.len();
        let mut temp_buf = vec![0u8; BLOCK_SZ];

        while *offset < file_size_bytes && buf_offset < buf_len {
            // ext4 directory records never cross a filesystem block. The
            // cursor can legitimately stop in the middle of a block when a
            // userspace buffer fills, so do not read a full BLOCK_SZ from that
            // point: doing so would join this block's tail to the next block's
            // prefix and could skip the first next-block record after a parse
            // failure.
            let block_remaining = BLOCK_SZ - (*offset % BLOCK_SZ);
            let read_cap = core::cmp::min(block_remaining, file_size_bytes - *offset);
            let read_len = match self.read_at(*offset, &mut temp_buf[..read_cap]) {
                Ok(n) => n,
                Err(err) if buf_offset == 0 => return Err(err),
                Err(_) => break,
            };
            if read_len == 0 {
                break;
            }

            let mut block_offset = 0;
            let mut buffer_full = false;

            while block_offset < read_len && buf_offset < buf_len {
                // 剩余数据不足以解析最小 ext4 目录项头部
                if read_len - block_offset < 8 {
                    block_offset = read_len;
                    break;
                }
                if let Some(ext4_dirent) =
                    Ext4DirEntry::from_bytes(&temp_buf[block_offset..read_len])
                {
                    let disk_rec_len = ext4_dirent.rec_len() as usize;

                    if ext4_dirent.inode() != 0 && ext4_dirent.name_len() > 0 {
                        let name_bytes = ext4_dirent.name_bytes();
                        let name_len = name_bytes.len();

                        let total_len = 19 + name_len + 1;

                        let d_reclen = (total_len + 7) & !7;

                        if buf_offset + d_reclen > buf_len {
                            buffer_full = true;
                            break;
                        }

                        let d_ino: u64 = ext4_dirent.inode() as u64;
                        buf[buf_offset..buf_offset + 8].copy_from_slice(&d_ino.to_ne_bytes());

                        let next_offset: i64 = (*offset + block_offset + disk_rec_len) as i64;
                        buf[buf_offset + 8..buf_offset + 16]
                            .copy_from_slice(&next_offset.to_ne_bytes());

                        let reclen_u16 = d_reclen as u16;
                        buf[buf_offset + 16..buf_offset + 18]
                            .copy_from_slice(&reclen_u16.to_ne_bytes());

                        buf[buf_offset + 18] = ext4_dirent.linux_dirent_type();
                        buf[buf_offset + 19..buf_offset + 19 + name_len]
                            .copy_from_slice(name_bytes);
                        buf[buf_offset + 19 + name_len..buf_offset + d_reclen].fill(0);

                        buf_offset += d_reclen;
                        // Cache only records that were actually emitted.  A
                        // concurrent directory mutation advances the cache
                        // generation, so this cannot resurrect old names.
                        self.remember_dir_entry_if_current(
                            cache_generation,
                            name_bytes,
                            ext4_dirent.inode(),
                            ext4_dirent.file_type(),
                        );
                    }
                    block_offset += disk_rec_len;
                } else {
                    // from_bytes 失败（rec_len 异常或超出缓冲区）：
                    // 跳过当前块剩余字节，推进 offset 防止死循环
                    block_offset = read_len;
                    break;
                }
            }

            if buffer_full {
                if buf_offset == 0 {
                    return Err(Errno::EINVAL);
                }
                *offset += block_offset;
                break;
            }

            *offset += block_offset;
        }

        Ok(buf_offset)
    }
    fn rename_dir_entry(
        &self,
        old_name: &str,
        new_parent: &Arc<dyn VfsInode>,
        new_name: &str,
        no_replace: bool,
    ) -> Result<(), Errno> {
        if !self.is_dir() || (new_parent.get_stat().mode & 0o170000) != 0o040000 {
            return Err(Errno::ENOTDIR);
        }
        let parent = (new_parent.as_ref() as &dyn core::any::Any)
            .downcast_ref::<Ext4Inode>()
            .ok_or(Errno::EXDEV)?;
        if !Arc::ptr_eq(&self.fs, &parent.fs) {
            return Err(Errno::EXDEV);
        }
        if old_name.is_empty()
            || new_name.is_empty()
            || old_name.len() > 255
            || new_name.len() > 255
            || old_name == "."
            || old_name == ".."
            || new_name == "."
            || new_name == ".."
        {
            return Err(Errno::EINVAL);
        }

        let new_parent_id = parent.inode_id;
        let same_parent = self.inode_id == new_parent_id;
        let source = self
            .lookup_dir_entry_checked(old_name)?
            .ok_or(Errno::ENOENT)?;
        let new_parent_inode = parent;
        let target = parent.lookup_dir_entry_checked(new_name)?;
        if no_replace && target.is_some() {
            return Err(Errno::EEXIST);
        }
        if same_parent && old_name == new_name {
            return Ok(());
        }

        let source_disk_inode = self.fs.get_disk_inode(source.0);
        let source_is_dir = source_disk_inode.is_dir();
        if let Some((target_inode_id, _)) = target {
            let target_inode = self.fs.get_inode(target_inode_id);
            let target_is_dir = target_inode.is_dir();
            if source_is_dir && !target_is_dir {
                return Err(Errno::ENOTDIR);
            }
            if !source_is_dir && target_is_dir {
                return Err(Errno::EISDIR);
            }
            if target_is_dir && !target_inode.directory_is_empty()? {
                return Err(Errno::ENOTEMPTY);
            }
        }

        let source_inode = self.fs.get_inode(source.0);
        let update_dotdot =
            source_is_dir && !same_parent && source_inode.lookup_dir_entry_checked("..")?.is_some();
        if update_dotdot {
            source_inode.replace_dir_entry("..", new_parent_id, 2)?;
        }
        let install = if target.is_some() {
            new_parent_inode
                .replace_dir_entry(new_name, source.0, source.1)
                .map(|_| ())
        } else {
            new_parent_inode.add_dir_entry(new_name, source.0, source.1)
        };
        if let Err(err) = install {
            if update_dotdot {
                source_inode.replace_dir_entry("..", self.inode_id, 2)?;
            }
            return Err(err);
        }
        if let Err(err) = self.remove_dir_entry_only(old_name) {
            if let Some((id, kind)) = target {
                new_parent_inode.replace_dir_entry(new_name, id, kind)?;
            } else {
                new_parent_inode.remove_dir_entry_only(new_name)?;
            }
            if update_dotdot {
                source_inode.replace_dir_entry("..", self.inode_id, 2)?;
            }
            return Err(err);
        }

        if source_is_dir && !same_parent {
            self.fs.adjust_link_count(self.inode_id, -1);
            if target.is_none() {
                self.fs.adjust_link_count(new_parent_id, 1);
            }
        } else if source_is_dir && target.is_some() {
            // Replacing a directory in the same parent removes one child directory.
            self.fs.adjust_link_count(self.inode_id, -1);
        }

        if let Some((target_inode_id, _)) = target {
            let target_is_dir = self.fs.get_disk_inode(target_inode_id).is_dir();
            let mut links = self.fs.decrease_link_count(target_inode_id);
            if target_is_dir {
                links = self.fs.decrease_link_count(target_inode_id);
            }
            if links == 0 {
                // 与 delete_dir_entry 相同：强制实例化一次并立即丢弃，
                // 确保即使该 ino 从未被打开过也会触发 Drop 完成回收
                let _orphan = self.fs.get_inode(target_inode_id);
                info!("Renamed-over inode {} has zero links; data blocks and inode slot will be released when the last reference is dropped", target_inode_id);
            }
        }
        Ok(())
    }
}
