use super::*;

/// flock()：整文件锁，按 (pid, fd) 视为同一打开文件描述持有
pub fn sys_flock(fd: usize, operation: usize) -> isize {
    use crate::fs::{file_locks_conflict, FileLock};

    const LOCK_SH: usize = 1;
    const LOCK_EX: usize = 2;
    const LOCK_NB: usize = 4;
    const LOCK_UN: usize = 8;

    if operation & !(LOCK_SH | LOCK_EX | LOCK_NB | LOCK_UN) != 0
        || !matches!(operation & !LOCK_NB, LOCK_SH | LOCK_EX | LOCK_UN)
    {
        return EINVAL.as_isize();
    }
    let files = current_files();
    let mut files = files.exclusive_access();
    if fd >= files.fds.len() || files.fds[fd].file.is_none() {
        return EBADF.as_isize();
    }
    let file = files.fds[fd].file.as_ref().unwrap().clone();
    drop(files);

    let Some(dentry) = file.get_dentry() else {
        return 0;
    };
    let pid = current_task().unwrap().getpid();
    let owner_key = (pid, fd);
    let want_type: i16 = if operation & LOCK_SH != 0 {
        F_RDLCK
    } else {
        F_WRLCK
    };

    if operation & LOCK_UN != 0 {
        let mut locks = dentry.file_locks.lock();
        locks.retain(|l| !(l.is_flock && (l.owner_pid, l.start as usize) == owner_key));
        return 0;
    }

    loop {
        let mut locks = dentry.file_locks.lock();
        // 同一打开描述重复加锁：直接更新类型
        if let Some(existing) = locks
            .iter_mut()
            .find(|l| l.is_flock && (l.owner_pid, l.start as usize) == owner_key)
        {
            existing.lock_type = want_type;
            return 0;
        }
        let conflicted = locks.iter().any(|l| {
            l.is_flock
                && (l.owner_pid, l.start as usize) != owner_key
                && file_locks_conflict(l, want_type, 0, 0)
        });
        if !conflicted {
            locks.push(FileLock {
                owner_pid: pid,
                lock_type: want_type,
                start: fd as i64,
                len: 0,
                is_flock: true,
            });
            return 0;
        }
        drop(locks);
        if operation & LOCK_NB != 0 {
            return EAGAIN.as_isize();
        }
        crate::process::suspend_current_and_run_next();
    }
}
