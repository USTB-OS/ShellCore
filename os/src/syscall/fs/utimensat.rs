use super::*;
use crate::{syscall::time::current_wallclock_ns, timer::TimeSpec};

pub fn sys_utimensat(dirfd: i32, path_ptr: usize, times_ptr: usize, _flags: usize) -> isize {
    let task = current_task().unwrap();
    let files = task.files();
    let mm = current_user_mm();

    // fd 和路径共用 inode 的时间戳读写逻辑，文件表锁不跨越文件系统操作。
    let inode = if path_ptr == 0 {
        let file = {
            let inner = files.exclusive_access();
            let Some(file) = inner
                .fds
                .get(dirfd as usize)
                .and_then(|entry| entry.file.clone())
            else {
                return EBADF.as_isize();
            };
            file
        };
        let Some(dentry) = file.get_dentry() else {
            return EOPNOTSUPP.as_isize();
        };
        dentry.inode.clone()
    } else {
        let path = match read_path(&mm, path_ptr as *const u8) {
            Ok(value) => value,
            Err(err) => return err.as_isize(),
        };
        match lookup_at(dirfd as isize, &path, _flags & 0x100 == 0) {
            Ok(dentry) => dentry.inode.clone(),
            Err(err) => return err.as_isize(),
        }
    };
    const UTIME_NOW: usize = 0x3fff_ffff;
    const UTIME_OMIT: usize = 0x3fff_fffe;
    let ns = current_wallclock_ns() as usize;
    let now = TimeSpec {
        tv_sec: ns / 1_000_000_000,
        tv_nsec: ns % 1_000_000_000,
    };
    let mut times = if times_ptr == 0 {
        [now; 2]
    } else {
        let Ok(times) = read_user(&mm, times_ptr as *const [TimeSpec; 2]) else {
            return EFAULT.as_isize();
        };
        times
    };
    let ino = inode.ino();
    if times.iter().any(|time| time.tv_nsec == UTIME_OMIT) {
        let cached = if ino == 0 {
            None
        } else {
            TIME_CACHE.lock().get(&ino).copied()
        };
        let (asec, ansec, msec, mnsec) = cached.unwrap_or_else(|| {
            let stat = inode.get_stat();
            (
                stat.atime_sec,
                stat.atime_nsec,
                stat.mtime_sec,
                stat.mtime_nsec,
            )
        });
        for (time, (sec, nsec)) in times.iter_mut().zip([(asec, ansec), (msec, mnsec)]) {
            if time.tv_nsec == UTIME_OMIT {
                *time = TimeSpec {
                    tv_sec: sec as usize,
                    tv_nsec: nsec as usize,
                };
            }
        }
    }
    for time in &mut times {
        if time.tv_nsec == UTIME_NOW {
            *time = now;
        }
    }
    let [new_atime, new_mtime] = times;
    if let Err(err) = inode.set_time(&new_atime, &new_mtime) {
        return err.as_isize();
    }

    // 保留 Ext4 时间戳截断前的精度。
    if ino != 0 {
        TIME_CACHE.lock().insert(
            ino,
            (
                new_atime.tv_sec as i64,
                new_atime.tv_nsec as i64,
                new_mtime.tv_sec as i64,
                new_mtime.tv_nsec as i64,
            ),
        );
    }
    0
}

pub const UTIME_NOW: usize = 0x3fffffff;
pub const UTIME_OMIT: usize = 0x3ffffffe;
