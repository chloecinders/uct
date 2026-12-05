use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicPtr, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use uct_shared::{CombatStatus, HookStatus, Mapping, UnloadRequest};

use windows::Win32::Foundation::{
    CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE, HINSTANCE, HMODULE, WAIT_OBJECT_0,
};
use windows::Win32::System::LibraryLoader::{DisableThreadLibraryCalls, FreeLibraryAndExitThread};
use windows::Win32::System::SystemInformation::GetTickCount64;
use windows::Win32::System::SystemServices::DLL_PROCESS_ATTACH;
use windows::Win32::System::Threading::{
    CreateEventW, EVENT_MODIFY_STATE, GetCurrentProcessId, OpenEventW, OpenProcess,
    PROCESS_SYNCHRONIZE, SetEvent, WaitForSingleObject,
};
use windows::Win32::UI::WindowsAndMessaging::{FindWindowExW, GetWindowThreadProcessId};
use windows::core::{BOOL, HSTRING, w};

mod combat;
mod crash;
mod detour;
mod game;
mod input;
mod log;
mod present;
mod rawfile;
mod render;
mod scanner;

static MODULE: AtomicUsize = AtomicUsize::new(0);
static ACTIVE_CALLS: AtomicUsize = AtomicUsize::new(0);
static UNLOADING: AtomicBool = AtomicBool::new(false);

#[unsafe(no_mangle)]
extern "system" fn DllMain(module: HINSTANCE, reason: u32, _reserved: *mut c_void) -> BOOL {
    if reason == DLL_PROCESS_ATTACH {
        MODULE.store(module.0 as usize, Ordering::Release);

        unsafe {
            let _ = DisableThreadLibraryCalls(module.into());
        }

        std::thread::spawn(run);
    }

    BOOL(1)
}

pub struct ActiveCall;

impl ActiveCall {
    pub fn enter() -> Self {
        ACTIVE_CALLS.fetch_add(1, Ordering::AcqRel);
        ActiveCall
    }
}

impl Drop for ActiveCall {
    fn drop(&mut self) {
        ACTIVE_CALLS.fetch_sub(1, Ordering::AcqRel);
    }
}

pub fn unloading() -> bool {
    UNLOADING.load(Ordering::Acquire)
}

static CONNECTED: AtomicBool = AtomicBool::new(false);
static CONNECTION: AtomicU32 = AtomicU32::new(0);

pub fn connected() -> bool {
    CONNECTED.load(Ordering::Acquire)
}

pub fn connection() -> u32 {
    CONNECTION.load(Ordering::Acquire)
}

fn set_connected(on: bool) {
    if on {
        CONNECTION.fetch_add(1, Ordering::AcqRel);
    }
    CONNECTED.store(on, Ordering::Release);
}

fn run() {
    let pid = unsafe { GetCurrentProcessId() };
    let Some(guard) = claim(&format!("Local\\uct-hook-active-{pid}")) else {
        log::write("another uct hook is active");
        return;
    };

    let resident = std::env::var_os("UCT_RESIDENT").is_some();

    log::write(if resident {
        "loaded at game start"
    } else {
        "loaded"
    });

    crash::install();

    if resident {
        let mark = claim(&format!("Local\\uct-hook-resident-{pid}"));
        let addrs = start_recording();
        let loader = serve_apps(pid, addrs);

        log::write("unloading for a reload");
        let complete = uninstall();

        if let Some(mapping) = mapping() {
            let header = mapping.header();

            header.hook_pid.store(0, Ordering::Release);
            header
                .hook_status
                .store(HookStatus::None as u32, Ordering::Release);
            header
                .combat_status
                .store(CombatStatus::None as u32, Ordering::Release);
            header
                .unload_request
                .store(UnloadRequest::None as u32, Ordering::Release);
        }

        drop_mapping();

        unsafe {
            let _ = CloseHandle(guard);

            if let Some(mark) = mark {
                let _ = CloseHandle(mark);
            }

            let _ = SetEvent(loader);
            let _ = CloseHandle(loader);
        }

        if complete {
            log::write("unloaded");
            unload_library();
        }

        log::write("a different hook was installed; loaded but inactive");

        return;
    }

    let Some(mapping) = wait_for_mapping() else {
        log::write("uct shared memory is missing; unloading");
        let _ = unsafe { CloseHandle(guard) };
        unload_library();
    };

    let header = mapping.header();
    header.hook_pid.store(pid, Ordering::Release);
    set_connected(true);

    let addrs = start_recording();

    let status = if addrs.is_some() {
        CombatStatus::Recording
    } else {
        CombatStatus::Failed
    };

    header.combat_status.store(status as u32, Ordering::Release);

    let mut present_ok = false;

    while !game_started(pid, addrs.as_ref()) {
        if UnloadRequest::from_u32(header.unload_request.load(Ordering::Acquire))
            != UnloadRequest::None
        {
            break;
        }
        std::thread::sleep(Duration::from_millis(250));
    }

    let install = if UnloadRequest::from_u32(header.unload_request.load(Ordering::Acquire))
        != UnloadRequest::None
    {
        Err("uct app requesting unload".to_string())
    } else {
        present::install()
    };

    match install {
        Ok(()) => {
            present_ok = true;
            log::write("Present hook installed");
        }

        Err(e) => {
            log::write(&format!("installing Present hook failed: {e}"));
            header
                .hook_status
                .store(HookStatus::Failed as u32, Ordering::Release);
        }
    }

    if !present_ok {
        header
            .hook_status
            .store(HookStatus::Failed as u32, Ordering::Release);
    }

    wait_for_app_exit(header);
    set_connected(false);
    log::write("unloading");
    let complete = uninstall();

    header.hook_pid.store(0, Ordering::Release);
    header
        .hook_status
        .store(HookStatus::None as u32, Ordering::Release);
    header
        .combat_status
        .store(CombatStatus::None as u32, Ordering::Release);
    header
        .unload_request
        .store(UnloadRequest::None as u32, Ordering::Release);
    drop_mapping();

    let _ = unsafe { CloseHandle(guard) };

    if complete {
        log::write("unloaded");
        unload_library();
    }

    log::write("a different hook was installed; loaded but inactive");
}

fn start_recording() -> Option<game::Addresses> {
    match game::resolve().and_then(|addrs| combat::install(&addrs).map(|()| addrs)) {
        Ok(addrs) => {
            if let Err(e) = rawfile::start() {
                log::write(&format!("starting raw file failed: {e}"));
            }

            scanner::start(addrs);
            log::write("combat hooks installed");
            Some(addrs)
        }

        Err(e) => {
            log::write(&format!("installing combat hooks failed: {e}"));
            None
        }
    }
}

fn serve_apps(pid: u32, addrs: Option<game::Addresses>) -> HANDLE {
    let recording = addrs.is_some();
    let mut present_ok: Option<bool> = None;

    loop {
        std::thread::sleep(Duration::from_millis(500));
        let Some(mapping) = mapping() else { continue };
        let header = mapping.header();
        let request = UnloadRequest::from_u32(header.unload_request.load(Ordering::Acquire));

        if request == UnloadRequest::Reload {
            let name = HSTRING::from(uct_shared::loader_event_name(pid));

            if let Ok(loader) = unsafe { OpenEventW(EVENT_MODIFY_STATE, false, &name) } {
                return loader;
            }
        }

        if request != UnloadRequest::None {
            continue;
        }

        let app_pid = header.app_pid.load(Ordering::Acquire);
        let Ok(app) = (unsafe { OpenProcess(PROCESS_SYNCHRONIZE, false, app_pid) }) else {
            continue;
        };

        let running = unsafe { WaitForSingleObject(app, 0) } != WAIT_OBJECT_0;
        let _ = unsafe { CloseHandle(app) };
        if !running || (present_ok.is_none() && !game_started(pid, addrs.as_ref())) {
            continue;
        }

        let present_ok = *present_ok.get_or_insert_with(|| match present::install() {
            Ok(()) => {
                log::write("Present hook installed");
                true
            }

            Err(e) => {
                log::write(&format!("installing Present hook failed: {e}"));
                false
            }
        });

        log::write(&format!("connected to uct app; pid {app_pid}"));
        header.hook_pid.store(pid, Ordering::Release);
        header.combat_status.store(
            if recording {
                CombatStatus::Recording
            } else {
                CombatStatus::Failed
            } as u32,
            Ordering::Release,
        );

        header.hook_status.store(
            if present_ok {
                HookStatus::Hooked
            } else {
                HookStatus::Failed
            } as u32,
            Ordering::Release,
        );

        set_connected(true);
        wait_for_app_exit(header);
        set_connected(false);

        header.hook_pid.store(0, Ordering::Release);
        header
            .hook_status
            .store(HookStatus::None as u32, Ordering::Release);
        header
            .combat_status
            .store(CombatStatus::None as u32, Ordering::Release);
    }
}

fn game_started(pid: u32, addrs: Option<&game::Addresses>) -> bool {
    has_game_window(pid) && addrs.is_none_or(|addresses| game::territory(addresses) != 0)
}

fn has_game_window(pid: u32) -> bool {
    let mut after = None;

    loop {
        let Ok(window) = (unsafe { FindWindowExW(None, after, w!("FFXIVGAME"), None) }) else {
            return false;
        };

        let mut owner = 0u32;
        unsafe { GetWindowThreadProcessId(window, Some(&mut owner)) };

        if owner == pid {
            return true;
        }

        after = Some(window);
    }
}

fn wait_for_mapping() -> Option<&'static Mapping> {
    let deadline = Instant::now() + Duration::from_secs(10);

    loop {
        if let Some(mapping) = mapping() {
            return Some(mapping);
        }

        if Instant::now() >= deadline {
            return None;
        }

        std::thread::sleep(Duration::from_millis(250));
    }
}

fn wait_for_app_exit(header: &uct_shared::Header) {
    let app_pid = header.app_pid.load(Ordering::Acquire);
    let process = unsafe { OpenProcess(PROCESS_SYNCHRONIZE, false, app_pid) }.ok();

    if process.is_none() {
        log::write(&format!(
            "can't watch the uct app (pid {app_pid}), unloading"
        ));
        return;
    }

    let process = process.unwrap();
    loop {
        if unsafe { WaitForSingleObject(process, 250) } == WAIT_OBJECT_0 {
            log::write("the uct app exited");
            break;
        }

        if UnloadRequest::from_u32(header.unload_request.load(Ordering::Acquire))
            != UnloadRequest::None
        {
            log::write("the uct app asked the hook to unload");
            break;
        }
    }

    let _ = unsafe { CloseHandle(process) };
}

fn uninstall() -> bool {
    UNLOADING.store(true, Ordering::Release);
    scanner::stop();
    crash::uninstall();
    let mut complete = present::uninstall();
    complete &= input::uninstall();
    complete &= combat::uninstall();

    let deadline = Instant::now() + Duration::from_secs(30);
    let mut quiet_since: Option<Instant> = None;

    loop {
        if ACTIVE_CALLS.load(Ordering::Acquire) == 0 {
            let since = *quiet_since.get_or_insert_with(Instant::now);

            if since.elapsed() >= Duration::from_millis(200) {
                break;
            }
        } else {
            quiet_since = None;
        }

        if Instant::now() >= deadline {
            log::write("game threads are still inside the hook after 30 s");
            return false;
        }

        std::thread::sleep(Duration::from_millis(10));
    }

    rawfile::stop();
    render::shutdown();
    present::shutdown();
    combat::shutdown();
    complete
}

fn unload_library() -> ! {
    let module = HMODULE(MODULE.load(Ordering::Acquire) as *mut c_void);
    unsafe { FreeLibraryAndExitThread(module, 0) }
}

fn claim(name: &str) -> Option<HANDLE> {
    let event = unsafe { CreateEventW(None, true, false, &HSTRING::from(name)) }.ok()?;

    if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
        let _ = unsafe { CloseHandle(event) };
        return None;
    }

    Some(event)
}

static MAPPING: AtomicPtr<Mapping> = AtomicPtr::new(std::ptr::null_mut());
static NEXT_OPEN_ATTEMPT_MS: AtomicU64 = AtomicU64::new(0);

fn mapping() -> Option<&'static Mapping> {
    let ptr = MAPPING.load(Ordering::Acquire);

    if !ptr.is_null() {
        return Some(unsafe { &*ptr });
    }

    if unloading() {
        return None;
    }

    let now = unsafe { GetTickCount64() };

    if now < NEXT_OPEN_ATTEMPT_MS.load(Ordering::Relaxed) {
        return None;
    }

    NEXT_OPEN_ATTEMPT_MS.store(now + 1000, Ordering::Relaxed);
    let mapping = Box::into_raw(Box::new(Mapping::open()?));

    match MAPPING.compare_exchange(
        std::ptr::null_mut(),
        mapping,
        Ordering::AcqRel,
        Ordering::Acquire,
    ) {
        Ok(_) => {
            log::write("connected to the uct app");
            Some(unsafe { &*mapping })
        }
        Err(existing) => {
            drop(unsafe { Box::from_raw(mapping) });
            Some(unsafe { &*existing })
        }
    }
}

fn drop_mapping() {
    let ptr = MAPPING.swap(std::ptr::null_mut(), Ordering::AcqRel);
    if !ptr.is_null() {
        drop(unsafe { Box::from_raw(ptr) });
    }
}
