#[repr(C)]
#[derive(zerocopy::IntoBytes, zerocopy::Immutable, Debug, Default, Clone, Copy)]
pub struct SigInfo {
    pub si_signo: i32, // 信号编号
    pub si_errno: i32, // 错误码
    pub si_code: i32,  // 信号发送原因
    pub _pad0: i32,
    pub si_pid: i32,
    pub si_uid: u32,
    pub si_status: i32,
    pub _pad1: i32,
    // 余下部分保留给 C ABI 中的 union 字段，整结构保持 128 字节。
    pub _pad: [u64; 12],
}
pub type SigSet = usize;
