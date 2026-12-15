use crate::fs::OpenFlags;
use alloc::vec::Vec;
use crate::fs::{PollEvents, PollQueue};
use crate::syscall::errno::Errno;
use super::{create_file_in_dentry, Dentry, File, OSInode, Pipe, Stat};
use crate::mm::UserBuffer;
use alloc::collections::BTreeMap;
use alloc::string::String;
use alloc::sync::Arc;
use lazy_static::lazy_static;
use spin::Mutex;

pub const S_IFIFO: u32 = 0o010000;
pub const S_IFMT: u32 = 0o170000;

lazy_static! {
	static ref NAMED_PIPES: Mutex<BTreeMap<u64, (Arc<Pipe>, Arc<Pipe>)>> = Mutex::new(BTreeMap::new());
}

struct NamedPipeDuplex {
	read_end: Arc<Pipe>,
	write_end: Arc<Pipe>,
}

impl File for NamedPipeDuplex {

	fn readable(&self) -> bool { true }
	fn writable(&self) -> bool { true }
	fn read(&self, buf: UserBuffer, nonblock: bool) -> Result<usize, Errno> { self.read_end.read(buf, nonblock) }
	fn write(&self, buf: UserBuffer, flags: OpenFlags) -> Result<usize, Errno> { self.write_end.write(buf, flags) }

	fn get_stat(&self) -> Stat { self.read_end.get_stat() }
	fn poll(&self, interests: PollEvents) -> PollEvents {
        self.read_end.poll(interests) | self.write_end.poll(interests)
    }
    fn poll_wait_queues(&self, interests: PollEvents) -> Vec<PollQueue> {
        let mut queues = self.read_end.poll_wait_queues(interests);
        queues.extend(self.write_end.poll_wait_queues(interests));
        queues
    }
}

fn ensure_named_pipe(ino: u64) -> (Arc<Pipe>, Arc<Pipe>) {
	let mut pipes = NAMED_PIPES.lock();
	pipes.entry(ino).or_insert_with(super::make_pipe).clone()
}

pub fn is_fifo_mode(mode: u32) -> bool {
	(mode & S_IFMT) == S_IFIFO
}

pub fn create_fifo_in_dentry(parent: &Arc<Dentry>, name: String, mode: u32) -> Result<Arc<Dentry>, Errno> {
	let dentry = create_file_in_dentry(parent, name, mode)?;
	ensure_named_pipe(dentry.inode.get_stat().ino);
	Ok(dentry)
}

pub fn open_fifo_file(inode: &OSInode, readable: bool, writable: bool) -> Arc<dyn File> {
	let ino = inode.inode().get_stat().ino;
	let (read_end, write_end) = ensure_named_pipe(ino);
	match (readable, writable) {
		(true, false) => read_end,
		(false, true) => write_end,
		(true, true) | (false, false) => Arc::new(NamedPipeDuplex { read_end, write_end }),
	}
}
