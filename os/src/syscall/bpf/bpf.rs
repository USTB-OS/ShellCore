use super::*;

pub fn sys_bpf(cmd: usize, attr: *const u8, size: usize) -> isize {
    let mm = current_user_mm();
    match cmd {
        BPF_MAP_CREATE => bpf_map_create(&mm, attr, size),    //创建一个BPF map并返回文件描述符，BPF是用户空间程序与内核空间程序交互的一种机制，BPF map是BPF程序用来存储数据结构的对象
        BPF_MAP_LOOKUP_ELEM => bpf_map_lookup(&mm, attr, size),//在BPF map中查找元素
        BPF_MAP_UPDATE_ELEM => bpf_map_update(&mm, attr, size),//在BPF map中更新元素
        BPF_PROG_LOAD => bpf_prog_load(&mm, attr, size),//加载BPF程序
        _ => Err(Errno::EINVAL),
    }.unwrap_or_else(|err| err.as_isize())
}
