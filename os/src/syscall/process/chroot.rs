use super::*;

pub fn sys_chroot(path: usize) -> isize {
    let task = current_task().unwrap();
    let (cred, fs) = {
        let inner = task.inner_exclusive_access();
        (inner.cred.clone(), inner.fs.clone())
    };
    if cred.exclusive_access().euid() != 0 {
        return Errno::EPERM.as_isize();
    }
    let mm = current_user_mm();
    let path_str = match read_path(&mm, path as *const u8) {
        Ok(path) => path,
        Err(err) => return err.as_isize(),
    };
    let start = fs.exclusive_access().get_pwd();
    match start.find_tree(&path_str, true) {
        Ok(root) if !root.inode.get_stat().permissions().mode.is_dir() => ENOTDIR.as_isize(),
        Ok(root) => {
            let mut fs = fs.exclusive_access();
            *fs = crate::task::fs::FsStruct::new(root.clone(), root);
            0
        }
        Err(err) => err.as_isize(),
    }
}
