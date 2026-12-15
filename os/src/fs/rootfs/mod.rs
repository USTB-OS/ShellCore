//! 根据启动镜像布局挂载设备、配置文件和兼容目录。
mod compat;
use super::{Dentry, TmpfsDirInode, TmpfsFileInode, VfsInode, ROOT_DENTRY};
use crate::drivers::loopdev::{create_loop_device, LoopControlInode};
use crate::fs::devfs::{NullInode, RtcInode, TtyInode, UrandomInode, ZeroInode};
use alloc::{string::ToString, sync::Arc, vec};
use compat::setup_preliminary_compat_env;

/// 通过 getdents 枚举目录项，将源目录下所有条目的 inode 映射到目标 lib/lib64
fn populate_lib_from_dentries(src: &Arc<Dentry>, lib: &Arc<Dentry>, lib64: &Arc<Dentry>) {
    let mut buf = vec![0u8; 4096];
    let mut offset: usize = 0;
    while let Ok(n) = src.inode.getdents(&mut offset, &mut buf) {
        if n == 0 {
            break;
        }
        let Some(mut data) = buf.get(..n) else {
            return;
        };
        while !data.is_empty() {
            let Some(entry) = super::dir_entry::DirEntry::parse(data) else {
                return;
            };
            data = &data[entry.len..];
            if entry.ino == 0 {
                continue;
            }
            let Ok(name) = core::str::from_utf8(entry.name) else {
                continue;
            };
            if matches!(name, "." | "..") {
                continue;
            }
            let Ok(child) = src.find_tree(name, true) else {
                continue;
            };
            // 仅补齐缺失的库，避免覆盖镜像自带的动态加载器。
            for dir in [lib, lib64] {
                if dir.find_child(name).is_none() {
                    dir.mount_child(name.to_string(), child.inode.clone());
                }
            }
        }
    }
}

#[derive(Clone, Copy, Debug)]
enum RootfsProfile {
    FinalDebian,
    PreliminaryCompat,
    Unknown,
}

fn rootfs_profile(root: &Arc<Dentry>) -> RootfsProfile {
    // The final image is Debian usr-merge and must retain its own `/bin`,
    // `/etc`, and library directories. Prefer it when both layouts coexist.
    if root.find_tree("/usr/bin/bash", true).is_ok()
        && root
            .find_tree("/usr/lib/loongarch64-linux-gnu", true)
            .is_ok()
    {
        RootfsProfile::FinalDebian
    } else if root.find_tree("/musl/busybox", true).is_ok()
        && root.find_tree("/musl/lib", true).is_ok()
    {
        RootfsProfile::PreliminaryCompat
    } else {
        RootfsProfile::Unknown
    }
}

/// Return an existing child, mounting an empty directory only when absent.
///
/// `find_child` must precede `mount_child`: mounts take precedence over disk
/// entries and would otherwise hide files from a complete root filesystem.
fn existing_or_mount_dir(parent: &Arc<Dentry>, name: &str, mode: u32) -> Arc<Dentry> {
    parent
        .find_child(name)
        .unwrap_or_else(|| parent.mount_child(name.to_string(), Arc::new(TmpfsDirInode::new(mode))))
}

/// Mount a kernel-provided compatibility entry only if neither the image nor
/// an earlier mount already provides it.  These entries intentionally live in
/// `mounted_children`, so they overlay but never become lower filesystem
/// dentry-cache entries.
fn mount_if_missing(parent: &Arc<Dentry>, name: &str, inode: Arc<dyn VfsInode>) -> Arc<Dentry> {
    parent
        .find_child(name)
        .unwrap_or_else(|| parent.mount_child(name.to_string(), inode))
}

fn mount_if_missing_or_empty(
    parent: &Arc<Dentry>,
    name: &str,
    inode: Arc<dyn VfsInode>,
) -> Arc<Dentry> {
    if let Some(existing) = parent.find_child(name) {
        if existing.inode.get_size() != 0 {
            return existing;
        }
    }
    parent.mount_child(name.to_string(), inode)
}

fn setup_network_config(root: &Arc<Dentry>) {
    let etc_dentry = existing_or_mount_dir(root, "etc", 0o755);

    #[cfg(any(board = "visionfive2", board = "2k1000"))]
    let resolv_conf_content = "nameserver 223.5.5.5\noptions timeout:2 attempts:2\n";
    #[cfg(not(any(board = "visionfive2", board = "2k1000")))]
    let resolv_conf_content = "nameserver 10.0.2.3\noptions timeout:2 attempts:2\n";
    #[cfg(any(board = "visionfive2", board = "2k1000"))]
    etc_dentry.mount_child(
        "resolv.conf".to_string(),
        Arc::new(TmpfsFileInode::new_with_data(
            resolv_conf_content.as_bytes(),
        )),
    );
    #[cfg(not(any(board = "visionfive2", board = "2k1000")))]
    mount_if_missing_or_empty(
        &etc_dentry,
        "resolv.conf",
        Arc::new(TmpfsFileInode::new_with_data(
            resolv_conf_content.as_bytes(),
        )),
    );
    #[cfg(any(board = "visionfive2", board = "2k1000"))]
    let hosts_content = "127.0.0.1 localhost\n192.168.1.101 shellcore\n";
    #[cfg(not(any(board = "visionfive2", board = "2k1000")))]
    let hosts_content = "127.0.0.1 localhost\n10.0.2.15 shellcore\n";
    mount_if_missing_or_empty(
        &etc_dentry,
        "hosts",
        Arc::new(TmpfsFileInode::new_with_data(hosts_content.as_bytes())),
    );
}

fn setup_common_env(root: &Arc<Dentry>) {
    // Reuse rootfs standard directories. A trimmed image receives only the
    // missing writable directories as Tmpfs, so a full image keeps its shell,
    // env, configuration, and dynamic libraries visible.
    existing_or_mount_dir(root, "tmp", 0o1777);
    existing_or_mount_dir(root, "run", 0o755);
    let var = existing_or_mount_dir(root, "var", 0o755);
    existing_or_mount_dir(&var, "tmp", 0o1777);

    let dev = existing_or_mount_dir(root, "dev", 0o755);
    // Kernel-provided device nodes are mounted overlays, never entries in the
    // lower filesystem dentry cache.
    dev.mount_child("shm".to_string(), Arc::new(TmpfsDirInode::new(0o1777)));
    dev.mount_child("null".to_string(), Arc::new(NullInode::new()));
    dev.mount_child("zero".to_string(), Arc::new(ZeroInode::new()));
    dev.mount_child("rtc".to_string(), Arc::new(RtcInode::new()));
    dev.mount_child("urandom".to_string(), Arc::new(UrandomInode::new()));
    dev.mount_child("random".to_string(), Arc::new(UrandomInode::new()));
    dev.mount_child("tty".to_string(), Arc::new(TtyInode::new()));
    dev.mount_child(
        "loop-control".to_string(),
        Arc::new(LoopControlInode::new()),
    );
    for index in 0..8 {
        dev.mount_child(
            alloc::format!("loop{}", index),
            create_loop_device(None, 0, 0),
        );
    }
}

/// 挂载决赛的 glibc 环境
fn setup_final_glibc_env(root: &Arc<Dentry>) {
    #[cfg(target_arch = "loongarch64")]
    {
        // The image's normal multiarch directory remains authoritative. These
        // aliases support PT_INTERP paths used by LoongArch glibc binaries.
        let usr_lib = root.find_tree("/usr/lib", true);
        let usr_lib64 = root.find_tree("/usr/lib64", true);
        if let (Ok(usr_lib), Ok(usr_lib64)) = (usr_lib, usr_lib64) {
            if let Ok(multiarch_lib) = root.find_tree("/usr/lib/loongarch64-linux-gnu", true) {
                populate_lib_from_dentries(&multiarch_lib, &usr_lib, &usr_lib64);
            }

            let loader = [
                "/opt/qemu-la64/lib/ld-linux-loongarch-lp64d.so.1",
                "/usr/lib/loongarch64-linux-gnu/ld-linux-loongarch-lp64d.so.1",
                "/glibc/lib/ld-linux-loongarch-lp64d.so.1",
            ]
            .iter()
            .find_map(|path| root.find_tree(path, true).ok());
            if let Some(loader) = loader {
                let name = "ld-linux-loongarch-lp64d.so.1".to_string();
                if usr_lib.find_child(&name).is_none() {
                    usr_lib.mount_child(name.clone(), loader.inode.clone());
                }
                if usr_lib64.find_child(&name).is_none() {
                    usr_lib64.mount_child(name, loader.inode.clone());
                }
                info!("[VFS] Installed LoongArch glibc loader aliases");
            } else {
                warn!("[VFS] No LoongArch glibc loader was found in the final image");
            }
        } else {
            warn!("[VFS] Final image is missing /usr/lib or /usr/lib64");
        }
    }
}

/// Set up the mounted root filesystem without assuming a particular contest
/// image layout. The public name is kept for existing boot paths.
pub fn set_up_env_final() {
    let root = ROOT_DENTRY.clone();
    let profile = rootfs_profile(&root);
    info!("[VFS] Setting up rootfs environment: {:?}", profile);
    setup_common_env(&root);
    setup_network_config(&root);

    match profile {
        RootfsProfile::FinalDebian => setup_final_glibc_env(&root),
        RootfsProfile::PreliminaryCompat => setup_preliminary_compat_env(&root),
        RootfsProfile::Unknown => {
            warn!("[VFS] Unknown rootfs layout; installed only non-destructive common environment")
        }
    }

    mount_hugepages();
    info!("[VFS] Rootfs environment ready");
}

/// Compatibility entry point used by older boot and test configurations.
pub fn setup_oscomp_env() {
    set_up_env_final();
}

// 挂载 /sys/kernel/mm/hugepages
fn mount_hugepages() -> Arc<Dentry> {
    let sys = existing_or_mount_dir(&ROOT_DENTRY, "sys", 0o777);
    let kernel = existing_or_mount_dir(&sys, "kernel", 0o777);
    let mm = existing_or_mount_dir(&kernel, "mm", 0o777);
    existing_or_mount_dir(&mm, "hugepages", 0o777)
}
