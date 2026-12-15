//! LoongArch 非对齐访问异常模拟。
use super::*;
/// 从 era 获取异常的指令
fn read_faulting_instruction(
    era: usize,
    user_mm: &Option<Arc<MemorySet>>,
) -> Result<u32, &'static str> {
    match user_mm {
        Some(mm) => read_user(mm, era as *const u32).map_err(|_| "invalid instruction address"),
        None => Ok(unsafe { (era as *const u32).read_volatile() }),
    }
}

fn read_ale<T: zerocopy::FromBytes>(
    vaddr: usize,
    user_mm: &Option<Arc<MemorySet>>,
) -> Result<T, &'static str> {
    match user_mm {
        Some(mm) => read_user(mm, vaddr as *const T).map_err(|_| "invalid load address"),
        None => Ok(unsafe { (vaddr as *const T).read_unaligned() }),
    }
}

fn write_ale<T: zerocopy::IntoBytes + zerocopy::Immutable>(
    vaddr: usize,
    value: T,
    user_mm: &Option<Arc<MemorySet>>,
) -> Result<(), &'static str> {
    match user_mm {
        Some(mm) => write_user(mm, vaddr as *mut T, value).map_err(|_| "invalid store address"),
        None => Ok(unsafe { (vaddr as *mut T).write_unaligned(value) }),
    }
}

/// 处理 ALE 未对齐访存异常
/// 参考了往期比赛的一个队伍：https://gitlab.eduxiji.net/educg-group-26011-2376549/T202410699992496-312
/// 具体操作码参考 LoongArch64 架构手册，借由 CodeX 批量实现，具体指令操作在内核态经过了逐项单独测试验证
/// 用户态行为还待进一步验证，但目前没有问题
pub(super) fn handle_ale(
    cx: &mut TrapContext,
    badv: usize,
    is_user: bool,
) -> Result<(), &'static str> {
    let era = cx.get_rt();
    let user_mm = is_user.then(current_user_mm);
    let bad_ins = read_faulting_instruction(era, &user_mm)?;
    let rd = (bad_ins & 0x1F) as usize;
    let opcode_8 = bad_ins >> 24;
    let opcode_10 = bad_ins >> 22;

    match opcode_8 {
        // ldptr/stptr 使用 si14 << 2 的有符号字节偏移。
        0x24 | 0x25 | 0x26 | 0x27 => {
            let rj = ((bad_ins >> 5) & 0x1F) as usize;
            let si14 = (bad_ins >> 10) & 0x3FFF;
            let si14_ext = ((si14 & 0x3FFF) as i64) << 50 >> 50;
            let vaddr = (cx.r[rj] as i64).wrapping_add(si14_ext << 2) as usize;
            if vaddr != badv {
                return Err("ldptr/stptr badv mismatch");
            }
            match opcode_8 {
                0x24 => {
                    if rd != 0 {
                        cx.r[rd] = read_ale::<u32>(vaddr, &user_mm)? as i32 as i64 as usize;
                    }
                }
                0x25 => {
                    let value = if rd != 0 { cx.r[rd] as u32 } else { 0 };
                    write_ale(vaddr, value, &user_mm)?;
                }
                0x26 => {
                    if rd != 0 {
                        cx.r[rd] = read_ale::<u64>(vaddr, &user_mm)? as usize;
                    }
                }
                0x27 => {
                    let value = if rd != 0 { cx.r[rd] as u64 } else { 0 };
                    write_ale(vaddr, value, &user_mm)?;
                }
                _ => unreachable!(),
            }
            cx.set_rt(era + 4);
            return Ok(());
        }
        _ => {}
    }

    match opcode_10 {
        // si12 类型: ld.h/w/d, st.h/w/d, ld.hu/wu
        0x0A1 | 0x0A2 | 0x0A3 | 0x0A5 | 0x0A6 | 0x0A7 | 0x0A9 | 0x0AA => {
            let rj = ((bad_ins >> 5) & 0x1F) as usize;
            let si12 = (bad_ins >> 10) & 0xFFF;
            let si12_ext = ((si12 & 0xFFF) as i64) << 52 >> 52;
            let vaddr = (cx.r[rj] as i64).wrapping_add(si12_ext) as usize;
            if vaddr != badv {
                return Err("si12 badv mismatch");
            }
            match opcode_10 {
                0x0A1 => {
                    if rd != 0 {
                        cx.r[rd] = read_ale::<u16>(vaddr, &user_mm)? as i16 as i64 as usize;
                    }
                }
                0x0A2 => {
                    if rd != 0 {
                        cx.r[rd] = read_ale::<u32>(vaddr, &user_mm)? as i32 as i64 as usize;
                    }
                }
                0x0A3 => {
                    if rd != 0 {
                        cx.r[rd] = read_ale::<u64>(vaddr, &user_mm)? as usize;
                    }
                }
                0x0A5 => {
                    let value = if rd != 0 { cx.r[rd] as u16 } else { 0 };
                    write_ale(vaddr, value, &user_mm)?;
                }
                0x0A6 => {
                    let value = if rd != 0 { cx.r[rd] as u32 } else { 0 };
                    write_ale(vaddr, value, &user_mm)?;
                }
                0x0A7 => {
                    let value = if rd != 0 { cx.r[rd] as u64 } else { 0 };
                    write_ale(vaddr, value, &user_mm)?;
                }
                0x0A9 => {
                    if rd != 0 {
                        cx.r[rd] = read_ale::<u16>(vaddr, &user_mm)? as usize;
                    }
                }
                0x0AA => {
                    if rd != 0 {
                        cx.r[rd] = read_ale::<u32>(vaddr, &user_mm)? as usize;
                    }
                }
                _ => unreachable!(),
            }
        }
        0x0A0 | 0x0A4 | 0x0A8 => return Err("ALE on byte access"),
        _ => {
            let opcode_16 = bad_ins >> 16;
            match opcode_16 {
                0x3804 | 0x3808 | 0x380C | 0x3814 | 0x3818 | 0x381C | 0x3824 | 0x3828 => {
                    let rj = ((bad_ins >> 5) & 0x1F) as usize;
                    let rk = ((bad_ins >> 10) & 0x1F) as usize;
                    let vaddr = cx.r[rj].wrapping_add(cx.r[rk]);
                    if vaddr != badv {
                        return Err("rk badv mismatch");
                    }
                    match opcode_16 {
                        0x3804 => {
                            if rd != 0 {
                                cx.r[rd] = read_ale::<u16>(vaddr, &user_mm)? as i16 as i64 as usize;
                            }
                        }
                        0x3808 => {
                            if rd != 0 {
                                cx.r[rd] = read_ale::<u32>(vaddr, &user_mm)? as i32 as i64 as usize;
                            }
                        }
                        0x380C => {
                            if rd != 0 {
                                cx.r[rd] = read_ale::<u64>(vaddr, &user_mm)? as usize;
                            }
                        }
                        0x3814 => {
                            let value = if rd != 0 { cx.r[rd] as u16 } else { 0 };
                            write_ale(vaddr, value, &user_mm)?;
                        }
                        0x3818 => {
                            let value = if rd != 0 { cx.r[rd] as u32 } else { 0 };
                            write_ale(vaddr, value, &user_mm)?;
                        }
                        0x381C => {
                            let value = if rd != 0 { cx.r[rd] as u64 } else { 0 };
                            write_ale(vaddr, value, &user_mm)?;
                        }
                        0x3824 => {
                            if rd != 0 {
                                cx.r[rd] = read_ale::<u16>(vaddr, &user_mm)? as usize;
                            }
                        }
                        0x3828 => {
                            if rd != 0 {
                                cx.r[rd] = read_ale::<u32>(vaddr, &user_mm)? as usize;
                            }
                        }
                        _ => unreachable!(),
                    }
                }
                0x3800 | 0x3810 | 0x3820 => return Err("ALE on byte access (rk)"),
                _ => return Err("unsupported ALE instruction"),
            }
        }
    }

    cx.set_rt(era + 4);
    Ok(())
}
