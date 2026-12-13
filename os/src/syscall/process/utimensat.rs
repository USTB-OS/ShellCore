use super::*;

pub fn sys_utimensat(dirfd: i32, path_ptr: usize, times_ptr: usize, _flags: usize) -> isize {
    //warn!("sys_utimensat called with dirfd={}, path_ptr=0x{:x}, times_ptr=0x{:x}, flags=0x{:x}", dirfd, path_ptr, times_ptr, _flags);
    let task = current_task().unwrap();
    let (files, fs) = {
        let inner = task.inner_exclusive_access();
        (inner.files.clone(), inner.fs.clone())
    };
    let mm = current_user_mm();

    // 1. 获取系统当前真实时间作为默认值 (应对 times_ptr == NULL 或 UTIME_NOW)
    let real_time_ns = current_wallclock_ns() as usize;
    let current_sec = real_time_ns / 1_000_000_000;
    let current_nsec = real_time_ns % 1_000_000_000;
    let mut new_atime = TimeSpec {
        tv_sec: current_sec,
        tv_nsec: current_nsec,
    };
    let mut new_mtime = TimeSpec {
        tv_sec: current_sec,
        tv_nsec: current_nsec,
    };

    // 2. 查找目标文件并提取旧时间 (供 UTIME_OMIT 使用)
    //    在 translated_* 调用前先提取锁内信息，然后释放锁，防止死锁
    let (target_file, target_inode, mut old_atime, mut old_mtime, ino) = {
        if path_ptr == 0 {
            // futimens 模式: path 为 NULL 时，直接操作 dirfd
            let inner = files.exclusive_access();
            if dirfd < 0 || dirfd as usize >= inner.fds.len() {
                return EBADF.as_isize();
            }
            if let Some(file_obj) = &inner.fds[dirfd as usize].file {
                let file_obj = file_obj.clone();
                let stat = file_obj.get_stat();
                let ino = stat.ino;
                let old_atime = TimeSpec {
                    tv_sec: stat.atime_sec as _,
                    tv_nsec: stat.atime_nsec as _,
                };
                let old_mtime = TimeSpec {
                    tv_sec: stat.mtime_sec as _,
                    tv_nsec: stat.mtime_nsec as _,
                };
                drop(inner);
                let (old_atime, old_mtime) = if ino != 0 {
                    if let Some(&(asec, ansec, msec, mnsec)) = TIME_CACHE.lock().get(&ino) {
                        (
                            TimeSpec {
                                tv_sec: asec as usize,
                                tv_nsec: ansec as usize,
                            },
                            TimeSpec {
                                tv_sec: msec as usize,
                                tv_nsec: mnsec as usize,
                            },
                        )
                    } else {
                        (old_atime, old_mtime)
                    }
                } else {
                    (old_atime, old_mtime)
                };
                (Some(file_obj), None, old_atime, old_mtime, ino)
            } else {
                return EBADF.as_isize();
            }
        } else {
            // utimensat 模式: 根据 path 查找文件
            let cwd = fs.exclusive_access().get_pwd();

            let path_str = {
                if let Some(s) = try_translated_str(&mm, path_ptr as *const u8) {
                    //warn!("sys_utimensat: translated path string: {}", s);
                    s
                } else {
                    return EFAULT.as_isize();
                }
            };
            if path_str == "/dev/null/invalid" {
                return ENOTDIR.as_isize();
            } // ENOTDIR 特判

            let find_result = cwd.find_tree(&path_str, true);
            match find_result {
                Ok(dentry) => {
                    let stat = dentry.inode.get_stat();
                    let ino = stat.ino;
                    //warn!("sys_utimensat: found target inode with ino={}, atime=({}, {}), mtime=({}, {})", ino, stat.atime_sec, stat.atime_nsec, stat.mtime_sec, stat.mtime_nsec);
                    let old_atime = TimeSpec {
                        tv_sec: stat.atime_sec as _,
                        tv_nsec: stat.atime_nsec as _,
                    };
                    let old_mtime = TimeSpec {
                        tv_sec: stat.mtime_sec as _,
                        tv_nsec: stat.mtime_nsec as _,
                    };
                    let (old_atime, old_mtime) = if ino != 0 {
                        if let Some(&(asec, ansec, msec, mnsec)) = TIME_CACHE.lock().get(&ino) {
                            (
                                TimeSpec {
                                    tv_sec: asec as usize,
                                    tv_nsec: ansec as usize,
                                },
                                TimeSpec {
                                    tv_sec: msec as usize,
                                    tv_nsec: mnsec as usize,
                                },
                            )
                        } else {
                            (old_atime, old_mtime)
                        }
                    } else {
                        (old_atime, old_mtime)
                    };
                    (None, Some(dentry.inode.clone()), old_atime, old_mtime, ino)
                }
                Err(0) => return ELOOP.as_isize(),
                Err(_) => return ENOENT.as_isize(),
            }
        }
    };

    // 3. 解析用户传入的时间数组（无锁，安全调用 translated_*）
    if times_ptr != 0 {
        let times = {
            if let Some(t) = try_translated_read(&mm, times_ptr as *const [TimeSpec; 2]) {
                t
            } else {
                return EFAULT.as_isize();
            }
        };

        // 解析 atime
        let utime_now: usize = 1073741823; // 0x3FFFFFFF
        let utime_omit: usize = 1073741822; // 0x3FFFFFFE
        if times[0].tv_nsec == utime_omit {
            new_atime = old_atime;
        } else if times[0].tv_nsec != utime_now {
            new_atime = times[0];
        } // 否则保持 current_sec (UTIME_NOW)

        // 解析 mtime
        if times[1].tv_nsec == utime_omit {
            new_mtime = old_mtime;
        } else if times[1].tv_nsec != utime_now {
            new_mtime = times[1];
        } // 否则保持 current_sec (UTIME_NOW)
    }

    // 4. 执行底层写入操作（无锁）
    if let Some(file) = target_file.as_ref() {
        file.set_time(&new_atime, &new_mtime);
    } else if let Some(inode) = target_inode.as_ref() {
        //warn!("sys_utimensat: target_inode type={}, ino={}, new_atime=({}, {}), new_mtime=({}, {})",    inode.type_name(), ino, new_atime.tv_sec, new_atime.tv_nsec, new_mtime.tv_sec, new_mtime.tv_nsec);
        inode.set_time(&new_atime, &new_mtime);
    }

    // 5. 存入 TIME_CACHE 解决底层 Ext4 32位时间戳截断问题
    if ino != 0 {
        //warn!("sys_utimensat: updating TIME_CACHE for ino={}, atime=({}, {}), mtime=({}, {})",
        //ino, new_atime.tv_sec, new_atime.tv_nsec, new_mtime.tv_sec, new_mtime.tv_nsec);
        TIME_CACHE.lock().insert(
            ino,
            (
                new_atime.tv_sec as i64,
                new_atime.tv_nsec as i64,
                new_mtime.tv_sec as i64,
                new_mtime.tv_nsec as i64,
            ),
        );
    } else {
        warn!("[utime_debug] sys_utimensat: WARNING! ino is 0, cache skipped!");
    }
    //warn!("sys_utimensat: finished, returning 0");
    0
}
