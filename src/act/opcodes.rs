pub fn ability_max_targets(opcode: u16) -> Option<u8> {
    match opcode {
        0x34A => Some(1),
        0x368 => Some(8),
        0x2BC => Some(16),
        0x78 => Some(24),
        0x69 => Some(32),
        _ => None,
    }
}
