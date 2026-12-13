use super::*;

pub fn sys_getdents(fd: usize, dirp: *mut u8, count: usize) -> isize {
    let mm = current_user_mm();
    let task = current_task().unwrap();
    let files = current_files();
    let inner = files.exclusive_access();
    if fd >= inner.fds.len() {
        return EBADF.as_isize();
    }
    if let Some(file) = &inner.fds[fd].file {
        let file = file.clone();
        drop(inner);
        if !file.readable() {
            return EBADF.as_isize();
        }
        let stat = file.get_stat();
        if (stat.mode & S_IFMT) != 0o040000 {
            return ENOTDIR.as_isize();
        }
        if file.get_dentry().is_some_and(|dentry| dentry.is_unlinked()) {
            return ENOENT.as_isize();
        }
        // An open descriptor keeps the inode alive after rmdir, but its
        // directory link count has reached zero.  Linux reports ENOENT for
        // enumeration through such a descriptor.
        if stat.nlink == 0 {
            return ENOENT.as_isize();
        }
        trace!(
            "kernel:pid[{}] sys_getdents: fd={}, count={}",
            task.getpid(),
            fd,
            count
        );
        if count == 0 {
            return EINVAL.as_isize();
        }

        // The VFS interface currently emits into a contiguous buffer. Start
        // with only the current user page so EOF does not inspect an unrelated
        // later page. After producing the first record, retain the larger
        // window for the normal bulk-enumeration path.
        const CHUNK: usize = 32768;
        let mut chunk = alloc::vec![0u8; core::cmp::min(CHUNK, count)];
        let mut total: usize = 0;
        let mut first_window = true;
        'enumerate: while total < count {
            let max_request_len = core::cmp::min(chunk.len(), count - total);
            let Some(user_ptr) = (dirp as usize).checked_add(total) else {
                return if total == 0 {
                    EFAULT.as_isize()
                } else {
                    total as isize
                };
            };
            let page_remaining = PAGE_SIZE - (user_ptr & (PAGE_SIZE - 1));
            let mut request_len = if first_window {
                core::cmp::min(max_request_len, page_remaining)
            } else {
                max_request_len
            };

            loop {
                let Some(mut bufs) = crate::mm::try_translated_byte_buffer_mut(
                    &mm,
                    user_ptr as *mut u8,
                    request_len,
                ) else {
                    return if total == 0 {
                        EFAULT.as_isize()
                    } else {
                        total as isize
                    };
                };

                let n = file.getdents(&mut chunk[..request_len]);
                // A first record can begin near the end of a user page. All
                // directory VFS implementations leave their cursor unchanged
                // when returning EINVAL for an empty output buffer, so grow
                // just enough to include the next page and retry.
                if n == EINVAL.as_isize() && first_window && request_len < max_request_len {
                    let next_request_len =
                        core::cmp::min(max_request_len, request_len.saturating_add(PAGE_SIZE));
                    if next_request_len > request_len {
                        request_len = next_request_len;
                        continue;
                    }
                }

                if n <= 0 {
                    if total == 0 {
                        return n;
                    }
                    break 'enumerate;
                }
                let n = n as usize;
                if n > request_len {
                    // A VFS implementation must not return more than its input
                    // buffer.  Returning such a length would expose uninitialised
                    // userspace bytes as directory records.
                    return EIO.as_isize();
                }
                let mut copied = 0usize;
                for seg in bufs.iter_mut() {
                    if copied == n {
                        break;
                    }
                    let c = core::cmp::min(n - copied, seg.len());
                    seg[..c].copy_from_slice(&chunk[copied..copied + c]);
                    copied += c;
                }
                if copied != n {
                    return EFAULT.as_isize();
                }
                total += copied;
                first_window = false;
                break;
            }
        }
        total as isize
    } else {
        return EBADF.as_isize();
    }
}
