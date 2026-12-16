use super::*;

/// The preliminary images ship these shell launchers without execute bits.
pub(super) fn is_contest_launcher(path: &str) -> bool {
    let Some(name) = path.strip_prefix("/musl/").or_else(|| path.strip_prefix("/glibc/")) else {
        return false;
    };
    matches!(name, "basic/run-all.sh" | "multi.sh" | "tst.sh")
}

/// Linux reads the interpreter command from the first line of a script.  The
/// kernel does not interpret the script itself; it replaces the executable
/// image with the interpreter and passes the script path in the new argv.
pub(super) fn parse_shebang(data: &[u8]) -> Result<Option<(String, Option<String>)>, isize> {
    if !data.starts_with(b"#!") {
        return Ok(None);
    }

    // Linux uses a bounded buffer for binfmt_script.  Requiring the first line
    // to fit avoids silently executing a truncated interpreter path or option.
    const SHEBANG_MAX: usize = 256;
    let search_end = data.len().min(SHEBANG_MAX);
    let Some(line_end) = data[2..search_end]
        .iter()
        .position(|byte| *byte == b'\n')
        .map(|offset| offset + 2)
    else {
        return Err(Errno::ENOEXEC.as_isize());
    };
    let line = core::str::from_utf8(&data[2..line_end])
        .map_err(|_| Errno::ENOEXEC.as_isize())?
        .trim_matches(|character: char| character == ' ' || character == '\t' || character == '\r');
    if line.is_empty() {
        return Err(Errno::ENOEXEC.as_isize());
    }

    let interpreter_end = line
        .find(|character: char| character == ' ' || character == '\t')
        .unwrap_or(line.len());
    let interpreter = line[..interpreter_end].to_string();
    let optional_arg = line[interpreter_end..]
        .trim_matches(|character: char| character == ' ' || character == '\t')
        .to_string();
    Ok(Some((
        interpreter,
        if optional_arg.is_empty() {
            None
        } else {
            Some(optional_arg)
        },
    )))
}

/// Only the first line is relevant for script dispatch.  Keep this separate
/// from ELF loading so exec never needs a whole-file staging buffer.
pub(super) fn read_exec_prefix(file: &FileMapping, limit: usize) -> Result<Vec<u8>, Errno> {
    let size = file.size();
    let mut data = vec![0; size.min(limit)];
    let mut offset = 0;
    while offset < data.len() {
        let read = file.read_at(offset, &mut data[offset..])?;
        if read == 0 || read > data.len() - offset {
            break;
        }
        offset += read;
    }
    data.truncate(offset);
    Ok(data)
}
