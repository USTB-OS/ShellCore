use super::*;

// path elf路径
// args 参数数组，必须以0结尾
// envp 环境变量数组，必须以0结尾
pub fn sys_exec(path: *const u8, args: *const usize, envs: *const usize) -> isize {
    const EXEC_PATH_MAX_LEN: usize = 4095;

    let mm = current_user_mm();
    let task = current_task().unwrap();
    let path_str = match read_user_string(&mm, path, EXEC_PATH_MAX_LEN) {
        Ok(path) => normalize_leading_dot_path(path),
        Err(UserCStringError::TooLong) => return ENAMETOOLONG.as_isize(),
        Err(UserCStringError::Invalid) => return EFAULT.as_isize(),
    };
    if path_str.len() >= 4096 {
        // PATH_MAX
        return ENAMETOOLONG.as_isize();
    }
    for comp in path_str.split('/') {
        if comp.len() > 255 {
            return ENAMETOOLONG.as_isize();
        }
    }
    // argv 和 envp 都是以空指针结束的用户字符串指针数组。
    let read_strings = |mut ptr: *const usize| -> Result<Vec<String>, Errno> {
        let mut values = Vec::new();
        while !ptr.is_null() {
            let address = read_user(&mm, ptr)?;
            if address == 0 {
                break;
            }
            let value = read_user_string(&mm, address as *const u8, USER_STRING_MAX_LEN)
                .map_err(|err| match err {
                    UserCStringError::TooLong => E2BIG,
                    UserCStringError::Invalid => EFAULT,
                })?;
            values.push(value);
            ptr = ptr.wrapping_add(1);
        }
        Ok(values)
    };
    let args_vec = match read_strings(args) {
        Ok(values) => values,
        Err(err) => return err.as_isize(),
    };
    let envs_vec = match read_strings(envs) {
        Ok(values) => values,
        Err(err) => return err.as_isize(),
    };
    task.do_exec(path_str, args_vec, envs_vec)
}
