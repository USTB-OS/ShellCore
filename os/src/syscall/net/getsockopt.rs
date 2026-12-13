use super::*;

///  获取套接字选项参数
/// - fd: 套接字文件描述符
/// - level: 协议栈层级
/// - optname: 欲查询的选项名
/// - optval: 指向用户态缓冲区的指针，用于接收查询结果
/// - optlen: 指向用户态 u32 的指针，输入时表示 optval 的最大容量，输出时表示实际写入的长度
pub fn sys_getsockopt(
    fd: usize,
    level: i32,
    optname: i32,
    optval: *mut u8,
    optlen: *mut u32
) -> isize {
    let task = crate::task::current_task().unwrap();
    let mm = current_user_mm();
    let files = task.inner_exclusive_access().files.clone();
    let inner = files.exclusive_access();

    if fd >= inner.fds.len() || inner.fds[fd].file.is_none() {
        return crate::syscall::errno::Errno::EBADF.as_isize();
    }

    let _file = inner.fds[fd].file.as_ref().unwrap().clone();
    drop(inner);


    const SOL_SOCKET: i32 = 1;  // 通用套接字
    const SO_SNDBUF: i32 = 7;  // 发送缓冲区大小
    const SO_RCVBUF: i32 = 8;  // 接收缓冲区大小
    let mut len = crate::mm::translated_read(&mm, optlen);
    if level == SOL_SOCKET {
        match optname {

            SO_SNDBUF | SO_RCVBUF => {
                if len < 4 {
                    return EINVAL.as_isize();
                }
                // 统一回报 16384 字节 (4 字节 i32 结构)
                let buffer_size: i32 = 16384;
                let bytes = buffer_size.to_ne_bytes();
                let mut val_bufs = crate::mm::translated_byte_buffer_mut(&mm, optval, 4);
                let mut current = 0;
                for buf in val_bufs.iter_mut() {
                    let copy_len = buf.len().min(4 - current);
                    buf[..copy_len].copy_from_slice(&bytes[current..current + copy_len]);
                    current += copy_len;
                    if current == 4 { break; }
                }
                crate::mm::translated_write(&mm, optlen, 4u32);
                return 0;
            }
            _ => {
                if len >= 4 {
                    let bytes = 0i32.to_ne_bytes();
                    let mut val_bufs = crate::mm::translated_byte_buffer_mut(&mm, optval, 4);
                    let mut current = 0;
                    for buf in val_bufs.iter_mut() {
                        let copy_len = buf.len().min(4 - current);
                        buf[..copy_len].copy_from_slice(&bytes[current..current + copy_len]);
                        current += copy_len;
                        if current == 4 { break; }
                    }
                    crate::mm::translated_write(&mm, optlen, 4u32);
                }
                return 0;
            }
        }
    }
    if len >= 4 {
        let bytes = 0i32.to_ne_bytes();
        let mut val_bufs = crate::mm::translated_byte_buffer_mut(&mm, optval, 4);
        let mut current = 0;
        for buf in val_bufs.iter_mut() {
            let copy_len = buf.len().min(4 - current);
            buf[..copy_len].copy_from_slice(&bytes[current..current + copy_len]);
            current += copy_len;
            if current == 4 { break; }
        }
        crate::mm::translated_write(&mm, optlen, 4u32);
    }

    0
}
