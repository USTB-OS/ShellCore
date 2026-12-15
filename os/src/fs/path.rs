//! 路径遍历只依赖目录项。调用者负责选择相对路径的起点。
use super::{Dentry, ROOT_DENTRY};
use crate::syscall::errno::Errno;
use alloc::{collections::VecDeque, string::String, sync::Arc};

pub(crate) const PATH_MAX_LEN: usize = 4096;
const NAME_MAX_LEN: usize = 255;
const MAX_SYMLINK_DEPTH: usize = 8;

// 末尾的斜杠等价于再查找 "."，要求前一分量为目录，包括软链接展开后的目标。
fn prepend(path: &str, pending: &mut VecDeque<String>) -> Result<(), Errno> {
    if path.len() >= PATH_MAX_LEN {
        return Err(Errno::ENAMETOOLONG);
    }
    if path.ends_with('/') {
        pending.push_front(String::from("."));
    }
    for part in path.rsplit('/').filter(|part| !part.is_empty()) {
        if part.len() > NAME_MAX_LEN {
            return Err(Errno::ENAMETOOLONG);
        }
        pending.push_front(String::from(part));
    }
    Ok(())
}

/// 只有末项缺失才允许创建。保存链接展开后的实际父目录，避免重新遍历原路径。
pub(super) enum Lookup {
    Found(Arc<Dentry>),
    Missing(Arc<Dentry>, String),
}

impl Dentry {
    /// follow_final 仅控制最后一个分量。相对链接从链接所在目录继续解析。
    pub(crate) fn find_tree(
        self: &Arc<Self>,
        path: &str,
        follow_final: bool,
    ) -> Result<Arc<Self>, Errno> {
        match self.walk(path, follow_final)? {
            Lookup::Found(entry) => Ok(entry),
            Lookup::Missing(..) => Err(Errno::ENOENT),
        }
    }

    pub(super) fn walk(self: &Arc<Self>, path: &str, follow_final: bool) -> Result<Lookup, Errno> {
        if path.is_empty() {
            return Err(Errno::ENOENT);
        }
        let mut current = if path.starts_with('/') {
            ROOT_DENTRY.clone()
        } else {
            self.clone()
        };
        let mut pending = VecDeque::new();
        prepend(path, &mut pending)?;
        let mut followed = 0;
        while let Some(part) = pending.pop_front() {
            match part.as_str() {
                "." => continue,
                ".." => {
                    if let Some(parent) = current.parent().upgrade() {
                        current = parent;
                    }
                    continue;
                }
                _ => {}
            }
            let next = match current.lookup_child(&part) {
                Ok(entry) => entry,
                Err(Errno::ENOENT) if pending.is_empty() => {
                    return Ok(Lookup::Missing(current, part))
                }
                Err(err) => return Err(err),
            };
            let stat = next.inode.get_stat();
            let mode = stat.permissions().mode;
            if mode.is_symlink() && (follow_final || !pending.is_empty()) {
                followed += 1;
                if followed > MAX_SYMLINK_DEPTH {
                    return Err(Errno::ELOOP);
                }
                let size = usize::try_from(stat.size).map_err(|_| Errno::EIO)?;
                if size >= PATH_MAX_LEN {
                    return Err(Errno::ENAMETOOLONG);
                }
                let mut bytes = alloc::vec![0; size];
                let n = next.inode.read_at(0, &mut bytes)?;
                if n == 0 {
                    return Err(Errno::ENOENT);
                }
                let target = String::from_utf8_lossy(bytes.get(..n).ok_or(Errno::EIO)?);
                if target.starts_with('/') {
                    current = ROOT_DENTRY.clone();
                }
                prepend(&target, &mut pending)?;
            } else {
                if !pending.is_empty() && !mode.is_dir() {
                    return Err(Errno::ENOTDIR);
                }
                current = next;
            }
        }
        Ok(Lookup::Found(current))
    }

    /// 仅遍历父目录。末项由调用者在持有 namespace_lock 时查找或创建。
    pub(crate) fn resolve_parent(
        self: &Arc<Self>,
        path: &str,
    ) -> Result<(Arc<Self>, String), Errno> {
        if path.is_empty() {
            return Err(Errno::ENOENT);
        }
        if path.len() >= PATH_MAX_LEN {
            return Err(Errno::ENAMETOOLONG);
        }
        let trimmed = path.trim_end_matches('/');
        let (prefix, name) = match trimmed.rsplit_once('/') {
            Some(("", name)) => ("/", name),
            Some(pair) => pair,
            None => (".", trimmed),
        };
        match name {
            "" => return Err(Errno::EBUSY),
            "." | ".." => return Err(Errno::EINVAL),
            _ if name.len() > NAME_MAX_LEN => return Err(Errno::ENAMETOOLONG),
            _ => {}
        }
        let parent = self.find_tree(prefix, true)?;
        if !parent.inode.get_stat().permissions().mode.is_dir() {
            return Err(Errno::ENOTDIR);
        }
        Ok((parent, String::from(name)))
    }
}
