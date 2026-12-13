use super::*;

pub fn sys_epoll_ctl(epfd: usize, op: i32, fd: usize, event_ptr: usize) -> isize {
    let task = current_task().unwrap();
    let files = task.inner_exclusive_access().files.clone();
    let fd_table = files.exclusive_access().fds.clone();
    let mm = current_user_mm();

    if op != EPOLL_CTL_DEL && event_ptr == 0 {
        return EFAULT.as_isize();
    }

    if epfd >= fd_table.len() || fd >= fd_table.len() {
        return EBADF.as_isize();
    }

    let epoll_file_dyn = match &fd_table[epfd].file {
        Some(f) => f.clone(),
        None => return EBADF.as_isize(),
    };
    let target_file_dyn = match &fd_table[fd].file {
        Some(f) => f.clone(),
        None => return EBADF.as_isize(),
    };

    let epoll_file = match epoll_file_dyn.as_any().downcast_ref::<EpollFile>() {
        Some(ef) => ef,
        None => return EINVAL.as_isize(),
    };

    if epfd == fd {
        return EINVAL.as_isize();
    }

    let stat = target_file_dyn.get_stat();
    let mode = stat.mode;
    let s_ifmt = 0o170000;
    let s_ifreg = 0o100000;
    let s_ifdir = 0o040000;
    if (mode & s_ifmt) == s_ifreg || (mode & s_ifmt) == s_ifdir {
        return EPERM.as_isize();
    }
    if op == EPOLL_CTL_ADD && target_file_dyn.as_any().is::<EpollFile>() {
        let mut adj: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
        let mut in_degree: BTreeMap<usize, usize> = BTreeMap::new();

        adj.insert(epfd, alloc::vec![fd]);
        in_degree.insert(epfd, 0);
        in_degree.insert(fd, 1);

        for i in 0..fd_table.len() {
            if let Some(f) = &fd_table[i].file {
                if let Some(ep) = f.as_any().downcast_ref::<EpollFile>() {
                    adj.entry(i).or_default();
                    in_degree.entry(i).or_insert(0);

                    let keys: Vec<usize> = ep.interest_list.lock().keys().copied().collect();
                    for target_fd in keys {
                        if target_fd < fd_table.len() {
                            if let Some(t_file) = &fd_table[target_fd].file {
                                if t_file.as_any().is::<EpollFile>() {
                                    adj.entry(i).or_default().push(target_fd);
                                    *in_degree.entry(target_fd).or_insert(0) += 1;
                                    adj.entry(target_fd).or_default();
                                }
                            }
                        }
                    }
                }
            }
        }

        let mut queue = VecDeque::new();
        let mut depth: BTreeMap<usize, usize> = BTreeMap::new();

        for (&node, &deg) in in_degree.iter() {
            if deg == 0 {
                queue.push_back(node);
            }
            depth.insert(node, 1);
        }

        let mut visited_count = 0;
        let mut max_depth = 1;

        while let Some(u) = queue.pop_front() {
            visited_count += 1;
            let d_u = *depth.get(&u).unwrap();
            if d_u > max_depth {
                max_depth = d_u;
            }

            if let Some(neighbors) = adj.get(&u) {
                for &v in neighbors {
                    if let Some(deg) = in_degree.get_mut(&v) {
                        *deg -= 1;
                        if *deg == 0 {
                            queue.push_back(v);
                        }
                    }
                    let d_v = *depth.get(&v).unwrap();

                    if d_u + 1 > d_v {
                        depth.insert(v, d_u + 1);
                    }
                }
            }
        }

        if visited_count != in_degree.len() {
            return Errno::ELOOP.as_isize();
        }

        if max_depth >= 6 {
            return Errno::EINVAL.as_isize();
        }
    }

    let event = if op != 2 {
        // 如果不是 EPOLL_CTL_DEL，就需要读取用户态传来的数据
        //   使用你提供的 translated_ref
        if let Some(ev) = try_translated_read(&mm, event_ptr as *const EpollEvent) {
            ev
        } else {
            return EFAULT.as_isize();
        }
    } else {
        EpollEvent { events: 0, data: 0 }
    };

    let mut list = epoll_file.interest_list.lock();
    let result = match op {
        EPOLL_CTL_ADD => {
            if list.contains_key(&fd) {
                return EEXIST.as_isize();
            }
            list.insert(fd, event);
            epoll_file
                .watched_files
                .lock()
                .insert(fd, target_file_dyn.clone());
            epoll_file.last_ready.lock().remove(&fd);
            epoll_file.oneshot_disabled.lock().remove(&fd);
            0
        }
        EPOLL_CTL_DEL => {
            if list.remove(&fd).is_none() {
                return ENOENT.as_isize();
            }
            epoll_file.watched_files.lock().remove(&fd);
            epoll_file.last_ready.lock().remove(&fd);
            epoll_file.oneshot_disabled.lock().remove(&fd);
            0
        }
        EPOLL_CTL_MOD => {
            if !list.contains_key(&fd) {
                return ENOENT.as_isize();
            }
            list.insert(fd, event);
            // Keep the original open-file description.  A MOD operates on
            // the registration already present in this epoll instance.
            epoll_file.last_ready.lock().remove(&fd);
            epoll_file.oneshot_disabled.lock().remove(&fd);
            0
        }
        _ => EINVAL.as_isize(),
    };
    drop(list);
    if result == 0 {
        epoll_file.wake_waiters();
    }
    result
}
