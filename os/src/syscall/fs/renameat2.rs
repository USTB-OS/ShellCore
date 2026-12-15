use super::*;

pub fn sys_renameat2(
    olddirfd: i32,
    oldpath_ptr: usize,
    newdirfd: i32,
    newpath_ptr: usize,
    flags: usize,
) -> isize {
    const RENAME_NOREPLACE: usize = 1;
    if flags & !RENAME_NOREPLACE != 0 {
        return EINVAL.as_isize();
    }

    let mm = current_user_mm();
    let old_path = match read_path(&mm, oldpath_ptr as *const u8) {
        Ok(value) => value,
        Err(err) => return err.as_isize(),
    };
    let new_path = match read_path(&mm, newpath_ptr as *const u8) {
        Ok(value) => value,
        Err(err) => return err.as_isize(),
    };
    let (old_parent, old_name) = match parent_at(olddirfd as isize, &old_path) {
        Ok(value) => value,
        Err(err) => return err.as_isize(),
    };
    let (new_parent, new_name) = match parent_at(newdirfd as isize, &new_path) {
        Ok(value) => value,
        Err(err) => return err.as_isize(),
    };
    crate::fs::rename_child(
        (old_parent, old_name),
        (new_parent, new_name),
        flags & RENAME_NOREPLACE != 0,
        old_path.ends_with('/') || new_path.ends_with('/'),
    )
    .map_or_else(|err| err.as_isize(), |_| 0)
}
