pub mod events;
pub mod rawlog;
pub mod record;
pub mod time;

use std::sync::atomic::{AtomicI32, AtomicU32, AtomicU64};

use windows::Win32::Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE};
use windows::Win32::System::Memory::{
    CreateFileMappingW, FILE_MAP_ALL_ACCESS, MEMORY_MAPPED_VIEW_ADDRESS, MapViewOfFile,
    OpenFileMappingW, PAGE_READWRITE, UnmapViewOfFile,
};
use windows::core::w;

#[repr(C)]
pub struct Header {
    pub magic: AtomicU32,
    pub texture_handle: AtomicU64,
    pub texture_generation: AtomicU32,
    pub width: AtomicU32,
    pub height: AtomicU32,
    pub gpui_hwnd: AtomicU64,
    pub locked: AtomicU32,
    pub pos_x: AtomicI32,
    pub pos_y: AtomicI32,
    pub drag_height: AtomicU32,
    pub drag_exclude_right: AtomicU32,
    pub heartbeat_ms: AtomicU64,
    pub hook_status: AtomicU32,
    pub hook_frames: AtomicU64,
    pub app_pid: AtomicU32,
    pub hook_pid: AtomicU32,
    pub combat_status: AtomicU32,
    pub unload_request: AtomicU32,
    pub hidden: AtomicU32,
    pub layout: AtomicU32,
    pub bb_width: AtomicU32,
    pub bb_height: AtomicU32,
}

#[repr(u32)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum HookStatus {
    None = 0,
    Hooked = 1,
    Drawing = 2,
    Failed = 3,
}

impl HookStatus {
    pub fn from_u32(value: u32) -> Self {
        match value {
            1 => Self::Hooked,
            2 => Self::Drawing,
            3 => Self::Failed,
            _ => Self::None,
        }
    }
}

#[repr(u32)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Layout {
    Panel = 0,
    TopBar = 1,
    BottomBar = 2,
}

impl Layout {
    pub fn from_u32(value: u32) -> Self {
        match value {
            1 => Self::TopBar,
            2 => Self::BottomBar,
            _ => Self::Panel,
        }
    }
}

#[repr(u32)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum UnloadRequest {
    None = 0,
    Unload = 1,
    Reload = 2,
}

impl UnloadRequest {
    pub fn from_u32(value: u32) -> Self {
        match value {
            1 => Self::Unload,
            2 => Self::Reload,
            _ => Self::None,
        }
    }
}

pub fn loader_event_name(pid: u32) -> String {
    format!("Local\\uct-loader-reload-{pid}")
}

#[repr(u32)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum CombatStatus {
    None = 0,
    Recording = 1,
    Failed = 2,
}

pub struct Mapping {
    handle: HANDLE,
    view: MEMORY_MAPPED_VIEW_ADDRESS,
}

unsafe impl Send for Mapping {}
unsafe impl Sync for Mapping {}

impl Mapping {
    pub fn create() -> windows::core::Result<Self> {
        let size = size_of::<Header>() as u32;
        let handle = unsafe {
            CreateFileMappingW(
                INVALID_HANDLE_VALUE,
                None,
                PAGE_READWRITE,
                0,
                size,
                w!("Local\\uct-overlay-v3"),
            )?
        };
        let mapping = Self::map(handle)?;
        mapping
            .header()
            .magic
            .store(0x55435431, std::sync::atomic::Ordering::Release);
        Ok(mapping)
    }

    pub fn open() -> Option<Self> {
        let handle = unsafe {
            OpenFileMappingW(FILE_MAP_ALL_ACCESS.0, false, w!("Local\\uct-overlay-v3")).ok()?
        };
        let mapping = Self::map(handle).ok()?;
        (mapping
            .header()
            .magic
            .load(std::sync::atomic::Ordering::Acquire)
            == 0x55435431)
            .then_some(mapping)
    }

    fn map(handle: HANDLE) -> windows::core::Result<Self> {
        let view = unsafe { MapViewOfFile(handle, FILE_MAP_ALL_ACCESS, 0, 0, size_of::<Header>()) };
        if view.Value.is_null() {
            let err = windows::core::Error::from_win32();
            unsafe { CloseHandle(handle).ok() };
            return Err(err);
        }
        Ok(Self { handle, view })
    }

    pub fn header(&self) -> &Header {
        unsafe { &*(self.view.Value as *const Header) }
    }
}

impl Drop for Mapping {
    fn drop(&mut self) {
        unsafe {
            let _ = UnmapViewOfFile(self.view);
            let _ = CloseHandle(self.handle);
        }
    }
}
