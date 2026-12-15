use super::*;

pub fn sys_unlinkat(dirfd: isize, path: *const u8, flags: usize) -> isize {
    // 校验 flags：只允许 0 或 AT_REMOVEDIR
    if flags != 0 && flags != AT_REMOVEDIR {
        return EINVAL.as_isize();
    }
    let mm = current_user_mm();
    let path_str = match read_path(&mm, path) {
        Ok(value) => value,
        Err(err) => return err.as_isize(),
    };
    let (parent, name) = match parent_at(dirfd, &path_str) {
        Ok(value) => value,
        Err(err) => return err.as_isize(),
    };
    // 检查父目录权限：
    // - 写权限(w)：unlink 本质是修改目录条目
    // - 执行权限(x)：必须能 search 进入该目录
    let parent_stat = parent.inode.get_stat();
    let parent_mode = FileMode::from_bits_truncate(parent_stat.mode as u16);
    if !parent_mode.contains(FileMode::U_WRITE) || !parent_mode.contains(FileMode::U_EXECUTE) {
        return EACCES.as_isize();
    }
    parent
        .unlink_child(&name, flags & AT_REMOVEDIR != 0, path_str.ends_with('/'))
        .map_or_else(|err| err.as_isize(), |_| 0)
}
