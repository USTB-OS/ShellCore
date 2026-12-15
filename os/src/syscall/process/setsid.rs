use super::*;
pub fn sys_setsid() -> isize {
    current_task()
        .unwrap()
        .create_session()
        .map_or_else(|e| e.as_isize(), |sid| sid as isize)
}
