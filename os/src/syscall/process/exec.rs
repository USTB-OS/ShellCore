use super::*;

// path elf路径
// args 参数数组，必须以0结尾
// envp 环境变量数组，必须以0结尾
pub fn sys_exec(path: *const u8, mut args: *const usize, mut envs: *const usize) -> isize {
    const EXEC_PATH_MAX_LEN: usize = 4095;
    const EXEC_STRING_MAX_LEN: usize = 128 * 1024;

    let mm = current_user_mm();
    let task = current_task().unwrap();
    let path_str = match try_translated_str_with_limit(&mm, path, EXEC_PATH_MAX_LEN) {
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
    let mut args_vec: Vec<String> = Vec::new();
    // 提取原始参数数组
    if args as usize != 0 {
        loop {
            let arg_str_ptr = {
                if let Some(p) = try_translated_read(&mm, args) {
                    p
                } else {
                    return EFAULT.as_isize();
                }
            };
            if arg_str_ptr == 0 {
                break;
            }
            let arg_str = match try_translated_str_with_limit(
                &mm,
                arg_str_ptr as *const u8,
                EXEC_STRING_MAX_LEN,
            ) {
                Ok(arg) => arg,
                Err(UserCStringError::TooLong) => return E2BIG.as_isize(),
                Err(UserCStringError::Invalid) => return EFAULT.as_isize(),
            };
            args_vec.push(arg_str);
            unsafe {
                args = args.add(1);
            }
        }
    }

    // 提取环境变量数组
    let mut envs_vec: Vec<String> = Vec::new();
    /* */
    if envs as usize != 0 {
        loop {
            let env_str_ptr = {
                if let Some(p) = try_translated_read(&mm, envs) {
                    p
                } else {
                    return EFAULT.as_isize();
                }
            };
            if env_str_ptr == 0 {
                break;
            }
            let env_str = match try_translated_str_with_limit(
                &mm,
                env_str_ptr as *const u8,
                EXEC_STRING_MAX_LEN,
            ) {
                Ok(env) => env,
                Err(UserCStringError::TooLong) => return E2BIG.as_isize(),
                Err(UserCStringError::Invalid) => return EFAULT.as_isize(),
            };
            envs_vec.push(env_str);
            unsafe {
                envs = envs.add(1);
            }
        }
    }
    task.do_exec(path_str, args_vec, envs_vec)
}
