use std::cell::Cell;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

use uct_shared::record::{Record, RecordKind};
use windows::Win32::System::SystemInformation::GetTickCount64;

use crate::detour::Detours;
use crate::game::{Addresses, read};
use crate::{log, rawfile};

type ReceiveFn = unsafe extern "system" fn(u32, usize, usize, usize, usize, usize);
type ZoneDownFn = unsafe extern "system" fn(usize, usize, usize, usize, usize) -> usize;
type OnReceiveFn = unsafe extern "system" fn(usize, u32, usize);

static RECEIVE_TRAMPOLINE: AtomicUsize = AtomicUsize::new(0);
static ZONE_DOWN_TRAMPOLINES: [AtomicUsize; 3] = [const { AtomicUsize::new(0) }; 3];
static ON_RECEIVE_TRAMPOLINE: AtomicUsize = AtomicUsize::new(0);

static FRAME_TIME_MS: AtomicU64 = AtomicU64::new(0);
static FRAME_TICK_MS: AtomicU64 = AtomicU64::new(0);

thread_local! {
    static DISPATCHING: Cell<u16> = const { Cell::new(0) };
}

static DETOURS: Detours = Detours::new();

pub fn install(addrs: &Addresses) -> Result<(), String> {
    log::write(&format!(
        "combat: Receive at {:#x}, OnReceivePacket at {:#x}",
        addrs.receive, addrs.on_receive
    ));

    let hooks = [
        (
            addrs.receive,
            receive_hook as *const (),
            &RECEIVE_TRAMPOLINE,
            "Receive",
        ),
        (
            addrs.zone_down[0],
            zone_down_hook_0 as *const (),
            &ZONE_DOWN_TRAMPOLINES[0],
            "zone down 0",
        ),
        (
            addrs.zone_down[1],
            zone_down_hook_1 as *const (),
            &ZONE_DOWN_TRAMPOLINES[1],
            "zone down 1",
        ),
        (
            addrs.zone_down[2],
            zone_down_hook_2 as *const (),
            &ZONE_DOWN_TRAMPOLINES[2],
            "zone down 2",
        ),
        (
            addrs.on_receive,
            on_receive_hook as *const (),
            &ON_RECEIVE_TRAMPOLINE,
            "OnReceivePacket",
        ),
    ];

    for (target, hook, trampoline, name) in hooks {
        if let Err(e) = DETOURS.install(target, hook, trampoline, name) {
            uninstall();
            return Err(e);
        }
    }

    Ok(())
}

pub fn uninstall() -> bool {
    DETOURS.uninstall()
}

pub fn shutdown() {
    DETOURS.shutdown();
}

pub fn push(record: &[u8]) {
    if crate::unloading() {
        return;
    }
    rawfile::push(record);
}

fn frame_time() -> u64 {
    FRAME_TIME_MS.load(Ordering::Relaxed)
}

pub fn server_time() -> u64 {
    let frame = frame_time();
    if frame == 0 {
        return 0;
    }
    let since = unsafe { GetTickCount64() }.saturating_sub(FRAME_TICK_MS.load(Ordering::Relaxed));
    frame + since
}

unsafe extern "system" fn zone_down_hook_0(
    data: usize,
    a2: usize,
    a3: usize,
    a4: usize,
    a5: usize,
) -> usize {
    unsafe { zone_down(0, data, a2, a3, a4, a5) }
}
unsafe extern "system" fn zone_down_hook_1(
    data: usize,
    a2: usize,
    a3: usize,
    a4: usize,
    a5: usize,
) -> usize {
    unsafe { zone_down(1, data, a2, a3, a4, a5) }
}
unsafe extern "system" fn zone_down_hook_2(
    data: usize,
    a2: usize,
    a3: usize,
    a4: usize,
    a5: usize,
) -> usize {
    unsafe { zone_down(2, data, a2, a3, a4, a5) }
}

unsafe fn zone_down(
    which: usize,
    data: usize,
    a2: usize,
    a3: usize,
    a4: usize,
    a5: usize,
) -> usize {
    let _call = crate::ActiveCall::enter();

    if !crate::unloading() {
        let _ = std::panic::catch_unwind(|| unsafe {
            if read::<u32>(data + 28) == 0 {
                let frame = read::<usize>(data + 16);
                if frame != 0 {
                    let time = read::<u64>(frame + 16);
                    if time != 0 {
                        FRAME_TIME_MS.store(time, Ordering::Relaxed);
                        FRAME_TICK_MS.store(GetTickCount64(), Ordering::Relaxed);
                    }
                }
            }
        });
    }

    let original: ZoneDownFn =
        unsafe { std::mem::transmute(ZONE_DOWN_TRAMPOLINES[which].load(Ordering::Acquire)) };
    unsafe { original(data, a2, a3, a4, a5) }
}

unsafe extern "system" fn on_receive_hook(this: usize, target: u32, packet: usize) {
    let _call = crate::ActiveCall::enter();
    let opcode = unsafe { read::<u16>(packet + 2) };

    if !crate::unloading() {
        let _ = std::panic::catch_unwind(|| unsafe {
            let random = read::<u32>(this + 0x18);
            let last = read::<u32>(this + 0x1C);
            let mut record = Record::new(RecordKind::Packet as u8)
                .u64(frame_time())
                .u32(target)
                .u16(opcode);

            for index in 0..3 {
                let key = read::<u32>(this + 0x20 + index * 4);
                record = record.u8(key.wrapping_sub(random).wrapping_sub(last) as u8);
            }

            let len = readable_len(packet, 0x400);
            let bytes = std::slice::from_raw_parts(packet as *const u8, len);

            push(&record.u16(len as u16).bytes(bytes).0);
        });
    }

    let previous = DISPATCHING.with(|cell| cell.replace(opcode));
    let original: OnReceiveFn =
        unsafe { std::mem::transmute(ON_RECEIVE_TRAMPOLINE.load(Ordering::Acquire)) };

    unsafe { original(this, target, packet) };
    DISPATCHING.with(|cell| cell.set(previous));
}

unsafe extern "system" fn receive_hook(
    caster_id: u32,
    caster: usize,
    target_pos: usize,
    header: usize,
    effects: usize,
    target_ids: usize,
) {
    let _call = crate::ActiveCall::enter();

    if !crate::unloading() {
        let _ = std::panic::catch_unwind(|| unsafe {
            let count = (read::<u8>(header + 0x21) as usize).min(32);
            let record = Record::new(RecordKind::ActionEffect as u8)
                .u64(frame_time())
                .u16(DISPATCHING.with(|dispatching| dispatching.get()))
                .u32(caster_id)
                .bytes(std::slice::from_raw_parts(header as *const u8, 0x28))
                .u8(count as u8)
                .bytes(std::slice::from_raw_parts(
                    effects as *const u8,
                    count * 0x40,
                ))
                .bytes(std::slice::from_raw_parts(
                    target_ids as *const u8,
                    count * 8,
                ));

            let record = if target_pos != 0 {
                record.bytes(std::slice::from_raw_parts(target_pos as *const u8, 12))
            } else {
                record
            };

            push(&record.0);
        });
    }

    let original: ReceiveFn =
        unsafe { std::mem::transmute(RECEIVE_TRAMPOLINE.load(Ordering::Acquire)) };
    unsafe { original(caster_id, caster, target_pos, header, effects, target_ids) }
}

fn readable_len(addr: usize, want: usize) -> usize {
    use windows::Win32::System::Memory::{
        MEM_COMMIT, MEMORY_BASIC_INFORMATION, PAGE_GUARD, PAGE_NOACCESS, VirtualQuery,
    };

    let mut len = 0;

    while len < want {
        let at = addr + len;
        let mut info = MEMORY_BASIC_INFORMATION::default();

        let count = unsafe {
            VirtualQuery(
                Some(at as *const _),
                &mut info,
                size_of::<MEMORY_BASIC_INFORMATION>(),
            )
        };

        if count == 0
            || info.State != MEM_COMMIT
            || info.Protect.contains(PAGE_NOACCESS)
            || info.Protect.contains(PAGE_GUARD)
        {
            break;
        }

        let region_end = info.BaseAddress as usize + info.RegionSize;
        len = (region_end - addr).min(want);
    }

    len
}
