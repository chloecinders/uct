use std::io::Write;
use std::time::{SystemTime, UNIX_EPOCH};

pub fn write(msg: &str) {
    let path = std::env::temp_dir().join("uct_hook.log");

    if let Ok(mut file) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
    {
        let secs = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|elapsed| elapsed.as_secs_f64())
            .unwrap_or(0.0);

        let _ = writeln!(file, "[{secs:.3}] [pid {}] {msg}", std::process::id());
    }
}
