use std::cell::UnsafeCell;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};

use windows::Win32::Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE};
use windows::Win32::System::Memory::{
    CreateFileMappingW, FILE_MAP_ALL_ACCESS, MEMORY_MAPPED_VIEW_ADDRESS, MapViewOfFile,
    PAGE_READWRITE, UnmapViewOfFile,
};
use windows::core::{PCWSTR, w};

#[repr(C)]
pub struct RingHeader {
    pub write_seq: AtomicU64,
    pub writer_version: AtomicU32,
    pub resync: AtomicU32,
}

#[repr(C)]
struct Slot {
    seq: AtomicU64,
    len: AtomicU32,
    data: UnsafeCell<[u8; 4080]>,
}

#[repr(C)]
struct Block {
    header: RingHeader,
    slots: [Slot; 4096 as usize],
}

pub struct EventRing {
    handle: HANDLE,
    view: MEMORY_MAPPED_VIEW_ADDRESS,
}

unsafe impl Send for EventRing {}
unsafe impl Sync for EventRing {}

impl EventRing {
    pub fn open() -> windows::core::Result<Self> {
        Self::open_named(w!("Local\\uct-events-v2"))
    }

    pub fn open_named(name: PCWSTR) -> windows::core::Result<Self> {
        let size = size_of::<Block>();

        unsafe {
            let handle = CreateFileMappingW(
                INVALID_HANDLE_VALUE,
                None,
                PAGE_READWRITE,
                (size >> 32) as u32,
                size as u32,
                name,
            )?;

            let view = MapViewOfFile(handle, FILE_MAP_ALL_ACCESS, 0, 0, size);

            if view.Value.is_null() {
                let err = windows::core::Error::from_win32();
                let _ = CloseHandle(handle);
                return Err(err);
            }

            Ok(Self { handle, view })
        }
    }

    fn block(&self) -> &Block {
        unsafe { &*(self.view.Value as *const Block) }
    }

    pub fn header(&self) -> &RingHeader {
        &self.block().header
    }

    pub fn push(&self, line: &[u8]) {
        let block = self.block();
        let seq = block.header.write_seq.load(Ordering::Relaxed);
        let slot = &block.slots[(seq % 4096) as usize];
        let len = line.len().min(4080);

        slot.seq.store(u64::MAX, Ordering::Release);
        std::sync::atomic::fence(Ordering::Release);
        unsafe { std::ptr::copy_nonoverlapping(line.as_ptr(), slot.data.get() as *mut u8, len) };
        slot.len.store(len as u32, Ordering::Relaxed);
        slot.seq.store(seq, Ordering::Release);
        block.header.write_seq.store(seq + 1, Ordering::Release);
    }

    pub fn read(&self, next: &mut u64, out: &mut Vec<Vec<u8>>) -> u64 {
        let block = self.block();
        let end = block.header.write_seq.load(Ordering::Acquire);
        let mut lost = 0;

        if end.saturating_sub(*next) > 4096 {
            lost = end - 4096 - *next;
            *next = end - 4096;
        }

        let mut buf = vec![0u8; 4080];

        while *next < end {
            let slot = &block.slots[(*next % 4096) as usize];

            if slot.seq.load(Ordering::Acquire) != *next {
                lost += 1;
                *next += 1;
                continue;
            }

            let len = (slot.len.load(Ordering::Relaxed) as usize).min(4080);

            unsafe {
                std::ptr::copy_nonoverlapping(slot.data.get() as *const u8, buf.as_mut_ptr(), len)
            };

            std::sync::atomic::fence(Ordering::Acquire);

            if slot.seq.load(Ordering::Relaxed) != *next {
                lost += 1;
            } else {
                out.push(buf[..len].to_vec());
            }

            *next += 1;
        }
        lost
    }
}

impl Drop for EventRing {
    fn drop(&mut self) {
        unsafe {
            let _ = UnmapViewOfFile(self.view);
            let _ = CloseHandle(self.handle);
        }
    }
}
