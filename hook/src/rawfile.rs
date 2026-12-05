use std::fs::File;
use std::io::Write;
use std::os::windows::fs::OpenOptionsExt;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;
use std::time::Duration;

use uct_shared::rawlog;

use crate::log;

static PENDING: Mutex<Vec<u8>> = Mutex::new(Vec::new());
static STOP: AtomicBool = AtomicBool::new(false);
static THREAD: Mutex<Option<JoinHandle<()>>> = Mutex::new(None);

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

pub fn start() -> Result<(), String> {
    let dir = rawlog::raw_dir();
    std::fs::create_dir_all(&dir).map_err(|e| format!("creating {}: {e}", dir.display()))?;

    let now = uct_shared::time::now_ms();
    let (year, month, day) = uct_shared::time::civil_from_days(now.div_euclid(86400000));
    let secs = now.rem_euclid(86400000) / 1000;

    let stem = format!(
        "{year:04}{month:02}{day:02}-{:02}{:02}{:02}_{}",
        secs / 3600,
        secs / 60 % 60,
        secs % 60,
        std::process::id(),
    );

    let mut attempt = 1;

    let (path, mut file) = loop {
        let name = if attempt == 1 {
            format!("{stem}.uctraw")
        } else {
            format!("{stem}-{attempt}.uctraw")
        };

        let path = dir.join(name);

        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .share_mode(1)
            .open(&path)
        {
            Ok(file) => break (path, file),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists && attempt < 100 => {
                attempt += 1
            }
            Err(e) => return Err(format!("creating {}: {e}", path.display())),
        }
    };

    file.write_all(&rawlog::file_header(now as u64))
        .map_err(|e| format!("writing {}: {e}", path.display()))?;
    log::write(&format!("recording to {}", path.display()));

    STOP.store(false, Ordering::Release);
    let handle = std::thread::spawn(move || writer(file));
    *lock(&THREAD) = Some(handle);

    Ok(())
}

pub fn stop() {
    STOP.store(true, Ordering::Release);

    if let Some(handle) = lock(&THREAD).take() {
        let _ = handle.join();
    }
}

pub fn push(record: &[u8]) {
    let mut pending = lock(&PENDING);

    if pending.len() < (64 << 20) {
        rawlog::push_record(&mut pending, record);
    }
}

fn writer(mut file: File) {
    let mut failed = false;

    loop {
        let stopping = STOP.load(Ordering::Acquire);

        if !stopping {
            std::thread::sleep(Duration::from_millis(250));
        }

        let records = std::mem::take(&mut *lock(&PENDING));

        if !records.is_empty() && !failed {
            if let Err(e) = file.write_all(&rawlog::encode_block(&records)) {
                log::write(&format!("writing raw file failed; recording stopped: {e}"));
                failed = true;
            }
        }

        if stopping {
            break;
        }
    }
}
