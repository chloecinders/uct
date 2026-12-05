use std::cell::Cell;
use std::ffi::c_void;
use std::sync::atomic::{AtomicUsize, Ordering};

use windows::Win32::Foundation::{HMODULE, HWND};
use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_UNKNOWN;
use windows::Win32::Graphics::Direct3D11::{
    D3D11_CREATE_DEVICE_FLAG, D3D11_SDK_VERSION, D3D11CreateDevice, ID3D11Device,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_FORMAT_R8G8B8A8_UNORM, DXGI_MODE_DESC, DXGI_SAMPLE_DESC,
};
use windows::Win32::Graphics::Dxgi::{
    DXGI_PRESENT, DXGI_PRESENT_PARAMETERS, DXGI_PRESENT_TEST, DXGI_SWAP_CHAIN_DESC,
    DXGI_SWAP_EFFECT_DISCARD, DXGI_USAGE_RENDER_TARGET_OUTPUT, IDXGIFactory1, IDXGISwapChain,
};
use windows::Win32::System::LibraryLoader::{
    GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS, GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
    GetModuleFileNameW, GetModuleHandleExW, GetProcAddress, LoadLibraryW,
};
use windows::Win32::System::SystemInformation::GetSystemDirectoryW;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, WINDOW_EX_STYLE, WS_OVERLAPPEDWINDOW,
};
use windows::core::{GUID, HRESULT, HSTRING, Interface, PCWSTR, s, w};

use crate::detour::Detours;
use crate::{log, render};

type PresentFn = unsafe extern "system" fn(*mut c_void, u32, DXGI_PRESENT) -> HRESULT;
type Present1Fn = unsafe extern "system" fn(
    *mut c_void,
    u32,
    DXGI_PRESENT,
    *const DXGI_PRESENT_PARAMETERS,
) -> HRESULT;

static PRESENT_TRAMPOLINE: AtomicUsize = AtomicUsize::new(0);
static PRESENT1_TRAMPOLINE: AtomicUsize = AtomicUsize::new(0);
static DETOURS: Detours = Detours::new();

thread_local! {
    static IN_PRESENT: Cell<bool> = const { Cell::new(false) };
}

pub fn install() -> Result<(), String> {
    unsafe {
        let window = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("STATIC"),
            w!("uct dummy"),
            WS_OVERLAPPEDWINDOW,
            0,
            0,
            64,
            64,
            None,
            None,
            None,
            None,
        )
        .map_err(|e| format!("creating the dummy window: {e}"))?;

        let result = install_with(window);
        let _ = DestroyWindow(window);
        result
    }
}

unsafe fn install_with(window: HWND) -> Result<(), String> {
    let desc = DXGI_SWAP_CHAIN_DESC {
        BufferDesc: DXGI_MODE_DESC {
            Width: 64,
            Height: 64,
            Format: DXGI_FORMAT_R8G8B8A8_UNORM,
            ..Default::default()
        },
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
        BufferCount: 1,
        OutputWindow: window,
        Windowed: true.into(),
        SwapEffect: DXGI_SWAP_EFFECT_DISCARD,
        Flags: 0,
    };

    let system_dxgi = system_dxgi()?;
    let create_factory = unsafe { GetProcAddress(system_dxgi, s!("CreateDXGIFactory1")) }
        .ok_or("CreateDXGIFactory1 not found in System32 dxgi.dll")?;
    let create_factory: CreateFactoryFn = unsafe { std::mem::transmute(create_factory) };
    let mut factory_ptr = std::ptr::null_mut();

    unsafe { create_factory(&IDXGIFactory1::IID, &mut factory_ptr) }
        .ok()
        .map_err(|e| format!("CreateDXGIFactory1: {e}"))?;

    let factory = unsafe { IDXGIFactory1::from_raw(factory_ptr) };

    let adapter =
        unsafe { factory.EnumAdapters(0) }.map_err(|error| format!("EnumAdapters: {error}"))?;
    let mut device: Option<ID3D11Device> = None;

    unsafe {
        D3D11CreateDevice(
            &adapter,
            D3D_DRIVER_TYPE_UNKNOWN,
            HMODULE::default(),
            D3D11_CREATE_DEVICE_FLAG(0),
            None,
            D3D11_SDK_VERSION,
            Some(&mut device),
            None,
            None,
        )
    }
    .map_err(|e| format!("D3D11CreateDevice: {e}"))?;

    let device = device.ok_or("D3D11CreateDevice returned no device")?;

    let mut swap_chain: Option<IDXGISwapChain> = None;

    unsafe { factory.CreateSwapChain(&device, &desc, &mut swap_chain) }
        .ok()
        .map_err(|e| format!("CreateSwapChain: {e}"))?;
    let swap_chain = swap_chain.ok_or("CreateSwapChain returned no swap chain")?;

    let (present, present1) = unsafe {
        let vtable = *(swap_chain.as_raw() as *const *const usize);
        (*vtable.add(8), *vtable.add(22))
    };

    log::write(&format!(
        "Present in {}, Present1 in {}",
        module_of(present),
        module_of(present1)
    ));

    if module_handle_of(present) != Some(system_dxgi)
        || module_handle_of(present1) != Some(system_dxgi)
    {
        return Err("Present is not in System32 dxgi.dll".into());
    }

    DETOURS.install(
        present,
        present_hook as *const (),
        &PRESENT_TRAMPOLINE,
        "Present",
    )?;

    if let Err(e) = DETOURS.install(
        present1,
        present1_hook as *const (),
        &PRESENT1_TRAMPOLINE,
        "Present1",
    ) {
        uninstall();
        return Err(e);
    }

    Ok(())
}

type CreateFactoryFn = unsafe extern "system" fn(*const GUID, *mut *mut c_void) -> HRESULT;

fn system_dxgi() -> Result<HMODULE, String> {
    let mut buf = [0u16; 260];
    let len = unsafe { GetSystemDirectoryW(Some(&mut buf)) } as usize;

    if len == 0 || len >= buf.len() {
        return Err("GetSystemDirectoryW failed".into());
    }

    let path = format!("{}\\dxgi.dll", String::from_utf16_lossy(&buf[..len]));

    unsafe { LoadLibraryW(&HSTRING::from(path.as_str())) }
        .map_err(|e| format!("loading {path}: {e}"))
}

pub fn module_handle_of(address: usize) -> Option<HMODULE> {
    let mut module = HMODULE::default();
    unsafe {
        GetModuleHandleExW(
            GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
            PCWSTR(address as *const u16),
            &mut module,
        )
        .ok()?;
    }
    Some(module)
}

fn module_of(address: usize) -> String {
    let Some(module) = module_handle_of(address) else {
        return format!("{address:#x} (no module)");
    };

    let mut buf = [0u16; 260];
    let len = unsafe { GetModuleFileNameW(Some(module), &mut buf) } as usize;
    String::from_utf16_lossy(&buf[..len])
}

pub fn uninstall() -> bool {
    DETOURS.uninstall()
}

pub fn shutdown() {
    DETOURS.shutdown();
}

fn before_present(swap_chain: *mut c_void, flags: DXGI_PRESENT) {
    if flags.contains(DXGI_PRESENT_TEST) || IN_PRESENT.with(|in_present| in_present.get()) {
        return;
    }

    if std::panic::catch_unwind(|| render::on_present(swap_chain)).is_err() {
        log::write("panic while drawing the overlay");
    }
}

unsafe extern "system" fn present_hook(
    swap_chain: *mut c_void,
    sync_interval: u32,
    flags: DXGI_PRESENT,
) -> HRESULT {
    let _call = crate::ActiveCall::enter();

    if !crate::unloading() {
        before_present(swap_chain, flags);
    }

    IN_PRESENT.with(|in_present| in_present.set(true));

    let original: PresentFn =
        unsafe { std::mem::transmute(PRESENT_TRAMPOLINE.load(Ordering::Acquire)) };
    let hr = unsafe { original(swap_chain, sync_interval, flags) };

    IN_PRESENT.with(|in_present| in_present.set(false));
    hr
}

unsafe extern "system" fn present1_hook(
    swap_chain: *mut c_void,
    sync_interval: u32,
    flags: DXGI_PRESENT,
    params: *const DXGI_PRESENT_PARAMETERS,
) -> HRESULT {
    let _call = crate::ActiveCall::enter();

    if !crate::unloading() {
        before_present(swap_chain, flags);
    }

    IN_PRESENT.with(|in_present| in_present.set(true));

    let original: Present1Fn =
        unsafe { std::mem::transmute(PRESENT1_TRAMPOLINE.load(Ordering::Acquire)) };
    let hr = unsafe { original(swap_chain, sync_interval, flags, params) };

    IN_PRESENT.with(|in_present| in_present.set(false));
    hr
}
