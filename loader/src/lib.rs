use std::ffi::c_void;
use std::sync::atomic::{AtomicUsize, Ordering};

use windows::Win32::Foundation::{HINSTANCE, HMODULE, WAIT_OBJECT_0};
use windows::Win32::System::LibraryLoader::{
    DisableThreadLibraryCalls, GetModuleFileNameW, GetProcAddress, LoadLibraryW,
};
use windows::Win32::System::SystemInformation::GetSystemDirectoryW;
use windows::Win32::System::SystemServices::DLL_PROCESS_ATTACH;
use windows::Win32::System::Threading::{
    CreateEventW, GetCurrentProcessId, INFINITE, WaitForSingleObject,
};
use windows::core::{BOOL, HSTRING, PCSTR};

#[used]
static MARKER: [u8; 28] = *b"uct game folder loader v1\0\0\0";

static MODULE: AtomicUsize = AtomicUsize::new(0);

#[unsafe(no_mangle)]
extern "system" fn DllMain(module: HINSTANCE, reason: u32, _reserved: *mut c_void) -> BOOL {
    if reason == DLL_PROCESS_ATTACH {
        std::hint::black_box(&MARKER);
        MODULE.store(module.0 as usize, Ordering::Release);
        unsafe {
            let _ = DisableThreadLibraryCalls(module.into());
        }
        if file_name(None).eq_ignore_ascii_case("ffxiv_dx11.exe") {
            std::thread::spawn(load_hook);
        }
    }
    BOOL(1)
}

fn module_path(module: Option<HMODULE>) -> String {
    let mut buf = [0u16; 1024];
    let len = unsafe { GetModuleFileNameW(module, &mut buf) } as usize;
    String::from_utf16_lossy(&buf[..len])
}

fn file_name(module: Option<HMODULE>) -> String {
    let path = module_path(module);
    path.rsplit('\\').next().unwrap_or_default().to_string()
}

fn load_hook() {
    let own = module_path(Some(HMODULE(MODULE.load(Ordering::Acquire) as *mut c_void)));
    let Some((dir, _)) = own.rsplit_once('\\') else {
        return;
    };

    let hook = format!("{dir}\\uct_hook.dll");
    unsafe { std::env::set_var("UCT_RESIDENT", "1") };
    let pid = unsafe { GetCurrentProcessId() };
    let reload = unsafe {
        CreateEventW(
            None,
            false,
            false,
            &HSTRING::from(uct_shared::loader_event_name(pid)),
        )
    }
    .ok();

    loop {
        if !std::path::Path::new(&hook).exists() {
            return;
        }

        let path = temp_copy(&hook, pid).unwrap_or_else(|| hook.clone());
        let _ = unsafe { LoadLibraryW(&HSTRING::from(path.as_str())) };
        let Some(event) = reload else { return };

        if unsafe { WaitForSingleObject(event, INFINITE) } != WAIT_OBJECT_0 {
            return;
        }
    }
}

fn temp_copy(hook: &str, pid: u32) -> Option<String> {
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?
        .as_millis();

    let copy = std::env::temp_dir().join(format!("uct_hook_{pid}_{stamp}.dll"));
    std::fs::copy(hook, &copy).ok()?;
    Some(copy.to_string_lossy().into_owned())
}

fn system_version() -> Option<HMODULE> {
    static MODULE: AtomicUsize = AtomicUsize::new(0);
    let cached = MODULE.load(Ordering::Acquire);

    if cached != 0 {
        return Some(HMODULE(cached as *mut c_void));
    }

    let mut buf = [0u16; 260];
    let len = unsafe { GetSystemDirectoryW(Some(&mut buf)) } as usize;

    if len == 0 || len >= buf.len() {
        return None;
    }

    let path = format!("{}\\version.dll", String::from_utf16_lossy(&buf[..len]));
    let module = unsafe { LoadLibraryW(&HSTRING::from(path.as_str())) }.ok()?;
    MODULE.store(module.0 as usize, Ordering::Release);

    Some(module)
}

type Forward =
    unsafe extern "system" fn(usize, usize, usize, usize, usize, usize, usize, usize) -> usize;

fn resolve(cache: &AtomicUsize, name: &'static [u8]) -> Option<Forward> {
    let mut addr = cache.load(Ordering::Acquire);

    if addr == 0 {
        let module = system_version()?;
        addr = unsafe { GetProcAddress(module, PCSTR(name.as_ptr())) }? as usize;
        cache.store(addr, Ordering::Release);
    }

    Some(unsafe { std::mem::transmute::<usize, Forward>(addr) })
}

macro_rules! forward {
    ($($name:ident),* $(,)?) => {$(
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $name(
            a: usize, b: usize, c: usize, d: usize, e: usize, f: usize, g: usize, h: usize,
        ) -> usize {
            static ADDR: AtomicUsize = AtomicUsize::new(0);
            match resolve(&ADDR, concat!(stringify!($name), "\0").as_bytes()) {
                Some(real) => unsafe { real(a, b, c, d, e, f, g, h) },
                None => 0,
            }
        }
    )*};
}

forward!(
    GetFileVersionInfoA,
    GetFileVersionInfoByHandle,
    GetFileVersionInfoExA,
    GetFileVersionInfoExW,
    GetFileVersionInfoSizeA,
    GetFileVersionInfoSizeExA,
    GetFileVersionInfoSizeExW,
    GetFileVersionInfoSizeW,
    GetFileVersionInfoW,
    VerFindFileA,
    VerFindFileW,
    VerInstallFileA,
    VerInstallFileW,
    VerLanguageNameA,
    VerLanguageNameW,
    VerQueryValueA,
    VerQueryValueW,
);
