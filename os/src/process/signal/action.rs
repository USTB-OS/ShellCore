use super::{SignalFlags, MAX_SIG};

#[repr(C, align(16))]
#[derive(zerocopy::IntoBytes, zerocopy::Immutable, zerocopy::FromBytes, Debug, Clone, Copy)]
pub struct SignalAction {
    pub handler: usize,
    pub flags: usize,
    pub mask: SignalFlags,
    pub _pad: u64,
}
impl Default for SignalAction {
    fn default() -> Self {
        Self { handler: 0, flags: 0, mask: SignalFlags::empty(), _pad: 0 }
    }
}
#[derive(Clone)]
pub struct SignalActions { pub table: [SignalAction; MAX_SIG] }
impl SignalActions {
    pub fn new() -> Self { Self { table: [SignalAction::default(); MAX_SIG] } }
}
