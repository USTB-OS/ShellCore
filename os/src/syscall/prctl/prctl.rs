use super::*;

pub fn sys_prctl(option: usize, _arg2: usize, _arg3: usize, _arg4: usize, _arg5: usize) -> isize {
    // todo：实现真正的多用户，权限机制和多线程
    let mm = current_user_mm();
    trace!("kernel:pid[{}] sys_prctl option={}", current_task().unwrap().getpid(), option);
    match option {
        PR_SETNAME => {
            // 将名称写入当前线程的 comm 字段。
            let name = if let Ok(name) = read_user_string(&mm, _arg2 as *const u8, crate::syscall::USER_STRING_MAX_LEN) {
                name
            } else {
                return -EINVAL;
            };
            let task = current_task().unwrap();
            let mut inner = task.inner_exclusive_access();
            inner.comm = [0; 10];
            let name_bytes = name.as_bytes();
            let copy_len = name_bytes.len().min(inner.comm.len() - 1);
            inner.comm[..copy_len].copy_from_slice(&name_bytes[..copy_len]);
            0
        },
        PR_GETNAME => {
            // 与set相反
            let task = current_task().unwrap();
            let name = {
                let inner = task.inner_exclusive_access();
                inner.comm
            };
            let mut out = [0u8; 16];
            let copy_len = name.iter().position(|byte| *byte == 0).unwrap_or(name.len());
            out[..copy_len].copy_from_slice(&name[..copy_len]);
            if write_user(&mm, _arg2 as *mut [u8; 16], out).is_err(){
                return EFAULT.as_isize();
            };
            0
        },
        PR_GET_SECCOMP => {
            // seccomp state is not implemented.
            Errno::ENOSYS.as_isize()
        }
        PR_SET_SECCOMP => {
            Errno::ENOSYS.as_isize()
        }
        PR_CAPBSET_READ =>{
            Errno::ENOSYS.as_isize()
        }
        PR_GET_TSC =>{
            Errno::ENOSYS.as_isize()
        }
        PR_SET_TSC =>{
            Errno::ENOSYS.as_isize()
        }
        PR_GET_TIMERSLACK => {
            Errno::ENOSYS.as_isize()
        }
        PR_SET_TIMERSLACK => {
            Errno::ENOSYS.as_isize()
        }
        PR_SET_CHILD_SUBREAPER => {
            // 子进程收割者，待后续实现
            -EINVAL
        }
        PR_GET_CHILD_SUBREAPER => {
            -EINVAL
        }
        PR_SET_NO_NEW_PRIVS => {
            Errno::ENOSYS.as_isize()
        }
        PR_GET_NO_NEW_PRIVS => {
            Errno::ENOSYS.as_isize()
        }
        PR_SET_THP_DISABLE => {
            Errno::ENOSYS.as_isize()
        }
        PR_GET_THP_DISABLE => {
            Errno::ENOSYS.as_isize()
        }
        PR_CAP_AMBIENT => {
            // 目前不支持cap
            -EINVAL
        }
        PR_GET_SPECULATION_CTRL => {
            Errno::ENOSYS.as_isize()
        }
        PR_SET_SPECULATION_CTRL => {
            -EINVAL
        }
        _ => -EINVAL,
    }
}
