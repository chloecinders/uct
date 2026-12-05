use std::ffi::c_void;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};
use std::thread::JoinHandle;

use windows::Win32::Foundation::{CloseHandle, EXCEPTION_STACK_OVERFLOW, HANDLE};
use windows::Win32::System::Diagnostics::Debug::{
    AddVectoredExceptionHandler, EXCEPTION_CONTINUE_SEARCH, EXCEPTION_POINTERS,
    RemoveVectoredExceptionHandler, RtlCaptureStackBackTrace,
};
use windows::Win32::System::LibraryLoader::GetModuleFileNameW;
use windows::Win32::System::Threading::{
    CreateEventW, GetCurrentThreadId, INFINITE, SetEvent, WaitForSingleObject,
};

use crate::log;
use crate::present::module_handle_of;

static HANDLER: AtomicUsize = AtomicUsize::new(0);
static READY: AtomicUsize = AtomicUsize::new(0);
static DONE: AtomicUsize = AtomicUsize::new(0);
static STOP: AtomicBool = AtomicBool::new(false);
static REPORTED: AtomicBool = AtomicBool::new(false);
static THREAD: Mutex<Option<JoinHandle<()>>> = Mutex::new(None);

static STACK: [AtomicUsize; 62] = [const { AtomicUsize::new(0) }; 62];
static STACK_LEN: AtomicUsize = AtomicUsize::new(0);
static FAULT_ADDRESS: AtomicUsize = AtomicUsize::new(0);
static FAULT_THREAD: AtomicU32 = AtomicU32::new(0);

pub fn install() {
    let events = unsafe {
        (
            CreateEventW(None, false, false, None),
            CreateEventW(None, false, false, None),
        )
    };

    let (Ok(ready), Ok(done)) = events else {
        log::write("crash reporter: creating events failed");
        return;
    };

    READY.store(ready.0 as usize, Ordering::Release);
    DONE.store(done.0 as usize, Ordering::Release);
    STOP.store(false, Ordering::Release);
    *THREAD.lock().unwrap_or_else(|e| e.into_inner()) = Some(std::thread::spawn(logger));

    let handler = unsafe { AddVectoredExceptionHandler(1, Some(handler)) };
    HANDLER.store(handler as usize, Ordering::Release);
}

pub fn uninstall() {
    let handler = HANDLER.swap(0, Ordering::AcqRel);

    if handler != 0 {
        unsafe { RemoveVectoredExceptionHandler(handler as *const c_void) };
    }

    STOP.store(true, Ordering::Release);
    let ready = READY.load(Ordering::Acquire);

    if ready != 0 {
        let _ = unsafe { SetEvent(HANDLE(ready as *mut _)) };
    }

    if let Some(thread) = THREAD.lock().unwrap_or_else(|e| e.into_inner()).take() {
        let _ = thread.join();
    }

    for event in [&READY, &DONE] {
        let handled = event.swap(0, Ordering::AcqRel);

        if handled != 0 {
            let _ = unsafe { CloseHandle(HANDLE(handled as *mut _)) };
        }
    }
}

unsafe extern "system" fn handler(info: *mut EXCEPTION_POINTERS) -> i32 {
    let _call = crate::ActiveCall::enter();
    let record = unsafe { (*info).ExceptionRecord };

    if record.is_null()
        || unsafe { (*record).ExceptionCode } != EXCEPTION_STACK_OVERFLOW
        || REPORTED.swap(true, Ordering::AcqRel)
    {
        return EXCEPTION_CONTINUE_SEARCH;
    }

    let mut frames = [std::ptr::null_mut(); 62];
    let frame_count = unsafe { RtlCaptureStackBackTrace(0, &mut frames, None) } as usize;

    for (slot, frame) in STACK.iter().zip(&frames[..frame_count]) {
        slot.store(*frame as usize, Ordering::Relaxed);
    }

    STACK_LEN.store(frame_count, Ordering::Relaxed);
    FAULT_ADDRESS.store(
        unsafe { (*record).ExceptionAddress } as usize,
        Ordering::Relaxed,
    );

    FAULT_THREAD.store(unsafe { GetCurrentThreadId() }, Ordering::Relaxed);
    let (ready, done) = (READY.load(Ordering::Acquire), DONE.load(Ordering::Acquire));

    if ready != 0 && done != 0 {
        unsafe {
            let _ = SetEvent(HANDLE(ready as *mut _));
            WaitForSingleObject(HANDLE(done as *mut _), 3000);
        }
    }

    EXCEPTION_CONTINUE_SEARCH
}

fn logger() {
    loop {
        let ready = READY.load(Ordering::Acquire);

        if ready == 0 {
            return;
        }

        unsafe { WaitForSingleObject(HANDLE(ready as *mut _), INFINITE) };

        if STOP.load(Ordering::Acquire) {
            return;
        }

        let mut text = format!(
            "stack overflow in thread {} at {}; innermost frames:",
            FAULT_THREAD.load(Ordering::Relaxed),
            describe(FAULT_ADDRESS.load(Ordering::Relaxed))
        );

        for frame in STACK.iter().take(STACK_LEN.load(Ordering::Relaxed)) {
            text.push_str("\n    ");
            text.push_str(&describe(frame.load(Ordering::Relaxed)));
        }

        log::write(&text);
        let done = DONE.load(Ordering::Acquire);
        if done != 0 {
            let _ = unsafe { SetEvent(HANDLE(done as *mut _)) };
        }
    }
}

fn describe(address: usize) -> String {
    let Some(module) = module_handle_of(address) else {
        return format!("{address:#x}");
    };

    let mut buf = [0u16; 260];
    let len = unsafe { GetModuleFileNameW(Some(module), &mut buf) } as usize;
    let path = String::from_utf16_lossy(&buf[..len]);
    let name = path.rsplit('\\').next().unwrap_or(&path);

    format!("{name}+{:#x}", address - module.0 as usize)
}
