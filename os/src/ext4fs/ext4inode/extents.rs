use super::*;

impl Ext4Inode {
    /// 根据逻辑块号寻找对应的物理块号 (支持 Extents 和直接块)
    pub fn find_physical_block(&self, logical_block_id: u32) -> u32 {
        // extent 遍历可能读取索引块，因此只在锁内复制后续所需的最小字段。
        let (flags, i_block, inline_symlink) = self.with_disk_inode(|disk_inode| {
            (
                disk_inode.i_flags,
                disk_inode.i_block,
                disk_inode.uses_inline_symlink_storage(self.size_snapshot()),
            )
        });
        if inline_symlink {
            return 0;
        }

        if flags & 0x80000 != 0 {
            // Extents 模式 (EXT4_EXTENTS_FL = 0x80000)
            // i_block 已经是 [u8; 60]，直接用作字节切片
            let mut current_block_data = alloc::boxed::Box::new([0u8; 4096]);
            let mut data_ptr: &[u8] = &i_block;

            loop {
                // Extent Header (12 bytes)
                if data_ptr.len() < 12 {
                    return 0;
                }
                let header = Ext4ExtentHeader::ref_from_bytes(&data_ptr[0..12]).unwrap();
                if header.eh_magic != 0xF30A {
                    return 0;
                }

                if header.eh_depth == 0 {
                    // 叶子节点 (Leaf Node)
                    // 在 Inode 中最多只有 4 个 entry
                    let max_entries = if data_ptr.len() == 60 { 4 } else { 340 };
                    let actual_entries = header.eh_entries.min(max_entries) as usize;

                    for i in 0..actual_entries {
                        let off = 12 + i * 12;
                        if off + 12 > data_ptr.len() {
                            break;
                        }
                        let leaf =
                            Ext4ExtentLeaf::ref_from_bytes(&data_ptr[off..off + 12]).unwrap();

                        if logical_block_id >= leaf.ee_block
                            && logical_block_id < leaf.logical_end()
                        {
                            let offset = (logical_block_id - leaf.ee_block) as u64;
                            return (leaf.start_phys() + offset) as u32;
                        }
                    }
                    return 0; // 未在 Extents 中找到该逻辑块
                } else {
                    // 索引节点 (Index Node)
                    let max_entries = if data_ptr.len() == 60 { 4 } else { 340 };
                    let mut found_index: usize = 0;
                    let actual_entries = header.eh_entries.min(max_entries) as usize;

                    for i in 0..actual_entries {
                        let off = 12 + i * 12;
                        let idx =
                            Ext4ExtentIndex::ref_from_bytes(&data_ptr[off..off + 12]).unwrap();
                        if logical_block_id >= idx.ei_block {
                            found_index = i;
                        } else {
                            break;
                        }
                    }

                    let off = 12 + found_index * 12;
                    let idx = Ext4ExtentIndex::ref_from_bytes(&data_ptr[off..off + 12]).unwrap();
                    let next_block = idx.leaf_phys();

                    // 加载下一层级的数据块并继续搜索
                    self.fs
                        .block_dev
                        .read_block(next_block as usize, current_block_data.as_mut_slice());
                    data_ptr = current_block_data.as_slice();
                }
            }
        } else {
            // 传统的直接块模式
            if (logical_block_id as usize) < 12 {
                let base = (logical_block_id as usize) * 4;
                u32::from_le_bytes(i_block[base..base + 4].try_into().unwrap())
            } else {
                0 // 目前尚不支持一级/二级/三级间接块
            }
        }
    }

    pub fn add_extent_entry(&self, logical_block_id: u32, physical_block_id: u32) -> Option<u32> {
        info!(
            "add_extent_entry: ino={} logical={} physical={}",
            self.inode_id, logical_block_id, physical_block_id
        );
        let inode_offset = self.disk_inode.offset;
        let mut inode_table = self.disk_inode.page.lock();
        let disk_inode = inode_table.get_mut::<Ext4InodeDisk>(inode_offset);
        let inode_generation = disk_inode.i_generation;
        let fs_seed = self.ext4_checksum_seed();
        let mut metadata_blocks_added = 0u32;

        let result: Option<u32> = 'body: {
            // 用 raw pointer 读魔数（i_block 是 [u8;60]，对齐=1，无 UB）
            if unsafe { &*(disk_inode.i_block.as_ptr() as *const Ext4ExtentHeader) }.eh_magic
                != 0xF30A
            {
                error!(
                    "VFS: add_extent_entry - invalid magic 0x{:X}",
                    unsafe { &*(disk_inode.i_block.as_ptr() as *const Ext4ExtentHeader) }.eh_magic
                        as usize
                );
                break 'body None;
            }

            // 在节点条目中二分查找 logical_block 所属的条目
            // 返回的条目是满足 block <= logical_block 的最后一个条目
            // (一个 extent 条目覆盖 [ee_block, 同级下一个条目的 ee_block) 的逻辑块范围)
            // 返回裸指针，需要调用者自行转换
            let find_aim = |data: &[u8], eh_entries: u16, logical_block: u32| -> Option<*mut u8> {
                let max_entries: u16 = if data.len() == 60 { 4 } else { 340 };
                let entries = eh_entries.min(max_entries) as usize;
                if entries == 0 {
                    return None;
                }
                let mut lo: isize = 0;
                let mut hi: isize = entries as isize;
                while lo < hi {
                    let mid = ((lo + hi) / 2) as usize;
                    let off = 12 + mid * 12;
                    let block = u32::from_le_bytes(data[off..off + 4].try_into().unwrap());
                    if block <= logical_block {
                        lo = mid as isize + 1;
                    } else {
                        hi = mid as isize;
                    }
                }
                let idx = lo - 1;
                if idx < 0 {
                    None
                } else {
                    Some(unsafe { data.as_ptr().add(12 + (idx as usize) * 12) as *mut u8 })
                }
            };

            // 将子节点 buffer 写回磁盘
            let write_back_block = |phys_block: u32, ptr: *const u8, len| {
                if phys_block != 0 {
                    let source = unsafe { core::slice::from_raw_parts(ptr, len) };
                    let mut buf = [0u8; BLOCK_SZ];
                    buf[..len].copy_from_slice(source);
                    if self.fs.superblock.has_metadata_csum() {
                        let _ = checksum::set_extent_node_checksum(
                            fs_seed,
                            self.inode_id,
                            inode_generation,
                            &mut buf,
                        );
                    }
                    self.fs.block_dev.write_block(phys_block as usize, &buf);
                }
            };

            // 递归处理插入逻辑
            // 返回值: Option<(分裂产生的新块的物理块号, 新块的第一个逻辑块号)>
            // Option表示子节点是否发生了分裂
            //
            // 注：“节点（block）” 包含多个 “条目（index / leaf）”，
            // “条目” 指向下一级 “节点”，
            // 类似页表 page 和 entry 的关系。
            fn add_extent_in_tree(
                ext4_inode: &Ext4Inode,
                write_back_block: &dyn Fn(u32, *const u8, usize),
                find_aim: &dyn Fn(&[u8], u16, u32) -> Option<*mut u8>,
                logical_block_id: u32,
                physical_block_id: u32,
                current_block_phys: u32, // 当前节点的物理块号，0=in-inode
                current_data_ptr: *mut u8,
                metadata_blocks_added: &mut u32,
            ) -> Option<(u32, u32)> {
                let header = unsafe { &mut *(current_data_ptr as *mut Ext4ExtentHeader) };
                let is_leaf = header.eh_depth == 0;
                let max_entries = header.eh_max as usize;

                // find_aim 返回满足 block <= logical_block 的最后一个条目指针
                let aim_ptr = find_aim(
                    unsafe {
                        core::slice::from_raw_parts(
                            current_data_ptr,
                            if current_block_phys == 0 {
                                60
                            } else {
                                BLOCK_SZ
                            },
                        )
                    },
                    header.eh_entries,
                    logical_block_id,
                );

                // new_entry_for_split: 当本节点需要分裂时，保存待插入的 12 字节条目
                let mut new_entry_for_split: Option<[u8; 12]> = None;
                // split_info: 目标条目指针相对 cur_data_ptr 的偏移
                let split_info: Option<usize> = if !is_leaf {
                    // 索引节点，访问下一级

                    // 子节点数据缓冲区
                    let mut child_buf_box = alloc::boxed::Box::new([0u8; 4096]);

                    let aim_ptr = aim_ptr.expect("non-leaf must have at least one index entry");
                    let (child_phys, child_data_ptr) = {
                        let aim_idx = Ext4ExtentIndex::mut_from_bytes(unsafe {
                            core::slice::from_raw_parts_mut(aim_ptr, 12)
                        })
                        .unwrap();
                        let next_block = aim_idx.leaf_phys();
                        ext4_inode
                            .fs
                            .block_dev
                            .read_block(next_block as usize, child_buf_box.as_mut_slice());
                        let ptr = child_buf_box.as_mut_ptr();
                        (next_block as u32, ptr)
                    };

                    let child_result = add_extent_in_tree(
                        ext4_inode,
                        write_back_block,
                        find_aim,
                        logical_block_id,
                        physical_block_id,
                        child_phys,
                        child_data_ptr,
                        metadata_blocks_added,
                    );

                    // 子节点在函数调用中已经写回了磁盘，释放box
                    unsafe {
                        drop(child_buf_box);
                    }

                    if let Some((new_child_blk, new_child_first_logical)) = child_result {
                        // 子节点希望分裂，需要在当前节点插入其返回的新索引条目
                        let new_index = Ext4ExtentIndex {
                            ei_block: new_child_first_logical,
                            ei_leaf_lo: new_child_blk as u32,
                            ei_leaf_hi: 0,
                            ei_unused: 0,
                        };

                        // 计算偏移量
                        let aim_offset = unsafe { aim_ptr.offset_from(current_data_ptr) } as usize;
                        // 插入到当前条目之后
                        // 这里解释一下：B+树插入时，选择的idx应该是 逻辑块号 <= aim 的最后一个idx，
                        // 因此子节点分裂时，子节点的全部条目都应该比父节点的block大。
                        let insert_offset = aim_offset + 12;

                        if (header.eh_entries as usize) < max_entries {
                            // 空间充足，直接插入
                            let entries_after = header.eh_entries as usize - aim_offset / 12;
                            // 平移插入位置之后的条目
                            unsafe {
                                let insert_ptr = current_data_ptr.add(insert_offset);
                                core::ptr::copy(insert_ptr, insert_ptr.add(12), entries_after * 12);
                                core::ptr::copy_nonoverlapping(
                                    &new_index as *const Ext4ExtentIndex as *const u8,
                                    insert_ptr,
                                    12,
                                );
                            }
                            header.eh_entries += 1;
                            // 写回当前节点
                            write_back_block(current_block_phys, current_data_ptr, 4096);
                            None
                        } else {
                            // 本节点空间不足，保存希望插入条目的信息，交由后续分裂逻辑处理
                            new_entry_for_split = Some(new_index.as_bytes().try_into().unwrap());
                            Some(aim_offset) // 分裂信息
                        }
                    } else {
                        None
                    }
                } else {
                    // 当前层级是叶子节点
                    let aim_offset = match &aim_ptr {
                        Some(p) => unsafe { (*p).offset_from(current_data_ptr) as usize },
                        None => 12, // 没有条目时插入到 header 之后
                    };
                    // 有 aim 条目时插入其后(+12)，否则插入到条目区起始(12)
                    let insert_offset = if aim_ptr.is_some() {
                        aim_offset + 12
                    } else {
                        12
                    };

                    // 尝试和现有 leaf 合并（仅当 aim_ptr 存在且块号匹配时）
                    if let Some(ap) = aim_ptr {
                        let aim_leaf = Ext4ExtentLeaf::mut_from_bytes(unsafe {
                            core::slice::from_raw_parts_mut(ap, 12)
                        })
                        .unwrap();
                        let is_unwritten = aim_leaf.ee_len > 32768;
                        let max_len = if is_unwritten { 32767 } else { 32768 };
                        if aim_leaf.actual_len() < max_len
                            && aim_leaf.ee_block + aim_leaf.actual_len() == logical_block_id
                            && aim_leaf.phys_end() == (physical_block_id as u64)
                        {
                            let new_len = aim_leaf.actual_len() as u16 + 1;
                            aim_leaf.ee_len = if is_unwritten {
                                new_len + 32768
                            } else {
                                new_len
                            };
                            write_back_block(current_block_phys, current_data_ptr, 4096);
                            return None;
                        }
                    }

                    let new_leaf = Ext4ExtentLeaf {
                        ee_block: logical_block_id,
                        ee_len: 1,
                        ee_start_hi: 0 as u16,
                        ee_start_lo: physical_block_id as u32,
                    };

                    if (header.eh_entries as usize) < max_entries {
                        // 空间充足，直接插入（插入到 aim 条目之后的位置）
                        let insert_ptr = unsafe { current_data_ptr.add(insert_offset) };
                        let entrys_end_offset = 12 + (header.eh_entries as usize) * 12;
                        let bytes_after = entrys_end_offset - insert_offset;
                        unsafe {
                            core::ptr::copy(insert_ptr, insert_ptr.add(12), bytes_after);
                            core::ptr::copy_nonoverlapping(
                                &new_leaf as *const Ext4ExtentLeaf as *const u8,
                                insert_ptr,
                                12,
                            );
                        }
                        header.eh_entries += 1;
                        write_back_block(current_block_phys, current_data_ptr, 4096);
                        None
                    } else {
                        new_entry_for_split = Some(new_leaf.as_bytes().try_into().unwrap());
                        Some(aim_offset) // 分裂信息
                    }
                };

                // 本级节点空间不足，分裂本级，将右半部分条目写入新块，并将新块的索引条目返回给上级
                // 上级需要重新索引该节点，以及分裂出的新右节点
                if let Some(aim_offset) = split_info {
                    let new_bytes = new_entry_for_split.unwrap();
                    // 这里的 idx 计算包含了header
                    let insert_offset = aim_offset + 12;

                    // 分裂前的条目数
                    let entry_count = header.eh_entries as usize;
                    // 满了才会分裂
                    assert!(entry_count == max_entries, "Spliting when not full!");
                    // 当前节点的有效数据切片（仅 header + 有效条目，不含尾部 padding）
                    let current_bytes = unsafe {
                        core::slice::from_raw_parts(current_data_ptr, 12 + entry_count * 12)
                    };

                    // 构建合并后的条目列表：[0..insert_idx] + [new] + [insert_idx..]
                    let total = entry_count + 1;
                    let mid = total / 2; // 左半保留条目数
                    let mut combined: Vec<u8> = Vec::with_capacity(total * 12);
                    combined.extend_from_slice(&current_bytes[..insert_offset]);
                    combined.extend_from_slice(&new_bytes);
                    combined.extend_from_slice(&current_bytes[insert_offset..]);

                    // 左半写入当前节点（仅当新条目落在左半时才需要搬移条目数据）
                    // aim_offset 是 aim 条目在块内的字节偏移，新条目插入后位于 aim_offset 处（条目区）
                    if aim_offset < mid * 12 {
                        unsafe {
                            core::ptr::copy_nonoverlapping(
                                combined.as_ptr().add(12), // 跳过 combined 中的 header
                                current_data_ptr.add(12),  // 跳过当前块的 header
                                mid * 12,
                            );
                        }
                    }
                    header.eh_entries = mid as u16;
                    write_back_block(current_block_phys, current_data_ptr, 4096);

                    // 右半写入新块
                    let new_block_id = ext4_inode.fs.alloc_block().unwrap();
                    *metadata_blocks_added = metadata_blocks_added.saturating_add(1);
                    let mut new_buf = [0u8; 4096];
                    let right_len = total - mid;
                    // 新增的块一定是一个完整的磁盘块，最多可容纳 340 个条目
                    // 不应复制当前层的最大条目数（否则从根开始向上传递一直是4）
                    let new_header = Ext4ExtentHeader {
                        eh_magic: 0xF30A,
                        eh_entries: right_len as u16,
                        eh_max: ((BLOCK_SZ - 12) / 12) as u16, // 340
                        eh_depth: header.eh_depth,
                        eh_generation: 0,
                    };
                    new_buf[..12].copy_from_slice(new_header.as_bytes());
                    new_buf[12..12 + right_len * 12].copy_from_slice(&combined[12 + mid * 12..]);
                    write_back_block(new_block_id, new_buf.as_ptr(), 4096);

                    // 返回分裂信息
                    let right_first_block = u32::from_le_bytes(
                        combined[12 + mid * 12..12 + mid * 12 + 4]
                            .try_into()
                            .unwrap(),
                    );
                    Some((new_block_id, right_first_block))
                } else {
                    None
                }
            };
            // 初始调用：从 inode 的 i_block 开始遍历 extent 树
            let current_data_ptr = disk_inode.i_block.as_mut_ptr();
            let result = add_extent_in_tree(
                self,
                &write_back_block,
                &find_aim,
                logical_block_id,
                physical_block_id,
                0, // current_block_phys=0 表示 in-inode
                current_data_ptr,
                &mut metadata_blocks_added,
            );

            // 处理根节点分裂：in-inode 需要从叶子/索引节点升级为索引节点
            if let Some((right_blk, right_first_logical)) = result {
                let old_header = unsafe { &*(current_data_ptr as *const Ext4ExtentHeader) };
                let old_depth = old_header.eh_depth;

                // 将左半（当前在 in-inode 中）移入新块
                let left_blk = self.fs.alloc_block().unwrap();
                metadata_blocks_added = metadata_blocks_added.saturating_add(1);
                let mut left_buf = [0u8; 4096];
                // 新块一定是一个完整的磁盘块，最多可容纳 340 个条目
                let left_header = Ext4ExtentHeader {
                    eh_magic: 0xF30A,
                    eh_entries: old_header.eh_entries,
                    eh_max: ((BLOCK_SZ - 12) / 12) as u16, // 340
                    eh_depth: old_depth,
                    eh_generation: 0,
                };
                left_buf[..12].copy_from_slice(left_header.as_bytes());
                // 复制条目数据
                unsafe {
                    core::ptr::copy_nonoverlapping(
                        current_data_ptr.add(12),
                        left_buf.as_mut_ptr().add(12),
                        old_header.eh_entries as usize * 12,
                    );
                }
                write_back_block(left_blk, left_buf.as_ptr(), 4096);

                // 在 in-inode 中构建新的索引根节点
                let new_root_header = Ext4ExtentHeader {
                    eh_magic: 0xF30A,
                    eh_entries: 2,
                    eh_max: 4, // in-inode 最多 4 个索引条目
                    eh_depth: old_depth + 1,
                    eh_generation: 0,
                };
                unsafe {
                    (current_data_ptr as *mut Ext4ExtentHeader).write_unaligned(new_root_header);
                }

                // 索引条目 0 → 左子块（取左半的首个逻辑块号）
                let left_first_logical = u32::from_le_bytes(left_buf[12..16].try_into().unwrap());
                let idx0 = Ext4ExtentIndex {
                    ei_block: left_first_logical,
                    ei_leaf_lo: left_blk as u32,
                    ei_leaf_hi: 0,
                    ei_unused: 0,
                };
                let idx1 = Ext4ExtentIndex {
                    ei_block: right_first_logical,
                    ei_leaf_lo: right_blk as u32,
                    ei_leaf_hi: 0,
                    ei_unused: 0,
                };
                unsafe {
                    let idx_base = current_data_ptr.add(12) as *mut Ext4ExtentIndex;
                    idx_base.write_unaligned(idx0);
                    idx_base.add(1).write_unaligned(idx1);
                }
            }

            disk_inode.i_blocks_lo = disk_inode
                .i_blocks_lo
                .saturating_add((1 + metadata_blocks_added) * (BLOCK_SZ / 512) as u32);
            if self.fs.superblock.has_metadata_csum() {
                let inode_size = self.fs.superblock.inode_size as usize;
                let raw = &mut inode_table.frame.get_bytes_array()
                    [inode_offset..inode_offset + inode_size];
                let _ = checksum::set_inode_checksum(fs_seed, self.inode_id, raw);
            }
            Some(physical_block_id)
        };

        result
    }
}
