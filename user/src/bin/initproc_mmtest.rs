#![no_std]
#![no_main]

#[macro_use]
extern crate user_lib;

use user_lib::{
    close, exit, fork, read, syscall, syscall6, waitpid, yield_, SYSCALL_MMAP, SYSCALL_MREMAP,
    SYSCALL_MUNMAP, SYSCALL_PIPE,
};

const SYS_MPROTECT: usize = 226;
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
        [addr, length, PROT_READ_WRITE, flags, usize::MAX, 0],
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
        syscall(
            SYS_MINCORE,
            [base, 2 * PAGE_SIZE + 1, buf.as_mut_ptr() as usize],
        )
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
    if readonly != 0
        || denied != EFAULT
        || !intact
        || writable != 0
        || restored != 0
        || unsafe { core::ptr::read_volatile(middle as *const u8) } != 1
        || query(&mut bits) != 0
        || bits != [0, 1, 0]
    {
        println!(
            "MAPPING_QUERY_REGRESSION split failed ro={} denied={} rw={} restored={} bits={:?}",
            readonly, denied, writable, restored, bits
        );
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
        core::ptr::write_volatile((old + PAGE_SIZE) as *mut usize, 0xfedc_ba98_7654_3210);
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
        core::ptr::write_volatile((moved + 2 * PAGE_SIZE) as *mut usize, 0xa5a5_a5a5_a5a5_a5a5);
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
        let mut hole = [0xffu8; 4];
        let shrunk = syscall(46, [fd, size - 1, 0]);
        let extended = syscall(46, [fd, size + 3, 0]);
        let zeroed = syscall6(
            67,
            [fd, hole.as_mut_ptr() as usize, hole.len(), size - 1, 0, 0],
        );
        if shrunk != 0 || extended != 0 || zeroed != 4 || hole != [0; 4] {
            println!(
                "MEMFD_FRAME_REGRESSION truncate {:?} {:?}",
                [shrunk, extended, zeroed],
                hole
            );
            close(fd);
            return 1;
        }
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

// Shared page writes and positioned reads must see the same cached frame.
fn shared_page_regression(fd: usize) -> bool {
    const MAP_SHARED: usize = 1;
    if syscall(46, [fd, PAGE_SIZE, 0]) != 0 {
        return false;
    }
    let addr = syscall6(
        SYSCALL_MMAP,
        [0, PAGE_SIZE, PROT_READ_WRITE, MAP_SHARED, fd, 0],
    );
    if addr < 0 {
        return false;
    }
    let last = (addr as usize + PAGE_SIZE - 1) as *mut u8;
    let zero = unsafe { last.read_volatile() } == 0;
    unsafe { last.write_volatile(0x5a) };
    let mut byte = 0u8;
    let n = syscall6(
        67,
        [fd, &mut byte as *mut u8 as usize, 1, PAGE_SIZE - 1, 0, 0],
    );
    let unmapped = syscall(SYSCALL_MUNMAP, [addr as usize, PAGE_SIZE, 0]);
    zero && n == 1 && byte == 0x5a && unmapped == 0
}

fn readonly_mapping_regression(fd: usize) -> bool {
    const MAP_SHARED: usize = 1;
    const MAP_PRIVATE: usize = 2;
    let shared = syscall6(SYSCALL_MMAP, [0, PAGE_SIZE, 1, MAP_SHARED, fd, 0]);
    let private = syscall6(
        SYSCALL_MMAP,
        [0, PAGE_SIZE, PROT_READ_WRITE, MAP_PRIVATE, fd, 0],
    );
    close(fd);
    if shared < 0 || private < 0 {
        return false;
    }
    // Both first faults happen after close. Private writes must stay private.
    let original = unsafe { (private as *const u8).read_volatile() };
    unsafe { (private as *mut u8).write_volatile(0x42) };
    let byte = unsafe { (shared as *const u8).read_volatile() };
    let denied = syscall(SYS_MPROTECT, [shared as usize, PAGE_SIZE, PROT_READ_WRITE]);
    let a = syscall(SYSCALL_MUNMAP, [shared as usize, PAGE_SIZE, 0]);
    let b = syscall(SYSCALL_MUNMAP, [private as usize, PAGE_SIZE, 0]);
    original == b'i' && byte == original && denied == -13 && a == 0 && b == 0
}

fn shm_mapping_regression() -> bool {
    const SYS_SHMGET: usize = 194;
    const SYS_SHMDT: usize = 195;
    const SYS_SHMAT: usize = 196;
    const SYS_SHMCTL: usize = 197;
    const SHM_RDONLY: usize = 0o10000;
    let id = syscall(SYS_SHMGET, [0, PAGE_SIZE, 0o1600]);
    if id < 0 {
        return false;
    }
    let rw = syscall(SYS_SHMAT, [id as usize, 0, 0]);
    let ro = syscall(SYS_SHMAT, [id as usize, 0, SHM_RDONLY]);
    let mut ok = rw > 0 && ro > 0;
    if ok {
        unsafe { (rw as *mut u8).write_volatile(0x42) };
        let byte = unsafe { (ro as *const u8).read_volatile() };
        let denied = syscall(SYS_MPROTECT, [ro as usize, PAGE_SIZE, PROT_READ_WRITE]);
        ok = byte == 0x42 && denied == -13;
    }
    for addr in [rw, ro] {
        if addr > 0 {
            ok &= syscall(SYS_SHMDT, [addr as usize, 0, 0]) == 0;
        }
    }
    let removed = syscall(SYS_SHMCTL, [id as usize, 0, 0]);
    ok && removed == 0
}

fn descriptor_regression(fd: usize) -> bool {
    const O_APPEND: usize = 0o2000;
    const O_NONBLOCK: usize = 0o4000;
    let fcntl = |fd, cmd, arg| syscall(25, [fd, cmd, arg]);
    let alias = syscall(23, [fd, 0, 0]);
    let cloexec = fcntl(fd, 1030, 0);
    if alias < 0 || cloexec < 0 {
        return false;
    }
    let alias = alias as usize;
    let cloexec = cloexec as usize;
    let mut ok = fcntl(alias, 1, 0) == 0 && fcntl(cloexec, 1, 0) == 1;
    ok &= fcntl(fd, 3, 0) as usize & (0o100 | 0o1000 | 3) == 2;
    ok &= syscall(24, [fd, alias, 0o2000000]) == alias as isize;
    ok &= fcntl(alias, 1, 0) == 1 && fcntl(fd, 1, 0) == 0;
    ok &= fcntl(alias, 4, O_APPEND) == 0 && fcntl(fd, 3, 0) as usize & O_APPEND != 0;
    let write = |fd, b: &[u8]| syscall(64, [fd, b.as_ptr() as usize, b.len()]);
    ok &= write(fd, b"a") == 1 && syscall(62, [fd, 0, 0]) == 0 && write(cloexec, b"b") == 1;
    let mut data = [0u8; 2];
    ok &= syscall6(67, [fd, data.as_mut_ptr() as usize, 2, 0, 0, 0]) == 2 && data == *b"ab";
    let child = fork();
    if child == 0 {
        exit(if fcntl(alias, 4, O_NONBLOCK) == 0 {
            0
        } else {
            1
        });
    }
    let mut status = -1;
    ok &= child > 0 && waitpid(child as usize, &mut status) == child && status == 0;
    ok &= fcntl(fd, 3, 0) as usize & (O_NONBLOCK | O_APPEND) == O_NONBLOCK;
    let disabled = 0i32;
    ok &= syscall(29, [cloexec, 0x5421, &disabled as *const i32 as usize]) == 0;
    ok &= fcntl(alias, 3, 0) as usize & O_NONBLOCK == 0;
    close(alias);
    close(cloexec);
    ok && syscall(46, [fd, 0, 0]) == 0 && syscall(62, [fd, 0, 0]) == 0
}

fn poll_regression() -> i32 {
    const IN: u16 = 1;
    const OUT: u16 = 4;
    const ERR: u16 = 8;
    const HUP: u16 = 16;
    #[repr(C)]
    struct PollFd {
        fd: i32,
        events: u16,
        revents: u16,
    }
    let timeout = [0usize; 2];
    let poll = |fd: usize, events: u16| {
        let mut pfd = PollFd {
            fd: fd as i32,
            events,
            revents: 0,
        };
        let n = syscall6(
            73,
            [
                &mut pfd as *mut _ as usize,
                1,
                timeout.as_ptr() as usize,
                0,
                0,
                0,
            ],
        );
        (n, pfd.revents)
    };
    let mut fds = [0u32; 2];
    if syscall(SYSCALL_PIPE, [fds.as_mut_ptr() as usize, 0, 0]) != 0 {
        return 1;
    }
    let [rx, tx] = fds.map(|fd| fd as usize);
    let ep = syscall(20, [0, 0, 0]);
    if ep < 0 || poll(rx, IN | OUT) != (0, 0) || poll(tx, IN | OUT) != (1, OUT) {
        return 1;
    }
    let ep = ep as usize;
    let ctl = |op, events| {
        let ev = [events, 42u64];
        syscall6(21, [ep, op, rx, ev.as_ptr() as usize, 0, 0])
    };
    let wait = || {
        let mut ev = [0u64; 2];
        let n = syscall6(22, [ep, ev.as_mut_ptr() as usize, 1, 0, 0, 0]);
        (n, ev)
    };
    if ctl(1, 1 | 1 << 30) != 0 || wait().0 != 0 {
        return 1;
    }
    let child = fork();
    if child == 0 {
        close(rx);
        close(ep);
        let delay = [0usize, 10_000_000];
        syscall(101, [delay.as_ptr() as usize, 0, 0]);
        let n = syscall(64, [tx, b"x".as_ptr() as usize, 1]);
        close(tx);
        exit(if n == 1 { 0 } else { 1 });
    }
    if child < 0 {
        return 1;
    }
    let mut rfds = 1usize << rx;
    let limit = [1usize, 0];
    let ready = syscall6(
        72,
        [
            rx + 1,
            &mut rfds as *mut _ as usize,
            0,
            0,
            limit.as_ptr() as usize,
            0,
        ],
    );
    let mut status = -1;
    if waitpid(child as usize, &mut status) != child || status != 0 || ready != 1 || rfds != 1 << rx
    {
        println!("POLL_REGRESSION pselect {} {} {}", ready, rfds, status);
        return 1;
    }
    if poll(rx, IN) != (1, IN) || wait() != (1, [1, 42]) || wait().0 != 0 || ctl(3, 0) != 0 {
        println!("POLL_REGRESSION oneshot");
        return 1;
    }
    close(tx);
    let mut byte = [0u8; 1];
    if poll(rx, IN) != (1, IN | HUP)
        || wait() != (1, [HUP as u64, 42])
        || read(rx, &mut byte) != 1
        || poll(rx, IN) != (1, HUP)
        || read(rx, &mut byte) != 0
    {
        println!("POLL_REGRESSION hangup");
        return 1;
    }
    // With maxevents=1 the second ready descriptor must remain armed.
    if ctl(2, 0) != 0 {
        return 1;
    }
    let a = syscall(19, [1, 0, 0]);
    let b = syscall(19, [1, 0, 0]);
    for fd in [a, b] {
        let ev = [1u64 | (1 << 30), fd as u64];
        if fd < 0 || syscall6(21, [ep, 1, fd as usize, ev.as_ptr() as usize, 0, 0]) != 0 {
            return 1;
        }
    }
    let first = wait();
    let second = wait();
    if first.0 != 1 || second.0 != 1 || first.1[1] == second.1[1] || wait().0 != 0 {
        println!("POLL_REGRESSION maxevents {:?} {:?}", first, second);
        return 1;
    }
    close(a as usize);
    close(b as usize);
    close(ep);
    close(rx);
    if syscall(SYSCALL_PIPE, [fds.as_mut_ptr() as usize, 0, 0]) != 0 {
        return 1;
    }
    close(fds[0] as usize);
    let broken = poll(fds[1] as usize, 0);
    close(fds[1] as usize);
    if broken != (1, ERR) {
        return 1;
    }
    println!("POLL_REGRESSION pass");
    0
}

fn path_regression() -> i32 {
    const AT_FDCWD: usize = (-100isize) as usize;
    const BAD_FD: usize = (-1isize) as usize;
    const NOFOLLOW: usize = 0o400000;
    let open =
        |dir, path: &[u8], flags| syscall6(56, [dir, path.as_ptr() as usize, flags, 0o600, 0, 0]);
    let mkdir = |dir, path: &[u8]| syscall(34, [dir, path.as_ptr() as usize, 0o700]);
    let unlink = |dir, path: &[u8], flags| syscall(35, [dir, path.as_ptr() as usize, flags]);
    let link = |dir, target: &[u8], name: &[u8]| {
        syscall(36, [target.as_ptr() as usize, dir, name.as_ptr() as usize])
    };
    let root = b"/vfs-at-regression\0";
    if mkdir(AT_FDCWD, root) != 0 {
        return 1;
    }
    let outer = open(BAD_FD, root, 0);
    if outer < 0 || mkdir(outer as usize, b"./sub\0") != 0 {
        return 1;
    }
    let outer = outer as usize;
    let sub = open(outer, b"./sub//.\0", 0);
    let fd = open(outer, b"./data\0", 0o102);
    if sub < 0 || fd < 0 {
        return 1;
    }
    let sub = sub as usize;
    let errors = [
        open(fd as usize, b".\0", 0),
        open(BAD_FD, b"./data\0", 0),
        open(outer, b"data/.\0", 0),
        open(outer, b"data/\0", 0),
        open(outer, b"\0", 0),
        unlink(outer, b"data/\0", 0),
    ];
    close(fd as usize);
    if errors != [-20, -9, -20, -20, -2, -20] {
        println!("PATH_REGRESSION lookup {:?}", errors);
        return 1;
    }
    if link(sub, b"../data\0", b"./link\0") != 0 || link(sub, b"loop\0", b"loop\0") != 0 {
        return 1;
    }
    let fd = open(sub, b"link\0", 0);
    let symlinks = [
        open(sub, b"link\0", NOFOLLOW),
        open(sub, b"link/\0", NOFOLLOW),
        open(sub, b"loop\0", 0),
    ];
    if fd < 0 || symlinks != [-40, -20, -40] {
        println!("PATH_REGRESSION links {} {:?}", fd, symlinks);
        return 1;
    }
    close(fd as usize);
    let moved = syscall6(
        276,
        [
            outer,
            b"./data\0".as_ptr() as usize,
            sub,
            b"./moved\0".as_ptr() as usize,
            0,
            0,
        ],
    );
    if moved != 0 || open(sub, b"link\0", 0) != -2 {
        println!("PATH_REGRESSION rename {}", moved);
        return 1;
    }
    // O_CREAT must follow the dangling link to its target without replacing it.
    let recreated = open(sub, b"link\0", 0o102);
    if recreated < 0 || open(sub, b"link\0", NOFOLLOW) != -40 {
        println!("PATH_REGRESSION dangling {}", recreated);
        return 1;
    }
    close(recreated as usize);
    let cleanup = [
        unlink(outer, b"data\0", 0),
        unlink(sub, b"moved\0", 0),
        unlink(sub, b"link\0", 0),
        unlink(sub, b"loop\0", 0),
        unlink(outer, b"sub\0", 0x200),
        unlink(AT_FDCWD, root, 0x200),
    ];
    close(sub);
    close(outer);
    if cleanup != [0; 6] {
        println!("PATH_REGRESSION cleanup {:?}", cleanup);
        return 1;
    }
    println!("PATH_REGRESSION pass");
    0
}

fn limit_regression() -> bool {
    const GETRLIMIT: usize = 163;
    const SETRLIMIT: usize = 164;
    const PRLIMIT64: usize = 261;
    const STACK: usize = 3;
    let mut saved = [0usize; 2];
    let old = saved.as_mut_ptr() as usize;
    if syscall(GETRLIMIT, [STACK, old, 0]) != 0 || saved[0] == 0 {
        return false;
    }
    let mut next = [saved[0] - 1, saved[1]];
    let ptr = next.as_mut_ptr() as usize;
    // prlimit64 must copy in the new value before returning the old one.
    syscall6(PRLIMIT64, [0, STACK, ptr, ptr, 0, 0]) == 0
        && next == saved
        && syscall(GETRLIMIT, [STACK, ptr, 0]) == 0
        && next[0] == saved[0] - 1
        && syscall(SETRLIMIT, [STACK, old, 0]) == 0
        && syscall(GETRLIMIT, [16, ptr, 0]) == -22
        && syscall(SETRLIMIT, [STACK, 0, 0]) == -14
}

fn robust_regression() -> bool {
    const SET_ROBUST_LIST: usize = 99;
    const GET_ROBUST_LIST: usize = 100;
    const GETTID: usize = 178;
    const SHARED_ANON: usize = 0x01 | 0x20;
    let addr = mmap_anonymous(0, PAGE_SIZE, SHARED_ANON);
    if addr <= 0 {
        return false;
    }
    let word = addr as *mut u32;
    let child = fork();
    if child == 0 {
        // The node follows its futex word. Use a negative offset, as libc does.
        let node = addr as usize + 8;
        let mut list = [node, (-8isize) as usize, 0];
        let head = list.as_mut_ptr() as usize;
        let len = core::mem::size_of_val(&list);
        let mut registered = 0usize;
        let mut size = 0usize;
        unsafe {
            (node as *mut usize).write_volatile(head);
            word.write_volatile(syscall(GETTID, [0; 3]) as u32 | 0x80000000);
        }
        if syscall(SET_ROBUST_LIST, [head, len - 1, 0]) != -22
            || syscall(SET_ROBUST_LIST, [head, len, 0]) != 0
            || syscall(
                GET_ROBUST_LIST,
                [0, &mut registered as *mut _ as usize, &mut size as *mut _ as usize],
            ) != 0
            || registered != head
            || size != len
        {
            exit(1);
        }
        exit(0);
    }
    let mut status = -1;
    let ok = child > 0
        && waitpid(child as usize, &mut status) == child
        && status == 0
        && unsafe { word.read_volatile() } == 0xc0000000;
    syscall(SYSCALL_MUNMAP, [addr as usize, PAGE_SIZE, 0]) == 0 && ok
}

fn socket_regression() -> i32 {
    const SOCKET: usize = 198;
    const ACCEPT: usize = 202;
    for (kind, error) in [(1, -22), (2, -95)] {
        let fd = syscall(SOCKET, [2, kind, 0]);
        if fd < 0 || syscall(ACCEPT, [fd as usize, 0, 0]) != error {
            println!("SOCKET_REGRESSION accept failed kind={}", kind);
            return 1;
        }
        close(fd as usize);
    }
    const SOCKETPAIR: usize = 199;
    for kind in [1, 2] {
        let mut pair = [-1i32; 2];
        let mut data = [0u8; 3];
        if syscall6(SOCKETPAIR, [1, kind, 0, pair.as_mut_ptr() as usize, 0, 0]) != 0
            || pair[0] == pair[1]
            || user_lib::write(pair[0] as usize, b"ipc") != 3
            || read(pair[1] as usize, &mut data) != 3
            || &data != b"ipc"
        {
            println!("SOCKET_REGRESSION failed kind={} pair={:?}", kind, pair);
            return 1;
        }
        close(pair[0] as usize);
        close(pair[1] as usize);
    }
    println!("SOCKET_REGRESSION pass");
    0
}

fn ipc_regression() -> i32 {
    const SHMGET: usize = 194;
    const SHMDT: usize = 195;
    const SHMAT: usize = 196;
    const SHMCTL: usize = 197;
    const MSGGET: usize = 186;
    const MSGCTL: usize = 187;
    const MSGRCV: usize = 188;
    const MSGSND: usize = 189;
    let id = syscall(SHMGET, [0, PAGE_SIZE * 2, 0o600]);
    let addr = syscall(SHMAT, [id as usize, 0, 0]);
    let queue = syscall(MSGGET, [0, 0o600, 0]);
    if id < 0 || addr <= 0 || queue < 0 {
        println!("IPC_REGRESSION setup {} {} {}", id, addr, queue);
        return 1;
    }
    let base = addr as usize;
    let second = (base + PAGE_SIZE) as *mut usize;
    unsafe { second.write_volatile(42) };
    let mut message = [7usize, 99];
    let recv = |msg: &mut [usize; 2], flags| {
        syscall6(MSGRCV, [queue as usize, msg.as_mut_ptr() as usize, 8, 7, flags, 0])
    };
    if recv(&mut message, 0o4000) != -42 {
        println!("IPC_REGRESSION expected ENOMSG");
        return 1;
    }
    let child = fork();
    if child == 0 {
        yield_();
        if unsafe { second.read_volatile() } != 42
            || syscall(SHMDT, [base, 0, 0]) != 0
            || syscall6(MSGSND, [queue as usize, message.as_ptr() as usize, 8, 0, 0, 0]) != 0
            || syscall(97, [0x0800_0000, 0, 0]) != 0
            || syscall(SHMAT, [id as usize, 0, 0]) != -22
        {
            exit(1);
        }
        exit(0);
    }
    let mut status = -1;
    message.fill(0);
    if child < 0 || recv(&mut message, 0) != 8
        || waitpid(child as usize, &mut status) != child || status != 0
        || message != [7, 99]
        || syscall(MSGCTL, [queue as usize, 0, 0]) != 0
        || syscall(SHMCTL, [id as usize, 0, 0]) != 0
        || unsafe { second.read_volatile() } != 42
        || syscall(SHMDT, [base, 0, 0]) != 0
        || syscall(SHMDT, [base, 0, 0]) != -22
        || syscall(SYS_MPROTECT, [base + PAGE_SIZE, PAGE_SIZE, PROT_READ_WRITE]) >= 0
    {
        println!("IPC_REGRESSION failed status={} msg={:?}", status, message);
        return 1;
    }
    println!("IPC_REGRESSION pass");
    0
}

fn signal_sched_regression() -> bool {
    const SETPARAM: usize = 118;
    const GETPARAM: usize = 121;
    const TKILL: usize = 130;
    const SIGPROCMASK: usize = 135;
    const SIGTIMEDWAIT: usize = 137;
    const GETTID: usize = 178;
    let mut priority = -1i32;
    let param = &mut priority as *mut i32 as usize;
    if syscall(GETPARAM, [0, param, 0]) != 0 || priority != 0 {
        return false;
    }
    let invalid = 1i32;
    if syscall(SETPARAM, [0, &invalid as *const i32 as usize, 0]) != -22
        || syscall(SETPARAM, [0, param, 0]) != 0
    {
        return false;
    }
    let mask = 1usize << 9; // SIGUSR1
    let mask_ptr = &mask as *const usize as usize;
    let timeout = [0usize; 2];
    let poll = [mask_ptr, 0, timeout.as_ptr() as usize, 8, 0, 0];
    let tid = syscall(GETTID, [0; 3]) as usize;
    syscall6(SIGPROCMASK, [0, mask_ptr, 0, 8, 0, 0]) == 0
        && syscall6(SIGTIMEDWAIT, poll) == -11
        && syscall(TKILL, [tid, 10, 0]) == 0
        && syscall6(SIGTIMEDWAIT, poll) == 10
        && syscall6(SIGTIMEDWAIT, poll) == -11
}

fn child_wait_regression() -> i32 {
    const WAITID: usize = 95;
    const WAIT4: usize = 260;
    const WEXITED: usize = 4;
    const WNOWAIT: usize = 0x0100_0000;
    let child = fork();
    if child == 0 {
        if !signal_sched_regression() {
            exit(1);
        }
        exit(37);
    }
    if child < 0 {
        return 1;
    }
    let pid = child as usize;
    let mut info = [0i32; 32];
    let mut status = 0i32;
    // Neither an observation nor a failed copyout may consume the exit.
    if syscall6(WAITID, [1, pid, info.as_mut_ptr() as usize, WEXITED | WNOWAIT, 0, 0]) != 0
        || info[4] != child as i32 || info[6] != 37
        || syscall(WAIT4, [pid, usize::MAX, 0]) != -14
        || syscall6(WAITID, [1, pid, usize::MAX, WEXITED, 0, 0]) != -14
        || waitpid(pid, &mut status) != child || status != 37 << 8
        || syscall(WAIT4, [pid, 0, 1]) != -10
    {
        println!("CHILD_WAIT_REGRESSION failed pid={} status={}", child, status);
        return 1;
    }
    println!("SIGNAL_SCHED_REGRESSION pass");
    println!("CHILD_WAIT_REGRESSION pass");
    0
}

fn virtual_fs_regression() -> i32 {
    const AT_FDCWD: usize = (-100isize) as usize;
    let open =
        |path: &[u8], flags| syscall6(56, [AT_FDCWD, path.as_ptr() as usize, flags, 0o600, 0, 0]);
    // Drain small batches so that every directory has to resume from a cookie.
    for (path, expected) in [
        (&b"/proc\0"[..], &b"meminfo"[..]),
        (b"/proc/self\0", b"maps"),
        (b"/proc/self/ns\0", b"pid"),
    ] {
        let fd = open(path, 0);
        if fd < 0 {
            return 1;
        }
        let mut buf = [0u8; 48];
        let mut seen = 0;
        let mut done = false;
        for _ in 0..128 {
            let n = syscall(61, [fd as usize, buf.as_mut_ptr() as usize, buf.len()]);
            if n < 0 || n as usize > buf.len() {
                return 1;
            }
            if n == 0 {
                done = true;
                break;
            }
            let mut offset = 0;
            while offset < n as usize {
                if offset + 20 > n as usize {
                    return 1;
                }
                let len = u16::from_ne_bytes([buf[offset + 16], buf[offset + 17]]) as usize;
                if len < 20 || len % 8 != 0 || offset + len > n as usize {
                    return 1;
                }
                let name = &buf[offset + 19..offset + len];
                if name.split(|b| *b == 0).next() == Some(expected) {
                    seen += 1;
                }
                offset += len;
            }
        }
        close(fd as usize);
        if seen != 1 || !done {
            println!("VIRTUAL_FS_REGRESSION dir {:?} {}", path, seen);
            return 1;
        }
    }
    for (path, prefix) in [
        (&b"/proc/meminfo\0"[..], &b"MemTotal:"[..]),
        (b"/proc/self/status\0", b"Name:"),
        (b"/proc/mounts\0", b"rootfs"),
        (b"/proc/cgroups\0", b"#subsys_name"),
        (b"/proc/sys/kernel/pid_max\0", b"32768"),
    ] {
        let fd = open(path, 0);
        if fd < 0 {
            return 1;
        }
        let mut buf = [0u8; 16];
        let first = read(fd as usize, &mut buf[..2]);
        let rest = read(fd as usize, &mut buf[2..prefix.len()]);
        close(fd as usize);
        if first != 2 || rest != (prefix.len() - 2) as isize || !buf.starts_with(prefix) {
            println!("VIRTUAL_FS_REGRESSION read {:?}", path);
            return 1;
        }
    }
    let path = b"/tmp/p3-sparse\0";
    let link = b"/tmp/p3-link\0";
    let fd = open(path, 0o102);
    if fd < 0 {
        return 1;
    }
    let fd = fd as usize;
    let tail = PAGE_SIZE + 2;
    let mut data = [0xffu8; 4];
    let pread = |dst: &mut [u8]| {
        syscall6(
            67,
            [fd, dst.as_mut_ptr() as usize, dst.len(), tail - 3, 0, 0],
        )
    };
    let ok = syscall6(68, [fd, b"x".as_ptr() as usize, 1, tail, 0, 0]) == 1
        && pread(&mut data) == 4
        && data == [0, 0, 0, b'x']
        && syscall(46, [fd, tail - 1, 0]) == 0
        && syscall(46, [fd, tail + 1, 0]) == 0
        && pread(&mut data) == 4
        && data == [0; 4];
    close(fd);
    if !ok
        || syscall(
            36,
            [
                b"p3-sparse\0".as_ptr() as usize,
                AT_FDCWD,
                link.as_ptr() as usize,
            ],
        ) != 0
    {
        println!("VIRTUAL_FS_REGRESSION sparse {}", ok);
        return 1;
    }
    let linked = open(link, 0);
    if linked < 0 {
        return 1;
    }
    close(linked as usize);
    for name in [&link[..], &path[..]] {
        if syscall(35, [AT_FDCWD, name.as_ptr() as usize, 0]) != 0 {
            return 1;
        }
    }
    println!("VIRTUAL_FS_REGRESSION pass");
    0
}

fn inode_io_regression() -> i32 {
    const AT_FDCWD: usize = (-100isize) as usize;
    let open =
        |path: &[u8], flags| syscall6(56, [AT_FDCWD, path.as_ptr() as usize, flags, 0o600, 0, 0]);
    let invalid = b"invalid";
    let write = |fd: usize| syscall(64, [fd, invalid.as_ptr() as usize, invalid.len()]);
    let adj = open(b"/proc/self/oom_score_adj\0", 2);
    let info = open(b"/proc/meminfo\0", 2);
    let missing = open(b"/proc/no-such-vfs-entry\0", 0);
    let not_dir = open(b"/proc/meminfo/child\0", 0);
    if adj < 0 || info < 0 || missing != -2 || not_dir != -20 {
        println!(
            "INODE_IO_REGRESSION open {:?}",
            [adj, info, missing, not_dir]
        );
        return 1;
    }
    let invalid_write = write(adj as usize);
    let readonly = write(info as usize);
    let metadata = [
        syscall(46, [info as usize, 0, 0]),
        syscall(52, [info as usize, 0o644, 0]),
        syscall6(88, [info as usize, 0, 0, 0, 0, 0]),
    ];
    if metadata != [-30; 3] {
        println!("INODE_IO_REGRESSION readonly {:?}", metadata);
        return 1;
    }
    let mut buf = [0u8; 8];
    let still_readable = read(info as usize, &mut buf);
    close(adj as usize);
    close(info as usize);
    if invalid_write != -22 || readonly != -30 || still_readable <= 0 {
        println!(
            "INODE_IO_REGRESSION proc {:?}",
            [invalid_write, readonly, still_readable]
        );
        return 1;
    }

    // Ext4 logical block numbers are 32 bits. A failed write must not extend the file.
    let path = b"/vfs-io-regression\0";
    if open(path, 0) != -2 {
        println!("INODE_IO_REGRESSION test path already in use");
        return 1;
    }
    let fd = open(path, 0o102);
    if fd < 0 {
        println!("INODE_IO_REGRESSION create {}", fd);
        return 1;
    }
    let fd = fd as usize;
    let metadata = [
        syscall(46, [fd, usize::MAX, 0]),
        syscall(46, [fd, 1usize << 45, 0]),
        syscall(52, [fd, 0o600, 0]),
        syscall6(88, [fd, 0, 0, 0, 0, 0]),
    ];
    if metadata != [-22, -27, 0, 0] {
        println!("INODE_IO_REGRESSION metadata {:?}", metadata);
        return 1;
    }
    if !descriptor_regression(fd) {
        println!("INODE_IO_REGRESSION descriptor");
        return 1;
    }
    let seeks = [
        syscall(62, [fd, usize::MAX, 0]),
        syscall(62, [fd, 0, 99]),
        syscall(62, [fd, isize::MAX as usize, 0]),
        syscall(62, [fd, 1, 1]),
        syscall(62, [fd, 0, 1]),
    ];
    if seeks != [-22, -22, isize::MAX, -75, isize::MAX] {
        println!("INODE_IO_REGRESSION seek {:?}", seeks);
        return 1;
    }
    let huge = syscall6(68, [fd, invalid.as_ptr() as usize, 1, 1usize << 44, 0, 0]);
    let size = syscall(62, [fd, 0, 2]);
    let written = write(fd);
    let received = syscall6(67, [fd, buf.as_mut_ptr() as usize, buf.len(), 0, 0, 0]);
    if !shared_page_regression(fd) {
        println!("INODE_IO_REGRESSION ext4 shared page");
        return 1;
    }
    close(fd);
    let ro = open(path, 0);
    if ro < 0 || !readonly_mapping_regression(ro as usize) {
        println!("INODE_IO_REGRESSION readonly mapping");
        return 1;
    }
    if !shm_mapping_regression() {
        println!("INODE_IO_REGRESSION shm mapping");
        return 1;
    }
    let truncated = open(path, 0o1002);
    if truncated < 0 || syscall(62, [truncated as usize, 0, 2]) != 0 {
        println!("INODE_IO_REGRESSION O_TRUNC");
        return 1;
    }
    close(truncated as usize);
    let removed = syscall(35, [AT_FDCWD, path.as_ptr() as usize, 0]);
    if [huge, size, written, received, removed] != [-27, 0, 7, 7, 0] || &buf[..7] != invalid {
        println!(
            "INODE_IO_REGRESSION ext4 {:?}",
            [huge, size, written, received, removed]
        );
        return 1;
    }
    let dir = b"/tmp/vfs-dir-regression\0".as_ptr() as usize;
    let child = b"/tmp/vfs-dir-regression/child\0";
    if syscall(34, [AT_FDCWD, dir, 0o700]) != 0 {
        println!("INODE_IO_REGRESSION mkdir failed");
        return 1;
    }
    let child_fd = open(child, 0o102);
    if child_fd < 0 {
        println!("INODE_IO_REGRESSION create child {}", child_fd);
        return 1;
    }
    if !shared_page_regression(child_fd as usize) {
        println!("INODE_IO_REGRESSION tmpfs shared page");
        return 1;
    }
    close(child_fd as usize);
    let dir_fd = open(b"/tmp/vfs-dir-regression\0", 0);
    let base = mmap_anonymous(0, PAGE_SIZE * 2, MAP_PRIVATE_ANONYMOUS);
    if dir_fd < 0 || base < 0 {
        return 1;
    }
    let dir_fd = dir_fd as usize;
    let alias = syscall(23, [dir_fd, 0, 0]);
    let second = open(b"/tmp/vfs-dir-regression\0", 0);
    if alias < 0 || second < 0 {
        return 1;
    }
    // A short first window must not advance the directory cursor.
    let ptr = base as usize + PAGE_SIZE - 4;
    let entries = [
        syscall(61, [dir_fd, ptr, 4]),
        syscall(61, [dir_fd, ptr, 128]),
        syscall(61, [alias as usize, ptr, 128]),
        syscall(61, [second as usize, ptr, 128]),
        syscall(62, [alias as usize, 0, 0]),
        syscall(61, [dir_fd, ptr, 128]),
    ];
    close(alias as usize);
    close(second as usize);
    close(dir_fd);
    syscall(SYSCALL_MUNMAP, [base as usize, PAGE_SIZE * 2, 0]);
    if entries[1] <= 0 || entries != [-22, entries[1], 0, entries[1], 0, entries[1]] {
        println!("INODE_IO_REGRESSION getdents {:?}", entries);
        return 1;
    }
    let directory = [
        syscall(35, [AT_FDCWD, dir, 0x200]),
        syscall(35, [AT_FDCWD, child.as_ptr() as usize, 0]),
        syscall(35, [AT_FDCWD, child.as_ptr() as usize, 0]),
        syscall(35, [AT_FDCWD, dir, 0x200]),
    ];
    if directory != [-39, 0, -2, 0] {
        println!("INODE_IO_REGRESSION directory {:?}", directory);
        return 1;
    }
    println!("INODE_IO_REGRESSION pass");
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
    let unsupported = [
        syscall(62, [rx, 0, 0]),
        syscall(61, [rx, dst.as_mut_ptr() as usize, 2]),
        syscall(46, [tx, 0, 0]),
        syscall(29, [rx, 0xffff, 0]),
    ];
    if unsupported != [-29, -20, -22, -25] {
        println!("FILE_IO_REGRESSION pipe errors {:?}", unsupported);
        return 1;
    }
    let pipe_map = syscall6(SYSCALL_MMAP, [0, PAGE_SIZE, 1, 2, rx, 0]);
    let empty = read(rx, &mut dst);
    let positioned_write = syscall6(SYS_PWRITE, [tx, src, 1, 0, 0, 0]);
    let sent = syscall(SYS_WRITE, [tx, src, 1]);
    let positioned_read = syscall6(SYS_PREAD, [rx, dst.as_mut_ptr() as usize, 1, 0, 0, 0]);
    let received = read(rx, &mut dst);
    close(tx);
    let eof = read(rx, &mut dst);
    close(rx);
    let results = [
        pipe_map,
        empty,
        positioned_write,
        sent,
        positioned_read,
        received,
        eof,
    ];
    if results != [-19, -11, -29, 1, -29, 1, 0] || dst[0] != b'x' {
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

    const UFFDIO_API: usize = 0xc018aa3f;
    let uffd = syscall(282, [O_NONBLOCK, 0, 0]);
    if uffd < 0 {
        return 1;
    }
    let fd = uffd as usize;
    let mut message = [0u8; 24];
    if syscall(25, [fd, 3, 0]) as usize & O_NONBLOCK == 0 || read(fd, &mut message) != -11 {
        println!("FILE_IO_REGRESSION userfaultfd nonblock");
        return 1;
    }
    let mut api = [0u64; 3];
    let ptr = api.as_mut_ptr() as usize;
    let bad_api = syscall(29, [fd, UFFDIO_API, ptr]);
    api[0] = 0xaa;
    let ioctls = [
        bad_api,
        syscall(29, [fd, UFFDIO_API, usize::MAX]),
        syscall(29, [fd, UFFDIO_API, ptr]),
    ];
    close(fd);
    if ioctls != [-22, -14, 0] || api[2] != 9 {
        println!("FILE_IO_REGRESSION ioctl {:?} {:?}", ioctls, api);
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

    if !limit_regression() {
        println!("RLIMIT_REGRESSION failed");
        return 1;
    }
    println!("RLIMIT_REGRESSION pass");
    if !robust_regression() {
        println!("ROBUST_REGRESSION failed");
        return 1;
    }
    println!("ROBUST_REGRESSION pass");
    if socket_regression() != 0
        || ipc_regression() != 0
        || child_wait_regression() != 0
        || virtual_fs_regression() != 0
        || path_regression() != 0
        || inode_io_regression() != 0
        || file_io_regression() != 0
        || poll_regression() != 0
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
            println!(
                "MM_CLONE_REGRESSION fork failed round={} ret={}",
                round, pid
            );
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
