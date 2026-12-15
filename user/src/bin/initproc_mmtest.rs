#![no_std]
#![no_main]

#[macro_use]
extern crate user_lib;

use user_lib::{
    close, exit, fork, read, syscall, syscall6, waitpid, yield_, SYSCALL_MMAP, SYSCALL_MREMAP,
    SYSCALL_MUNMAP, SYSCALL_PIPE,
};

const CHILDREN: usize = 16;
const STACK_WORDS: usize = 256;
const PAGE_SIZE: usize = 4096;
const PROT_READ_WRITE: usize = 0x3;
const MAP_PRIVATE_ANONYMOUS: usize = 0x02 | 0x20;
const MAP_FIXED_PRIVATE_ANONYMOUS: usize = MAP_PRIVATE_ANONYMOUS | 0x10;
const MREMAP_MAYMOVE: usize = 0x1;

fn mmap_anonymous(addr: usize, length: usize, flags: usize) -> isize {
    syscall6(
        SYSCALL_MMAP,
        [
            addr,
            length,
            PROT_READ_WRITE,
            flags,
            usize::MAX,
            0,
        ],
    )
}

fn user_access_regression() -> i32 {
    const SYS_CHDIR: usize = 49;
    const SYS_WRITEV: usize = 66;
    const SYS_NANOSLEEP: usize = 101;
    const SYS_CLOCK_GETTIME: usize = 113;
    const SYS_GETTIMEOFDAY: usize = 169;
    const SYS_GETRANDOM: usize = 278;
    const EFAULT: isize = -14;
    const EINVAL: isize = -22;

    let base = mmap_anonymous(0, 2 * PAGE_SIZE, MAP_PRIVATE_ANONYMOUS);
    if base < 0 {
        println!("USER_ACCESS_REGRESSION mmap failed ret={}", base);
        return 1;
    }
    let base = base as usize;
    let boundary = base + PAGE_SIZE;
    // Both the timespec and its first field straddle a page boundary.
    let ts = boundary - 3;
    let ptr = ts as *mut [usize; 2];
    unsafe { ptr.write_unaligned([0, 1_000_000_000]) };
    let invalid_time = syscall(SYS_NANOSLEEP, [ts, 0, 0]);
    let clock = syscall(SYS_CLOCK_GETTIME, [1, ts, 0]);
    let [_, nsec] = unsafe { ptr.read_unaligned() };
    // The NUL terminator is the first byte on the second page.
    unsafe { ((boundary - 1) as *mut [u8; 2]).write(*b"/\0") };
    let path = syscall(SYS_CHDIR, [boundary - 1, 0, 0]);
    // The two pipe fds must be written across the boundary as a pair.
    if syscall(SYSCALL_PIPE, [ts, 0, 0]) != 0 {
        println!("USER_ACCESS_REGRESSION cross-page pipe failed");
        return 1;
    }
    let [rx, tx] = unsafe { (ts as *const [u32; 2]).read_unaligned() };
    if syscall(SYSCALL_MUNMAP, [boundary, PAGE_SIZE, 0]) != 0 {
        println!("USER_ACCESS_REGRESSION munmap failed");
        return 1;
    }
    let prefix = ts as *mut [u8; 3];
    unsafe { prefix.write(*b"///") };
    let bad_read = syscall(SYS_NANOSLEEP, [ts, 0, 0]);
    let bad_write = syscall(SYS_CLOCK_GETTIME, [1, ts, 0]);
    let bad_path = syscall(SYS_CHDIR, [ts, 0, 0]);
    let empty = syscall(SYS_GETRANDOM, [boundary, 0, 0]);
    let bad_pipe = syscall(SYSCALL_PIPE, [ts, 0, 0]);
    let bad_tz = syscall(SYS_GETTIMEOFDAY, [base, ts, 0]);
    // An invalid first iovec writes nothing. A later failure preserves prior progress.
    let iov = [[ts, 3usize], [ts, 4]];
    let bad_iov = syscall(SYS_WRITEV, [tx as usize, iov[1].as_ptr() as usize, 1]);
    let partial = syscall(SYS_WRITEV, [tx as usize, iov.as_ptr() as usize, 2]);
    close(tx as usize);
    let mut data = [0u8; 4];
    let received = read(rx as usize, &mut data);
    close(rx as usize);
    let unchanged = unsafe { prefix.read() } == *b"///";
    let _ = syscall(SYSCALL_MUNMAP, [base, PAGE_SIZE, 0]);
    if [bad_pipe, bad_tz, bad_iov] != [EFAULT; 3]
        || partial != 3
        || received != 3
        || data != *b"///\0"
    {
        println!(
            "USER_ACCESS_REGRESSION pipe={} tz={} writev={} partial={} received={} data={:?}",
            bad_pipe, bad_tz, bad_iov, partial, received, data
        );
        return 1;
    }
    if invalid_time != EINVAL
        || clock != 0
        || nsec >= 1_000_000_000
        || path != 0
        || [bad_read, bad_write, bad_path] != [EFAULT; 3]
        || empty != 0
        || !unchanged
    {
        println!(
            "USER_ACCESS_REGRESSION failed sleep={} clock={} nsec={} path={} faults={:?} empty={} unchanged={}",
            invalid_time, clock, nsec, path, [bad_read, bad_write, bad_path], empty, unchanged
        );
        return 1;
    }
    println!("USER_ACCESS_REGRESSION pass");
    0
}

fn mapping_query_regression() -> i32 {
    const SYS_BRK: usize = 214;
    const SYS_MPROTECT: usize = 226;
    const SYS_MINCORE: usize = 232;
    const ENOMEM: isize = -12;
    const EFAULT: isize = -14;
    let old = syscall(SYS_BRK, [0; 3]);
    if old <= 0
        || syscall(SYS_BRK, [old as usize + PAGE_SIZE, 0, 0]) != old + PAGE_SIZE as isize
        || syscall(SYS_BRK, [old as usize, 0, 0]) != old
        || syscall(SYS_BRK, [0; 3]) != old
    {
        println!("MAPPING_QUERY_REGRESSION brk failed old={}", old);
        return 1;
    }

    let base = mmap_anonymous(0, 3 * PAGE_SIZE, MAP_PRIVATE_ANONYMOUS);
    if base < 0 {
        println!("MAPPING_QUERY_REGRESSION mmap failed ret={}", base);
        return 1;
    }
    let base = base as usize;
    let middle = base + PAGE_SIZE;
    // Querying lazy pages must not fault them in. Round the last partial page up.
    let query = |buf: &mut [u8; 3]| {
        syscall(SYS_MINCORE, [base, 2 * PAGE_SIZE + 1, buf.as_mut_ptr() as usize])
    };
    let mut bits = [0xff; 3];
    let lazy = query(&mut bits) == 0 && bits == [0; 3];
    unsafe { core::ptr::write_volatile(middle as *mut u8, 42) };
    let resident = query(&mut bits) == 0 && bits == [0, 1, 0];
    // Split around a resident middle page. A kernel copy must respect its new
    // protection, and restoring write access must retain its original frame.
    let readonly = syscall(SYS_MPROTECT, [middle, PAGE_SIZE, 1]);
    let denied = syscall(SYS_MINCORE, [base, PAGE_SIZE, middle]);
    let intact = unsafe { core::ptr::read_volatile(middle as *const u8) } == 42;
    let writable = syscall(SYS_MPROTECT, [middle, PAGE_SIZE, PROT_READ_WRITE]);
    let restored = syscall(SYS_MINCORE, [middle, PAGE_SIZE, middle]);
    if readonly != 0 || denied != EFAULT || !intact || writable != 0 || restored != 0
        || unsafe { core::ptr::read_volatile(middle as *const u8) } != 1
        || query(&mut bits) != 0 || bits != [0, 1, 0]
    {
        println!("MAPPING_QUERY_REGRESSION split failed ro={} denied={} rw={} restored={} bits={:?}",
            readonly, denied, writable, restored, bits);
        return 1;
    }
    let bad_output = syscall(SYS_MINCORE, [base, PAGE_SIZE, 1]);
    let removed = syscall(SYSCALL_MUNMAP, [middle, PAGE_SIZE, 0]);
    bits.fill(0xff);
    let hole = query(&mut bits);
    let _ = syscall(SYSCALL_MUNMAP, [base, PAGE_SIZE, 0]);
    let _ = syscall(SYSCALL_MUNMAP, [base + 2 * PAGE_SIZE, PAGE_SIZE, 0]);
    if !lazy
        || !resident
        || bad_output != EFAULT
        || removed != 0
        || hole != ENOMEM
        || bits != [0xff; 3]
    {
        println!(
            "MAPPING_QUERY_REGRESSION lazy={} resident={} bad={} unmap={} hole={} bits={:?}",
            lazy, resident, bad_output, removed, hole, bits
        );
        return 1;
    }
    println!("MAPPING_QUERY_REGRESSION pass");
    0
}

fn mremap_zero_copy_regression() -> i32 {
    const OLD_PAGES: usize = 2;
    const NEW_PAGES: usize = 3;

    let old = mmap_anonymous(0, OLD_PAGES * PAGE_SIZE, MAP_PRIVATE_ANONYMOUS);
    if old < 0 {
        println!("MREMAP_REGRESSION source mmap failed ret={}", old);
        return 1;
    }
    let old = old as usize;
    let blocker = mmap_anonymous(
        old + OLD_PAGES * PAGE_SIZE,
        PAGE_SIZE,
        MAP_FIXED_PRIVATE_ANONYMOUS,
    );
    if blocker < 0 {
        println!("MREMAP_REGRESSION blocker mmap failed ret={}", blocker);
        let _ = syscall(SYSCALL_MUNMAP, [old, OLD_PAGES * PAGE_SIZE, 0]);
        return 1;
    }

    unsafe {
        core::ptr::write_volatile(old as *mut usize, 0x0123_4567_89ab_cdef);
        core::ptr::write_volatile(
            (old + PAGE_SIZE) as *mut usize,
            0xfedc_ba98_7654_3210,
        );
    }

    let moved = syscall6(
        SYSCALL_MREMAP,
        [
            old,
            OLD_PAGES * PAGE_SIZE,
            NEW_PAGES * PAGE_SIZE,
            MREMAP_MAYMOVE,
            0,
            0,
        ],
    );
    if moved < 0 || moved as usize == old {
        println!("MREMAP_REGRESSION move failed old={:#x} ret={}", old, moved);
        let _ = syscall(SYSCALL_MUNMAP, [old, OLD_PAGES * PAGE_SIZE, 0]);
        let _ = syscall(SYSCALL_MUNMAP, [blocker as usize, PAGE_SIZE, 0]);
        return 1;
    }
    let moved = moved as usize;

    let first = unsafe { core::ptr::read_volatile(moved as *const usize) };
    let second = unsafe { core::ptr::read_volatile((moved + PAGE_SIZE) as *const usize) };
    if first != 0x0123_4567_89ab_cdef || second != 0xfedc_ba98_7654_3210 {
        println!(
            "MREMAP_REGRESSION data mismatch first={:#x} second={:#x}",
            first, second
        );
        let _ = syscall(SYSCALL_MUNMAP, [moved, NEW_PAGES * PAGE_SIZE, 0]);
        let _ = syscall(SYSCALL_MUNMAP, [blocker as usize, PAGE_SIZE, 0]);
        return 1;
    }

    unsafe {
        core::ptr::write_volatile(
            (moved + 2 * PAGE_SIZE) as *mut usize,
            0xa5a5_a5a5_a5a5_a5a5,
        );
    }
    let tail = unsafe { core::ptr::read_volatile((moved + 2 * PAGE_SIZE) as *const usize) };
    if tail != 0xa5a5_a5a5_a5a5_a5a5 {
        println!("MREMAP_REGRESSION lazy tail mismatch value={:#x}", tail);
        let _ = syscall(SYSCALL_MUNMAP, [moved, NEW_PAGES * PAGE_SIZE, 0]);
        let _ = syscall(SYSCALL_MUNMAP, [blocker as usize, PAGE_SIZE, 0]);
        return 1;
    }

    let _ = syscall(SYSCALL_MUNMAP, [moved, NEW_PAGES * PAGE_SIZE, 0]);
    let _ = syscall(SYSCALL_MUNMAP, [blocker as usize, PAGE_SIZE, 0]);
    println!("MREMAP_REGRESSION pass");
    0
}

#[inline(never)]
fn exercise_child_stack(round: usize) -> i32 {
    let mut words = [0usize; STACK_WORDS];
    for (index, word) in words.iter_mut().enumerate() {
        *word = round.wrapping_mul(0x10001).wrapping_add(index);
    }

    for _ in 0..4 {
        yield_();
    }

    for (index, word) in words.iter().enumerate() {
        let value = unsafe { core::ptr::read_volatile(word) };
        if value != round.wrapping_mul(0x10001).wrapping_add(index) {
            return 1;
        }
    }
    0
}

// memfd_create is currently implemented only on RISC-V.
#[cfg(target_arch = "riscv64")]
fn memfd_frame_regression() -> i32 {
    const SYS_MEMFD_CREATE: usize = 279;
    const SYS_PREAD64: usize = 67;
    const SYS_PWRITE64: usize = 68;
    const MFD_HUGETLB: usize = 0x4;
    const MFD_HUGE_2MB: usize = 21 << 26;

    for (size, flags) in [(PAGE_SIZE, 0), (1 << 21, MFD_HUGETLB | MFD_HUGE_2MB)] {
        let fd = syscall(SYS_MEMFD_CREATE, [b"frames\0".as_ptr() as usize, flags, 0]);
        if fd < 0 {
            println!("MEMFD_FRAME_REGRESSION size={} create={}", size, fd);
            return 1;
        }
        let fd = fd as usize;
        // Cross the frame boundary and check that the preceding gap was zeroed.
        let src = b"abcd";
        let mut dst = [0xffu8; 6];
        let written = syscall6(
            SYS_PWRITE64,
            [fd, src.as_ptr() as usize, src.len(), size - 2, 0, 0],
        );
        let received = syscall6(
            SYS_PREAD64,
            [fd, dst.as_mut_ptr() as usize, dst.len(), size - 4, 0, 0],
        );
        let position = syscall(62, [fd, 0, 1]);
        close(fd);
        if position != 0 || written != 4 || received != 6 || dst != *b"\0\0abcd" {
            println!(
                "MEMFD_FRAME_REGRESSION size={} write={} read={} data={:?}",
                size, written, received, dst
            );
            return 1;
        }
    }
    println!("MEMFD_FRAME_REGRESSION pass");
    0
}

fn file_io_regression() -> i32 {
    const O_NONBLOCK: usize = 0o4000;
    const SYS_WRITE: usize = 64;
    const SYS_PREAD: usize = 67;
    const SYS_PWRITE: usize = 68;
    let mut fds = [0u32; 2];
    if syscall(SYSCALL_PIPE, [fds.as_mut_ptr() as usize, O_NONBLOCK, 0]) != 0 {
        return 1;
    }
    let [rx, tx] = fds.map(|fd| fd as usize);
    let mut dst = [0u8; 2];
    let src = b"x".as_ptr() as usize;
    let empty = read(rx, &mut dst);
    let positioned_write = syscall6(SYS_PWRITE, [tx, src, 1, 0, 0, 0]);
    let sent = syscall(SYS_WRITE, [tx, src, 1]);
    let positioned_read = syscall6(SYS_PREAD, [rx, dst.as_mut_ptr() as usize, 1, 0, 0, 0]);
    let received = read(rx, &mut dst);
    close(tx);
    let eof = read(rx, &mut dst);
    close(rx);
    let results = [empty, positioned_write, sent, positioned_read, received, eof];
    if results != [-11, -29, 1, -29, 1, 0] || dst[0] != b'x' {
        println!("FILE_IO_REGRESSION pipe {:?}", results);
        return 1;
    }

    let event = syscall(19, [0, O_NONBLOCK, 0]);
    if event < 0 {
        return 1;
    }
    let fd = event as usize;
    let mut bytes = [0u8; 8];
    let one = 1u64.to_ne_bytes();
    let max = u64::MAX.to_ne_bytes();
    let full = (u64::MAX - 1).to_ne_bytes();
    let counter = [
        read(fd, &mut bytes),
        read(fd, &mut dst),
        syscall(SYS_WRITE, [fd, max.as_ptr() as usize, 8]),
        syscall(SYS_WRITE, [fd, full.as_ptr() as usize, 8]),
        syscall(SYS_WRITE, [fd, one.as_ptr() as usize, 8]),
        read(fd, &mut bytes),
    ];
    close(fd);
    if counter != [-11, -22, -22, 8, -11, 8] || bytes != full {
        println!("FILE_IO_REGRESSION eventfd {:?}", counter);
        return 1;
    }

    // Lack of pending UDP data is not a permission error.
    let socket = syscall(198, [2, 2 | O_NONBLOCK, 0]);
    if socket < 0 {
        println!("FILE_IO_REGRESSION socket {}", socket);
        return 1;
    }
    let received = read(socket as usize, &mut dst);
    close(socket as usize);
    if received != -11 {
        println!("FILE_IO_REGRESSION udp {}", received);
        return 1;
    }

    // Block SIGPIPE only in the child so the parent keeps its original mask.
    let pid = fork();
    if pid < 0 {
        return 1;
    }
    if pid == 0 {
        let mask = 1usize << 12;
        if syscall6(135, [0, &mask as *const usize as usize, 0, 8, 0, 0]) != 0
            || syscall(SYSCALL_PIPE, [fds.as_mut_ptr() as usize, 0, 0]) != 0
        {
            exit(1);
        }
        close(fds[0] as usize);
        let ret = syscall(SYS_WRITE, [fds[1] as usize, src, 1]);
        exit(if ret == -32 { 0 } else { 1 });
    }
    let mut status = -1;
    if waitpid(pid as usize, &mut status) != pid || status != 0 {
        println!("FILE_IO_REGRESSION broken pipe status={}", status);
        return 1;
    }
    println!("FILE_IO_REGRESSION pass");
    0
}

#[no_mangle]
fn main() -> i32 {
    println!("MM_CLONE_REGRESSION begin children={}", CHILDREN);

    if file_io_regression() != 0
        || user_access_regression() != 0
        || mapping_query_regression() != 0
        || mremap_zero_copy_regression() != 0
    {
        return 1;
    }
    #[cfg(target_arch = "riscv64")]
    if memfd_frame_regression() != 0 {
        return 1;
    }

    let mut pids = [0usize; CHILDREN];
    for (round, slot) in pids.iter_mut().enumerate() {
        let pid = fork();
        if pid < 0 {
            println!("MM_CLONE_REGRESSION fork failed round={} ret={}", round, pid);
            return 1;
        }
        if pid == 0 {
            exit(exercise_child_stack(round));
        }
        *slot = pid as usize;
    }

    for (round, pid) in pids.iter().copied().enumerate() {
        let mut status = -1;
        let waited = waitpid(pid, &mut status);
        if waited != pid as isize || status != 0 {
            println!(
                "MM_CLONE_REGRESSION wait failed round={} pid={} waited={} status={}",
                round, pid, waited, status
            );
            return 1;
        }
    }

    println!("MM_CLONE_REGRESSION pass");
    0
}
