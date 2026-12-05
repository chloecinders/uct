use windows::Win32::Foundation::HMODULE;
use windows::Win32::System::LibraryLoader::{GetModuleFileNameW, GetModuleHandleW};

pub mod offsets {
    pub const NAME: usize = 0x30;
    pub const POSITION: usize = 0xB0;
    pub const TAIL: usize = 0x2338;
    pub const LOG_INDEX: usize = 0x48;
    pub const CURRENT_TERRITORY: usize = 0x4108;
}

#[derive(Clone, Copy)]
pub struct Addresses {
    pub receive: usize,
    pub zone_down: [usize; 3],
    pub on_receive: usize,
    pub object_manager: usize,
    pub game_main: usize,
    pub group_manager: usize,
    pub framework: usize,
    pub map_id: usize,
}

pub fn resolve() -> Result<Addresses, String> {
    let base = unsafe { GetModuleHandleW(None) }
        .map_err(|e| e.to_string())?
        .0 as usize;

    let mut path = vec![0u16; 1024];
    let len = unsafe { GetModuleFileNameW(Some(HMODULE(base as _)), &mut path) } as usize;
    let path = String::from_utf16_lossy(&path[..len]);
    let file = std::fs::read(&path).map_err(|e| format!("reading {path}: {e}"))?;
    let pe = Pe::parse(&file)?;

    let loaded_stamp = unsafe {
        let pe_offset = *((base + 0x3C) as *const u32) as usize;
        *((base + pe_offset + 8) as *const u32)
    };

    if loaded_stamp != pe.timestamp {
        return Err(format!(
            "{path} on disk is not the running image (updated while running?)"
        ));
    }

    // ActionEffectHandler.Receive: game ability packet handler
    //   E8 ????????         call ActionEffectHandler.Receive
    //   48 8B 8D ????????   mov rcx, [rbp+disp32]
    //   48 33 CC            xor rcx, rsp
    //   E8 ????????         call __security_check_cookie
    //   48 81 C4 00050000   add rsp, 500h
    let call = pe.find_unique(
        "E8 ?? ?? ?? ?? 48 8B 8D ?? ?? ?? ?? 48 33 CC E8 ?? ?? ?? ?? 48 81 C4 00 05 00 00",
    )?;

    // GameObjectManager global: contains object table
    //   48 8D 35 ????????     lea rsi, [GameObjectManager]
    //   81 FA ...             cmp edx, imm32
    let objects = pe.find_unique("48 8D 35 ?? ?? ?? ?? 81 FA")?;

    // GameMain global: contains current territory
    //   48 8D 0D ????????   lea rcx, [GameMain]
    //   0F 28 F2            movaps xmm6, xmm2
    //   48 89 44 24 ??      mov [rsp+disp8], rax
    let game_main = pe.find_unique("48 8D 0D ?? ?? ?? ?? 0F 28 F2 48 89 44 24 ??")?;

    // GroupManager global: contains party list
    //   33 D2               xor edx, edx
    //   48 8D 0D ????????   lea rcx, [GroupManager]
    //   33 DB               xor ebx, ebx
    let group_manager = pe.find_unique("33 D2 48 8D 0D ?? ?? ?? ?? 33 DB")?;

    // Framework global: contains chat log
    //   48 8B 1D ????????   mov rbx, [Framework instance]
    //   8B 7C 24 ...        mov edi, [rsp+disp8]
    let framework = pe
        .find_unique("48 8B 1D ?? ?? ?? ?? 8B 7C 24")
        .map_or(0, |at| base + pe.rel32_target(at, 3, 7));

    // map ID global
    //   48 89 9C 24 C0000000   mov [rsp+0C0h], rbx
    //   33 DB                  xor ebx, ebx
    //   39 1D ????????         cmp [map ID], ebx
    let map_id = pe
        .find_unique("48 89 9C 24 C0 00 00 00 33 DB 39 1D ?? ?? ?? ??")
        .map_or(0, |at| base + pe.rel32_target(at, 12, 16));

    // zone "down" handlers: recieve frame server time
    //   E8 ????????   call <zone down handler>
    //   4C 8B 4E 10   mov r9, [rsi+10h]
    //   8B 46 1C      mov eax, [rsi+1Ch]
    //   45 ...        (next instruction)
    let zone_down_calls = pe.find_all("E8 ?? ?? ?? ?? 4C 8B 4E 10 8B 46 1C 45");

    if zone_down_calls.len() != 3 {
        return Err(format!(
            "expected 3 zone down call sites, found {}",
            zone_down_calls.len()
        ));
    }

    // PacketDispatcher vtable & PacketDispatcher.OnReceivePacket
    //   48 8D 05 ????????   lea rax, [PacketDispatcher vtable]
    //   48 89 51 ?? ...     mov [rcx+disp8], rdx
    //   48 8B D9            mov rbx, rcx
    //   48 8D 05 ????????   lea rax, [...]
    //   48 89 41 ...        mov [rcx+disp8], rax
    let vtable = pe.find_unique(
        "48 8D 05 ?? ?? ?? ?? 48 89 51 ?? ?? ?? ?? 48 8B D9 48 8D 05 ?? ?? ?? ?? 48 89 41",
    )?;

    let on_receive = unsafe { read::<usize>(base + pe.rel32_target(vtable, 3, 7) + 8) };

    Ok(Addresses {
        receive: base + pe.rel32_target(call, 1, 5),
        zone_down: [0, 1, 2].map(|i| base + pe.rel32_target(zone_down_calls[i], 1, 5)),
        on_receive,
        object_manager: base + pe.rel32_target(objects, 3, 7),
        game_main: base + pe.rel32_target(game_main, 3, 7),
        group_manager: base + pe.rel32_target(group_manager, 5, 9),
        framework,
        map_id,
    })
}

struct Pe<'a> {
    file: &'a [u8],
    timestamp: u32,
    sections: Vec<(usize, usize, usize)>,
    text: (usize, usize, usize),
}

impl<'a> Pe<'a> {
    fn parse(file: &'a [u8]) -> Result<Self, String> {
        let u16_at = |offset: usize| {
            file.get(offset..offset + 2)
                .map(|bytes| u16::from_le_bytes([bytes[0], bytes[1]]))
        };

        let u32_at = |offset: usize| {
            file.get(offset..offset + 4)
                .map(|bytes| u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
        };

        let bad = || "exe contains unexpected PE layout".to_string();
        let pe = u32_at(0x3C).ok_or_else(bad)? as usize;
        let timestamp = u32_at(pe + 8).ok_or_else(bad)?;
        let count = u16_at(pe + 6).ok_or_else(bad)? as usize;
        let opt_size = u16_at(pe + 20).ok_or_else(bad)? as usize;
        let mut sections = Vec::new();
        let mut text = None;

        for index in 0..count {
            let section = pe + 24 + opt_size + index * 40;
            let name = file.get(section..section + 8).ok_or_else(bad)?;
            let rva = u32_at(section + 12).ok_or_else(bad)? as usize;
            let raw_size = u32_at(section + 16).ok_or_else(bad)? as usize;
            let raw = u32_at(section + 20).ok_or_else(bad)? as usize;
            sections.push((rva, raw_size, raw));

            if name.starts_with(b".text\0") {
                text = Some((rva, raw_size, raw));
            }
        }

        let text = text.ok_or("exe .text section not found")?;

        if text.2 + text.1 > file.len() {
            return Err(bad());
        }

        Ok(Self {
            file,
            timestamp,
            sections,
            text,
        })
    }

    fn find_all(&self, sig: &str) -> Vec<usize> {
        let pattern: Vec<Option<u8>> = sig
            .split_whitespace()
            .map(|byte| u8::from_str_radix(byte, 16).ok())
            .collect();
        let (rva, size, raw) = self.text;

        self.file[raw..raw + size]
            .windows(pattern.len())
            .enumerate()
            .filter(|(_, window)| {
                window
                    .iter()
                    .zip(&pattern)
                    .all(|(byte, expected)| expected.is_none_or(|wanted| wanted == *byte))
            })
            .map(|(index, _)| rva + index)
            .collect()
    }

    fn find_unique(&self, sig: &str) -> Result<usize, String> {
        let pattern: Vec<Option<u8>> = sig
            .split_whitespace()
            .map(|byte| u8::from_str_radix(byte, 16).ok())
            .collect();

        let (rva, size, raw) = self.text;
        let code = &self.file[raw..raw + size];
        let mut found = None;

        for (index, window) in code.windows(pattern.len()).enumerate() {
            if window
                .iter()
                .zip(&pattern)
                .all(|(byte, expected)| expected.is_none_or(|wanted| wanted == *byte))
            {
                if found.is_some() {
                    return Err(format!("signature matches more than once: {sig}"));
                }

                found = Some(rva + index);
            }
        }

        found.ok_or_else(|| format!("signature not found: {sig}"))
    }

    fn file_offset(&self, rva: usize) -> Option<usize> {
        self.sections
            .iter()
            .find(|(start, size, _)| (*start..start + size).contains(&rva))
            .map(|(start, _, raw)| rva - start + raw)
    }

    fn rel32_target(&self, rva: usize, operand: usize, len: usize) -> usize {
        let offset = self.file_offset(rva + operand).unwrap();
        let rel = i32::from_le_bytes(self.file[offset..offset + 4].try_into().unwrap());

        (rva as i64 + len as i64 + rel as i64) as usize
    }
}

pub fn territory(addrs: &Addresses) -> u32 {
    unsafe { read(addrs.game_main + offsets::CURRENT_TERRITORY) }
}

pub unsafe fn read<T: Copy>(addr: usize) -> T {
    unsafe { std::ptr::read_unaligned(addr as *const T) }
}
