use std::fs;
use std::io::{self, Write};

fn main() -> io::Result<()> {
    let path = std::env::temp_dir().join(format!("file_io-{}", std::process::id()));
    let mut file = fs::File::create_new(&path)?;
    let result = (|| -> io::Result<_> {
        file.write_all(b"hello")?;
        drop(file);
        fs::read(&path)
    })();
    fs::remove_file(path)?;
    assert_eq!(result?, b"hello");
    println!("file_io passed");
    Ok(())
}
