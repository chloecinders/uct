use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use uct_shared::record::{Record, RecordKind, SlotData};
use windows::Win32::System::Diagnostics::Debug::ReadProcessMemory;
use windows::Win32::System::Threading::GetCurrentProcess;

use crate::combat;
use crate::game::{Addresses, offsets};

static STOP: AtomicBool = AtomicBool::new(false);
static THREAD: Mutex<Option<JoinHandle<()>>> = Mutex::new(None);

pub fn start(addrs: Addresses) {
    STOP.store(false, Ordering::Release);

    let handle = std::thread::spawn(move || {
        let _ = std::panic::catch_unwind(|| run(addrs));
    });

    *THREAD
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(handle);
}

pub fn stop() {
    STOP.store(true, Ordering::Release);

    if let Some(handle) = THREAD
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .take()
    {
        let _ = handle.join();
    }
}

fn read_bytes(addr: usize, buf: &mut [u8]) -> bool {
    if addr == 0 {
        return false;
    }

    unsafe {
        ReadProcessMemory(
            GetCurrentProcess(),
            addr as *const _,
            buf.as_mut_ptr() as *mut _,
            buf.len(),
            None,
        )
        .is_ok()
    }
}

fn read<T: Copy + Default>(addr: usize) -> T {
    let mut value = T::default();

    let buf =
        unsafe { std::slice::from_raw_parts_mut(&mut value as *mut T as *mut u8, size_of::<T>()) };

    if read_bytes(addr, buf) {
        value
    } else {
        T::default()
    }
}

fn field<T: Copy>(buf: &[u8], offset: usize) -> T {
    unsafe { std::ptr::read_unaligned(buf.as_ptr().add(offset) as *const T) }
}

fn read_slot(addr: usize) -> Option<SlotData> {
    let mut head = [0u8; 0x1F0];
    let mut tail = [0u8; 0x30];

    if !read_bytes(addr, &mut head) || !read_bytes(addr + offsets::TAIL, &mut tail) {
        return None;
    }

    let tail_offset = |offset: usize| offset - offsets::TAIL;
    let mut name = [0u8; 64];
    name.copy_from_slice(&head[offsets::NAME..offsets::NAME + 64]);

    Some(SlotData {
        id: field(&head, 0x78),
        name,
        kind: field(&head, 0x90),
        job: field(&head, 0x1A0 + 0x2A),
        level: field(&head, 0x1A0 + 0x2B),
        owner: field(&head, 0x88),
        hp: field(&head, 0x1A0 + 0x0C),
        max_hp: field(&head, 0x1A0 + 0x10),
        mp: field(&head, 0x1A0 + 0x14),
        pos: [
            field(&head, offsets::POSITION),
            field(&head, offsets::POSITION + 4),
            field(&head, offsets::POSITION + 8),
        ],
        heading: field(&head, 0xC0),
        bnpc_id: field(&head, 0x84),
        bnpc_name_id: field(&tail, tail_offset(0x2338)),
        home_world: field(&tail, tail_offset(0x2362)),
        current_world: field(&tail, tail_offset(0x2360)),
    })
}

fn run(addrs: Addresses) {
    let mut addresses = [0usize; 200];
    let mut data: Vec<Option<SlotData>> = vec![None; 200];
    let mut territory = u32::MAX;
    let mut map = u32::MAX;
    let mut party = (0u8, [0u32; 28]);
    let mut last_refresh = Instant::now() - Duration::from_millis(100);
    let mut force = true;
    let mut player_content_id = 0u64;
    let mut chat = ChatLog::default();

    while !STOP.load(Ordering::Acquire) {
        std::thread::sleep(Duration::from_millis(10));

        if crate::unloading() {
            break;
        }

        let refresh = last_refresh.elapsed() >= Duration::from_millis(100) || force;

        if refresh {
            last_refresh = Instant::now();
        }

        let mut table = [0usize; 200];
        {
            let buf =
                unsafe { std::slice::from_raw_parts_mut(table.as_mut_ptr() as *mut u8, 200 * 8) };

            if !read_bytes(addrs.object_manager + 0x20, buf) {
                continue;
            }
        }

        let mut changed: Vec<(u8, usize, Option<SlotData>)> = Vec::new();

        for (index, &addr) in table.iter().enumerate() {
            let moved = addr != addresses[index];
            if !moved && !(refresh && addr != 0) && !force {
                continue;
            }

            let slot = if addr == 0 { None } else { read_slot(addr) };
            let slot_addr = if addr != 0 && slot.is_none() { 0 } else { addr };
            if moved || slot != data[index] || force {
                changed.push((index as u8, slot_addr, slot));
            }

            addresses[index] = addr;
            data[index] = slot;
        }

        chat.poll(addrs.framework);

        let content_id: u64 = if table[0] == 0 {
            0
        } else {
            read(table[0] + 0x2358)
        };

        let new_territory: u32 = read(addrs.game_main + offsets::CURRENT_TERRITORY);
        let new_map = current_map(&addrs, new_territory);
        let mut new_party = (0u8, [0u32; 28]);

        if refresh {
            let group = addrs.group_manager + 0x20;
            new_party.0 = read(group + 0x7FDC);

            for (index, id) in new_party.1.iter_mut().enumerate() {
                let member = group + index * 0x490;
                let flags: u8 = read(member + 0x484);

                if flags & 1 != 0 {
                    *id = read(member + 0x400);
                }
            }
        } else {
            new_party = party;
        }

        if changed.is_empty()
            && new_territory == territory
            && new_map == map
            && new_party == party
            && content_id == player_content_id
            && !force
        {
            continue;
        }

        force = false;
        player_content_id = content_id;
        territory = new_territory;
        map = new_map;
        party = new_party;

        for chunk in changed.chunks(30) {
            let mut record = Record::new(RecordKind::Slots as u8).u8(chunk.len() as u8);

            for (index, addr, slot) in chunk {
                record = record.u8(*index).u64(*addr as u64);

                if *addr != 0 {
                    record = slot.unwrap_or_default().write(record);
                }
            }

            combat::push(&record.0);
        }

        let time = match combat::server_time() {
            0 => uct_shared::time::now_ms() as u64,
            territory => territory,
        };

        let mut record = Record::new(RecordKind::Scan as u8)
            .u64(time)
            .u8(refresh as u8)
            .u32(territory)
            .u8(party.0);

        for id in party.1 {
            record = record.u32(id);
        }

        combat::push(&record.u64(content_id).u32(map).0);
    }
}

fn current_map(addrs: &Addresses, territory: u32) -> u32 {
    if territory == 0 || territory > 4095 {
        return 0;
    }

    let global: u32 = if addrs.map_id == 0 {
        0
    } else {
        read(addrs.map_id)
    };

    if global != 0 && global < 4095 {
        return global;
    }

    read(addrs.game_main + 0x4120)
}

#[derive(Default)]
struct ChatLog {
    vectors: [u64; 4],
    tail: Option<Vec<Vec<u8>>>,
    count: usize,
}

impl ChatLog {
    fn poll(&mut self, framework: usize) {
        if framework == 0 {
            return;
        }

        let fw: usize = read(framework);
        let ui: usize = if fw == 0 { 0 } else { read(fw + 0x2B68) };
        if ui == 0 {
            return;
        }

        let log = ui + 0x1AC0;
        let mut pointers = [0u64; 6];

        {
            let buf =
                unsafe { std::slice::from_raw_parts_mut(pointers.as_mut_ptr() as *mut u8, 48) };
            if !read_bytes(log + offsets::LOG_INDEX, buf) {
                return;
            }
        }

        let data_slot = (0x60 - offsets::LOG_INDEX) / 8;
        let vectors = [
            pointers[0],
            pointers[1],
            pointers[data_slot],
            pointers[data_slot + 1],
        ];

        if vectors == self.vectors {
            return;
        }

        let (index_len, data_len) = (
            pointers[1].wrapping_sub(pointers[0]) as usize,
            pointers[data_slot + 1].wrapping_sub(pointers[data_slot]) as usize,
        );

        if index_len % 4 != 0 || index_len / 4 > 100000 || data_len > 64 << 20 {
            return;
        }

        let mut index = vec![0u8; index_len];
        let mut data = vec![0u8; data_len];

        if !read_bytes(pointers[0] as usize, &mut index)
            || !read_bytes(pointers[data_slot] as usize, &mut data)
        {
            return;
        }

        let mut entries: Vec<&[u8]> = Vec::with_capacity(index_len / 4);
        let mut start = 0usize;

        for end in index.chunks_exact(4) {
            let end = u32::from_le_bytes(end.try_into().unwrap()) as usize;

            if end < start + 8 || end > data.len() {
                return;
            }

            entries.push(&data[start..end]);
            start = end;
        }

        let old = self.vectors;
        self.vectors = vectors;

        let (flushed, new) = match &self.tail {
            None => (Vec::new(), Vec::new()),
            Some(tail) => match find_tail(tail, &entries, self.count) {
                Some(start) => (Vec::new(), entries[start..].to_vec()),
                None => recover_flushed(tail, &entries, old, &pointers, data_slot),
            },
        };

        for entry in flushed
            .iter()
            .map(|entry_bytes| entry_bytes.as_slice())
            .chain(new)
        {
            let mut record = Record::new(RecordKind::Chat as u8);
            record = record.bytes(entry);
            combat::push(&record.0);
        }

        let keep = entries.len().saturating_sub(3);
        self.tail = Some(entries[keep..].iter().map(|entry| entry.to_vec()).collect());
        self.count = entries.len();
    }
}

fn find_tail(tail: &[Vec<u8>], entries: &[&[u8]], count: usize) -> Option<usize> {
    let tail_len = tail.len();
    if tail_len == 0 {
        return Some(0);
    }

    let tail_at = |end: usize| {
        entries[end - tail_len..end]
            .iter()
            .zip(tail)
            .all(|(entry, tail_entry)| same_entry(entry, tail_entry))
    };

    if count >= tail_len && count <= entries.len() && tail_at(count) {
        return Some(count);
    }

    (tail_len..=entries.len()).rev().find(|&end| tail_at(end))
}

fn recover_flushed<'a>(
    tail: &[Vec<u8>],
    entries: &[&'a [u8]],
    old: [u64; 4],
    pointers: &[u64; 6],
    data_slot: usize,
) -> (Vec<Vec<u8>>, Vec<&'a [u8]>) {
    let last = tail.last().map_or(0, |entry| timestamp(entry));
    let before = entries.first().map_or(u32::MAX, |entry| timestamp(entry));
    let (flushed, stops) = flushed_entries(old, pointers, data_slot, last, before);

    let mut record = Record::new(RecordKind::ChatRecovery as u8);

    for value in old.iter().chain(pointers) {
        record = record.u64(*value);
    }

    combat::push(&record.u16(flushed.len() as u16).u8(stops[0]).u8(stops[1]).0);

    let new = entries
        .iter()
        .filter(|entry| {
            let time = timestamp(entry);
            time > last
                || (time == last && !tail.iter().any(|tail_entry| same_entry(entry, tail_entry)))
        })
        .copied()
        .collect();

    (flushed, new)
}

fn flushed_entries(
    old: [u64; 4],
    pointers: &[u64; 6],
    data_slot: usize,
    after: u32,
    before: u32,
) -> (Vec<Vec<u8>>, [u8; 2]) {
    let mut stops = [0u8; 2];
    let first = (old[1].wrapping_sub(old[0]) / 4) as usize;
    let start = old[3].wrapping_sub(old[2]) as usize;
    let count = (pointers[1].wrapping_sub(pointers[0]) / 4) as usize;
    let len = pointers[data_slot + 1].wrapping_sub(pointers[data_slot]) as usize;

    if first == 0 || count >= first || len > start {
        return (Vec::new(), [1; 2]);
    }

    let slots = (pointers[2].wrapping_sub(pointers[0]) / 4) as usize;
    let data_cap = pointers[data_slot + 2].wrapping_sub(pointers[data_slot]) as usize;
    let (out, stop) = read_flushed(
        pointers[0],
        slots,
        pointers[data_slot],
        data_cap,
        first,
        start,
        after,
        before,
    );
    stops[0] = stop;

    if !out.is_empty() || (old[0] == pointers[0] && old[2] == pointers[data_slot]) {
        return (out, stops);
    }

    let (out, stop) = read_flushed(
        old[0],
        first + 64,
        old[2],
        start + 64 * 1024,
        first,
        start,
        after,
        before,
    );

    stops[1] = stop;
    (out, stops)
}

#[allow(clippy::too_many_arguments)]
fn read_flushed(
    index: u64,
    slots: usize,
    data: u64,
    data_cap: usize,
    first: usize,
    mut start: usize,
    after: u32,
    before: u32,
) -> (Vec<Vec<u8>>, u8) {
    let mut out = Vec::new();

    if slots <= first || slots > 100000 || data_cap > 64 << 20 {
        return (out, 2);
    }

    let mut ends = vec![0u8; (slots - first) * 4];

    if !read_bytes(index as usize + first * 4, &mut ends) {
        return (out, 3);
    }

    for end in ends.chunks_exact(4) {
        let end = u32::from_le_bytes(end.try_into().unwrap()) as usize;

        if end < start + 9 || end > data_cap {
            return (out, 4);
        }

        let mut entry = vec![0u8; end - start];

        if !read_bytes(data as usize + start, &mut entry) {
            return (out, 5);
        }

        let time = timestamp(&entry);

        if time < after || time > before {
            return (out, 6);
        }

        if entry[8] != 0x1F {
            return (out, 7);
        }

        out.push(entry);
        start = end;
    }
    (out, 8)
}

fn timestamp(entry: &[u8]) -> u32 {
    u32::from_le_bytes(entry[..4].try_into().unwrap())
}

fn same_entry(left: &[u8], right: &[u8]) -> bool {
    left.len() == right.len() && left[..6] == right[..6] && left[8..] == right[8..]
}
