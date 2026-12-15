#[repr(C)]
#[derive(zerocopy::FromBytes, Clone, Copy, Default)]
pub struct CloneArgs {
    pub flags: u64,
    pub pidfd: u64,
    pub child_tid: u64,
    pub parent_tid: u64,
    pub exit_signal: u64,
    pub stack: u64,
    pub stack_size: u64,
    pub tls: u64,
    pub set_tid: u64,
    pub set_tid_size: u64,
    pub cgroup: u64,
}

#[repr(C)]
#[derive(zerocopy::FromBytes, Clone, Copy, Default)]
pub(super) struct CloneArgsV0 {
    flags: u64,
    pidfd: u64,
    child_tid: u64,
    parent_tid: u64,
    exit_signal: u64,
    stack: u64,
    stack_size: u64,
    tls: u64,
}

#[repr(C)]
#[derive(zerocopy::FromBytes, Clone, Copy, Default)]
pub(super) struct CloneArgsV1 {
    flags: u64,
    pidfd: u64,
    child_tid: u64,
    parent_tid: u64,
    exit_signal: u64,
    stack: u64,
    stack_size: u64,
    tls: u64,
    set_tid: u64,
    set_tid_size: u64,
}

impl From<CloneArgsV0> for CloneArgs {
    fn from(args: CloneArgsV0) -> Self {
        Self {
            flags: args.flags,
            pidfd: args.pidfd,
            child_tid: args.child_tid,
            parent_tid: args.parent_tid,
            exit_signal: args.exit_signal,
            stack: args.stack,
            stack_size: args.stack_size,
            tls: args.tls,
            ..Default::default()
        }
    }
}

impl From<CloneArgsV1> for CloneArgs {
    fn from(args: CloneArgsV1) -> Self {
        Self {
            flags: args.flags,
            pidfd: args.pidfd,
            child_tid: args.child_tid,
            parent_tid: args.parent_tid,
            exit_signal: args.exit_signal,
            stack: args.stack,
            stack_size: args.stack_size,
            tls: args.tls,
            set_tid: args.set_tid,
            set_tid_size: args.set_tid_size,
            cgroup: 0,
        }
    }
}
