use super::*;

impl Ext4Inode {
    /// Collect every data and external metadata block reachable from an extent
    /// tree being truncated to zero.  Unlike partial truncation, this can
    /// safely handle an external tree of any supported depth because no extent
    /// needs to be retained or rebalanced.
    fn collect_extent_tree_blocks_for_free(
        &self,
        node: &[u8],
        expected_depth: u16,
        inode_generation: u32,
        seen: &mut BTreeSet<u32>,
        blocks_to_free: &mut Vec<u32>,
    ) -> bool {
        if node.len() != 60 && node.len() != BLOCK_SZ {
            return false;
        }
        if node.len() < 12 {
            return false;
        }
        let header = unsafe { core::ptr::read_unaligned(node.as_ptr() as *const Ext4ExtentHeader) };
        let max_entries = if node.len() == 60 {
            4
        } else {
            (BLOCK_SZ - 12) / 12
        };
        if header.eh_magic != 0xF30A
            || header.eh_depth != expected_depth
            || header.eh_max == 0
            || header.eh_max as usize > max_entries
            || header.eh_entries as usize > header.eh_max as usize
            || 12 + header.eh_entries as usize * 12 > node.len()
        {
            return false;
        }

        if node.len() == BLOCK_SZ && self.fs.superblock.has_metadata_csum() {
            let tail_offset = 12 + header.eh_max as usize * 12;
            let stored = u32::from_le_bytes([
                node[tail_offset],
                node[tail_offset + 1],
                node[tail_offset + 2],
                node[tail_offset + 3],
            ]);
            if checksum::extent_node_checksum(
                self.ext4_checksum_seed(),
                self.inode_id,
                inode_generation,
                node,
            ) != Some(stored)
            {
                return false;
            }
        }

        if expected_depth == 0 {
            for entry_idx in 0..header.eh_entries as usize {
                let offset = 12 + entry_idx * 12;
                let leaf = unsafe {
                    core::ptr::read_unaligned(node[offset..].as_ptr() as *const Ext4ExtentLeaf)
                };
                let length = leaf.actual_len();
                let start = leaf.start_phys();
                let Some(end) = start.checked_add(length.saturating_sub(1) as u64) else {
                    return false;
                };
                if length == 0
                    || start > u32::MAX as u64
                    || end > u32::MAX as u64
                    || start < self.fs.superblock.first_data_block as u64
                    || end >= self.fs.superblock.total_blocks as u64
                {
                    return false;
                }
                for physical in start..=end {
                    let block = physical as u32;
                    if !seen.insert(block) {
                        return false;
                    }
                    blocks_to_free.push(block);
                }
            }
            return true;
        }

        for entry_idx in 0..header.eh_entries as usize {
            let offset = 12 + entry_idx * 12;
            let index = unsafe {
                core::ptr::read_unaligned(node[offset..].as_ptr() as *const Ext4ExtentIndex)
            };
            let child = index.leaf_phys();
            if child > u32::MAX as u64
                || child < self.fs.superblock.first_data_block as u64
                || child >= self.fs.superblock.total_blocks as u64
            {
                return false;
            }
            let child = child as u32;
            if !seen.insert(child) {
                return false;
            }
            let mut child_buf = [0u8; BLOCK_SZ];
            self.fs.block_dev.read_block(child as usize, &mut child_buf);
            if !self.collect_extent_tree_blocks_for_free(
                &child_buf,
                expected_depth - 1,
                inode_generation,
                seen,
                blocks_to_free,
            ) {
                return false;
            }
            // The child itself is an extent metadata block and has no owner
            // once its subtree has been detached from this inode.
            blocks_to_free.push(child);
        }
        true
    }

    /// 截断/扩展文件到指定大小
    /// - len < 当前大小：释放超出部分的物理块，更新 extent 树
    /// - len > 当前大小：只更新 i_size（稀疏文件，空洞读为零）
    pub fn truncate(&self, len: usize) -> Result<(), Errno> {
        if len.div_ceil(BLOCK_SZ) > u32::MAX as usize {
            return Err(Errno::EFBIG);
        }
        // 一个 inode-table 块包含多个 inode。必须通过固定的共享元数据页修改，
        // 避免相邻 inode 的 truncate 用过期整页内容互相覆盖。
        let inode_offset = self.disk_inode.offset;
        let mut inode_table = self.disk_inode.page.lock();
        let disk_inode = inode_table.get_mut::<Ext4InodeDisk>(inode_offset);

        let old_size = disk_inode.size() as usize;

        if len > old_size {
            disk_inode.i_size_lo = len as u32;
            disk_inode.i_size_high = (len >> 32) as u32;
            if self.fs.superblock.has_metadata_csum() {
                let inode_size = self.fs.superblock.inode_size as usize;
                let raw = &mut inode_table.frame.get_bytes_array()
                    [inode_offset..inode_offset + inode_size];
                let _ = checksum::set_inode_checksum(self.ext4_checksum_seed(), self.inode_id, raw);
            }
            self.size.store(len as u64, Ordering::Release);
            drop(inode_table);
            return Ok(());
        }

        if len == old_size {
            self.size.store(len as u64, Ordering::Release);
            return Ok(());
        }

        // 缩小：第一阶段 — 收集要释放的物理块
        let block_size = BLOCK_SZ;
        let new_end_block = if len == 0 {
            0
        } else {
            ((len - 1) / block_size) as u32 + 1
        };
        let mut blocks_to_free: alloc::vec::Vec<u32> = alloc::vec::Vec::new();

        let flags = disk_inode.i_flags;

        if flags & EXT4_EXTENTS_FL != 0 {
            let header_ptr = disk_inode.i_block.as_mut_ptr() as *mut Ext4ExtentHeader;
            let mut header: Ext4ExtentHeader = unsafe { header_ptr.read_unaligned() };

            if header.eh_magic != 0xF30A {
                warn!(
                    "[ext4 truncate] invalid extent header for inode {}",
                    self.inode_id
                );
                return Err(Errno::EIO);
            }
            if len == 0 {
                let root = disk_inode.i_block;
                let inode_generation = disk_inode.i_generation;
                let mut seen = BTreeSet::new();
                if !self.collect_extent_tree_blocks_for_free(
                    &root,
                    header.eh_depth,
                    inode_generation,
                    &mut seen,
                    &mut blocks_to_free,
                ) {
                    warn!(
                        "[ext4 truncate] refusing malformed extent tree for inode {}",
                        self.inode_id
                    );
                    return Err(Errno::EIO);
                }
                disk_inode.i_block.fill(0);
                let empty_header = Ext4ExtentHeader {
                    eh_magic: 0xF30A,
                    eh_entries: 0,
                    eh_max: 4,
                    eh_depth: 0,
                    eh_generation: 0,
                };
                disk_inode.i_block[..12].copy_from_slice(empty_header.as_bytes());
                disk_inode.i_blocks_lo = 0;
            } else if header.eh_depth != 0 {
                warn!("[ext4 truncate] depth > 0 is not supported");
                return Err(Errno::EOPNOTSUPP);
            } else {
                let old_blocks = disk_inode.i_blocks_lo;
                let max_entries: u16 = 4;
                let actual_entries = header.eh_entries.min(max_entries) as usize;
                let leaf_base = disk_inode.i_block.as_ptr() as *const Ext4ExtentLeaf;
                let leaf_base_mut = disk_inode.i_block.as_mut_ptr() as *mut Ext4ExtentLeaf;

                // 跳过 header 的 12 字节，entries 从 index 1 开始
                let entry_ptr = unsafe { leaf_base.add(1) };
                let entry_ptr_mut = unsafe { leaf_base_mut.add(1) };

                let mut kept_count: u16 = 0;
                let mut freed_blocks: u32 = 0;

                for i in 0..actual_entries {
                    let leaf: Ext4ExtentLeaf = unsafe { entry_ptr.add(i).read_unaligned() };

                    let ee_end = leaf.ee_block + leaf.actual_len();

                    if ee_end <= new_end_block {
                        // 整个 extent 保留
                        unsafe {
                            entry_ptr_mut.add(kept_count as usize).write_unaligned(leaf);
                        }
                        kept_count += 1;
                    } else if leaf.ee_block < new_end_block {
                        // extent 跨越新边界，截断
                        let new_len = new_end_block - leaf.ee_block;
                        let new_len_raw = if leaf.ee_len > 32768 {
                            new_len as u16 + 32768
                        } else {
                            new_len as u16
                        };
                        let trimmed_leaf = Ext4ExtentLeaf {
                            ee_len: new_len_raw,
                            ..leaf
                        };
                        unsafe {
                            entry_ptr_mut
                                .add(kept_count as usize)
                                .write_unaligned(trimmed_leaf);
                        }
                        kept_count += 1;

                        // 收集被截断部分的物理块
                        let actual_len = leaf.actual_len();
                        let trimmed = actual_len - new_len;
                        for j in 0..trimmed {
                            let phys = leaf.start_phys() + (new_len + j) as u64;
                            blocks_to_free.push(phys as u32);
                        }
                        freed_blocks += trimmed;
                    } else {
                        // 整个 extent 在新范围之后，释放全部
                        let actual_len = leaf.actual_len();
                        for j in 0..actual_len {
                            let phys = leaf.start_phys() + j as u64;
                            blocks_to_free.push(phys as u32);
                        }
                        freed_blocks += actual_len;
                    }
                }

                // 清零多余的 entry 位置
                let zero_leaf = Ext4ExtentLeaf {
                    ee_block: 0,
                    ee_len: 0,
                    ee_start_hi: 0,
                    ee_start_lo: 0,
                };
                for i in kept_count as usize..max_entries as usize {
                    unsafe {
                        entry_ptr_mut.add(i).write_unaligned(zero_leaf);
                    }
                }

                // 更新 header 的 eh_entries
                header.eh_entries = kept_count;
                unsafe {
                    header_ptr.write_unaligned(header);
                }

                let blocks_per_sector = (block_size / 512) as u32;
                disk_inode.i_blocks_lo =
                    old_blocks.saturating_sub(freed_blocks * blocks_per_sector);
            }
        } else {
            // 传统直接块模式
            for i in new_end_block as usize..12 {
                let base = i * 4;
                let val =
                    u32::from_le_bytes(disk_inode.i_block[base..base + 4].try_into().unwrap());
                if val != 0 {
                    blocks_to_free.push(val);
                    disk_inode.i_block[base..base + 4].fill(0);
                    disk_inode.i_blocks_lo = disk_inode
                        .i_blocks_lo
                        .saturating_sub((block_size / 512) as u32);
                }
            }
        }

        disk_inode.i_size_lo = len as u32;
        disk_inode.i_size_high = (len >> 32) as u32;

        if self.fs.superblock.has_metadata_csum() {
            let inode_size = self.fs.superblock.inode_size as usize;
            let raw =
                &mut inode_table.frame.get_bytes_array()[inode_offset..inode_offset + inode_size];
            let _ = checksum::set_inode_checksum(self.ext4_checksum_seed(), self.inode_id, raw);
        }

        // 发布新大小后再解锁，读者一旦看到新快照，就不会再访问待释放块。
        self.size.store(len as u64, Ordering::Release);
        // 释放数据块时不持有 inode-table 页锁，避免扩大元数据锁范围。
        drop(inode_table);

        // 第二阶段：释放收集到的物理块
        for phys in blocks_to_free {
            self.fs.dealloc_block(phys);
        }

        Ok(())
    }
}
