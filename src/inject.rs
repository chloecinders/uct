use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0};
use windows::Win32::System::Diagnostics::Debug::WriteProcessMemory;
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows::Win32::System::Memory::{
    MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_READWRITE, VirtualAllocEx, VirtualFreeEx,
};
use windows::Win32::System::Threading::{
    CreateRemoteThread, GetExitCodeThread, OpenProcess, PROCESS_CREATE_THREAD,
    PROCESS_QUERY_INFORMATION, PROCESS_VM_OPERATION, PROCESS_VM_READ, PROCESS_VM_WRITE,
    WaitForSingleObject,
};
use windows::core::{s, w};

pub fn hook_dll_path() -> Result<PathBuf, String> {
    let built = std::env::current_exe()
        .map_err(|error| error.to_string())?
        .with_file_name("uct_hook.dll");

    if !built.exists() {
        return Err(format!(
            "{} not found, build the hook crate",
            built.display()
        ));
    }

    Ok(built)
}

pub fn find_process(exe: &str) -> Option<u32> {
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0).ok()?;
        let mut entry = PROCESSENTRY32W {
            dwSize: size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };

        let mut found = None;

        if Process32FirstW(snap, &mut entry).is_ok() {
            loop {
                let len = entry
                    .szExeFile
                    .iter()
                    .position(|&character| character == 0)
                    .unwrap_or(0);

                let name = String::from_utf16_lossy(&entry.szExeFile[..len]);

                if name.eq_ignore_ascii_case(exe) {
                    found = Some(entry.th32ProcessID);
                    break;
                }

                if Process32NextW(snap, &mut entry).is_err() {
                    break;
                }
            }
        }

        let _ = CloseHandle(snap);
        found
    }
}

pub fn find_process_path(exe: &str) -> Option<std::path::PathBuf> {
    use windows::Win32::System::Threading::{
        PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
    };

    let pid = find_process(exe)?;

    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buf = [0u16; 1024];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(
            process,
            PROCESS_NAME_WIN32,
            windows::core::PWSTR(buf.as_mut_ptr()),
            &mut len,
        )
        .is_ok();

        let _ = CloseHandle(process);
        ok.then(|| std::path::PathBuf::from(String::from_utf16_lossy(&buf[..len as usize])))
    }
}

pub fn process_age(pid: u32) -> Option<std::time::Duration> {
    use windows::Win32::Foundation::FILETIME;
    use windows::Win32::System::SystemInformation::GetSystemTimeAsFileTime;
    use windows::Win32::System::Threading::{GetProcessTimes, PROCESS_QUERY_LIMITED_INFORMATION};

    let ticks = |time: FILETIME| ((time.dwHighDateTime as u64) << 32) | time.dwLowDateTime as u64;

    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let (mut created, mut exited, mut kernel, mut user) = Default::default();
        let ok =
            GetProcessTimes(process, &mut created, &mut exited, &mut kernel, &mut user).is_ok();
        let _ = CloseHandle(process);

        if !ok {
            return None;
        }

        let now = ticks(GetSystemTimeAsFileTime());

        Some(std::time::Duration::from_nanos(
            now.saturating_sub(ticks(created)) * 100,
        ))
    }
}

pub fn resident_hook(pid: u32) -> bool {
    use windows::Win32::System::Threading::{OpenEventW, SYNCHRONIZATION_SYNCHRONIZE};
    let name = windows::core::HSTRING::from(format!("Local\\uct-hook-resident-{pid}"));

    match unsafe { OpenEventW(SYNCHRONIZATION_SYNCHRONIZE, false, &name) } {
        Ok(event) => {
            let _ = unsafe { CloseHandle(event) };
            true
        }
        Err(_) => false,
    }
}

pub fn loader_reloads(pid: u32) -> bool {
    use windows::Win32::System::Threading::{OpenEventW, SYNCHRONIZATION_SYNCHRONIZE};
    let name = windows::core::HSTRING::from(uct_shared::loader_event_name(pid));

    match unsafe { OpenEventW(SYNCHRONIZATION_SYNCHRONIZE, false, &name) } {
        Ok(event) => {
            let _ = unsafe { CloseHandle(event) };
            true
        }
        Err(_) => false,
    }
}

pub fn inject(pid: u32, built_dll: &Path) -> Result<(), String> {
    remove_old_copies();

    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_millis();

    let dll = std::env::temp_dir().join(format!("uct_hook_{stamp}.dll"));
    std::fs::copy(built_dll, &dll).map_err(|error| format!("copying the DLL: {error}"))?;

    let path: Vec<u16> = dll.as_os_str().encode_wide_nul();
    let bytes = path.len() * 2;

    unsafe {
        let process = OpenProcess(
            PROCESS_CREATE_THREAD
                | PROCESS_QUERY_INFORMATION
                | PROCESS_VM_OPERATION
                | PROCESS_VM_WRITE
                | PROCESS_VM_READ,
            false,
            pid,
        )
        .map_err(|error| format!("OpenProcess: {error}"))?;

        let result = inject_into(process, &path, bytes);
        let _ = CloseHandle(process);
        result
    }
}

fn remove_old_copies() {
    let Ok(entries) = std::fs::read_dir(std::env::temp_dir()) else {
        return;
    };

    for entry in entries.flatten() {
        let name = entry.file_name();
        let name = name.to_string_lossy();

        if name.starts_with("uct_hook_") && name.ends_with(".dll") {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

unsafe fn inject_into(process: HANDLE, path: &[u16], bytes: usize) -> Result<(), String> {
    unsafe {
        let remote = VirtualAllocEx(
            process,
            None,
            bytes,
            MEM_COMMIT | MEM_RESERVE,
            PAGE_READWRITE,
        );

        if remote.is_null() {
            return Err("VirtualAllocEx failed".into());
        }

        let result = (|| {
            WriteProcessMemory(process, remote, path.as_ptr() as _, bytes, None)
                .map_err(|error| format!("WriteProcessMemory: {error}"))?;

            let kernel32 =
                GetModuleHandleW(w!("kernel32.dll")).map_err(|error| error.to_string())?;

            let load_library =
                GetProcAddress(kernel32, s!("LoadLibraryW")).ok_or("LoadLibraryW not found")?;

            let thread = CreateRemoteThread(
                process,
                None,
                0,
                Some(std::mem::transmute::<
                    unsafe extern "system" fn() -> isize,
                    unsafe extern "system" fn(*mut std::ffi::c_void) -> u32,
                >(load_library)),
                Some(remote),
                0,
                None,
            )
            .map_err(|error| format!("CreateRemoteThread: {error}"))?;

            let waited = WaitForSingleObject(thread, 10000);
            let mut code = 0u32;
            let _ = GetExitCodeThread(thread, &mut code);
            let _ = CloseHandle(thread);

            if waited != WAIT_OBJECT_0 {
                return Err("LoadLibraryW did not finish within 10 s".into());
            }

            if code == 0 {
                return Err("LoadLibraryW returned NULL in the game".into());
            }

            Ok(())
        })();
        let _ = VirtualFreeEx(process, remote, 0, MEM_RELEASE);
        result
    }
}

trait EncodeWideNul {
    fn encode_wide_nul(&self) -> Vec<u16>;
}

impl EncodeWideNul for std::ffi::OsStr {
    fn encode_wide_nul(&self) -> Vec<u16> {
        use std::os::windows::ffi::OsStrExt;
        self.encode_wide().chain(std::iter::once(0)).collect()
    }
}
