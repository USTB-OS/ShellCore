pub fn sys_exit_group(exit_code: i32) -> ! {
    crate::process::task::exit::exit_group(exit_code)
}
