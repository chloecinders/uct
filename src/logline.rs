use crate::mitigation::DamageType;
use uct_shared::time::days_from_civil;

pub enum Event<'a> {
    ZoneChange {
        id: u32,
        name: &'a str,
    },
    PrimaryPlayer {
        id: u32,
    },
    AddCombatant {
        id: u32,
        name: &'a str,
        job: u8,
        owner: u32,
        bnpc_base: u32,
        hp: Option<u32>,
        max_hp: Option<u32>,
    },
    Damage {
        source: u32,
        source_name: &'a str,
        ability: &'a str,
        target: u32,
        amount: u64,
        kind: Option<DamageType>,
    },
    Status {
        gained: bool,
        id: u32,
        name: &'a str,
        source: u32,
        target: u32,
    },
    PlayerStats {
        job: u8,
        skill_speed: u32,
        spell_speed: u32,
    },
    Heal {
        source: u32,
        target: u32,
        amount: u64,
        sequence: Option<u32>,
    },
    AbilityHit {
        source: u32,
        action: u32,
        ability: &'a str,
        target: u32,
        sequence: u32,
    },
    Death {
        target: u32,
        source_name: &'a str,
    },
    RemoveCombatant {
        id: u32,
    },
    Director {
        command: u32,
    },
    Vitals {
        target: u32,
        hp: u32,
        max_hp: Option<u32>,
        shield: Option<u8>,
        sequence: Option<u32>,
    },
    Position {
        id: u32,
        x: f32,
        y: f32,
        heading: f32,
    },
    Cast {
        source: u32,
        action: u32,
        ability: &'a str,
        target: u32,
        secs: f32,
    },
    CastPosition {
        source: u32,
        action: u32,
        x: f32,
        y: f32,
        heading: f32,
    },
    EffectPosition {
        source: u32,
        sequence: u32,
        x: f32,
        y: f32,
    },
    Sign {
        added: bool,
        sign: u8,
        target: u32,
    },
}

pub struct Line<'a> {
    pub time_ms: i64,
    pub events: Vec<Event<'a>>,
}

fn damage_type(flags: u32) -> DamageType {
    match (flags >> 16) & 0xF {
        5 => DamageType::Magical,
        6 => DamageType::Unique,
        _ => DamageType::Physical,
    }
}

pub fn is_player(id: u32) -> bool {
    id >> 24 == 0x10
}

pub fn parse(line: &str) -> Option<Line<'_>> {
    let line = line
        .trim_end_matches(['\r', '\n'])
        .trim_start_matches('\u{feff}');
    let mut fields = [""; 64];
    let mut count = 0;

    for part in line.split('|') {
        if count == 64 {
            break;
        }
        fields[count] = part;
        count += 1;
    }

    if count < 3 {
        return None;
    }

    let time_ms = parse_timestamp(fields[1])?;
    let field = |index: usize| if index < count { fields[index] } else { "" };
    let dec = |index: usize| field(index).parse::<u32>().ok();

    let mut events = Vec::new();

    match fields[0] {
        "01" => events.push(Event::ZoneChange {
            id: hex(field(2)).unwrap_or(0),
            name: field(3),
        }),
        "29" => {
            if let (Some(sign), Some(target)) = (dec(3), hex(field(6))) {
                events.push(Event::Sign {
                    added: field(2) == "Add",
                    sign: sign.min(255) as u8,
                    target,
                });
            }
        }
        "02" => {
            if let Some(id) = hex(field(2)) {
                events.push(Event::PrimaryPlayer { id });
            }
        }
        "03" => {
            if let Some(id) = hex(field(2)) {
                events.push(Event::AddCombatant {
                    id,
                    name: field(3),
                    job: hex(field(4)).unwrap_or(0) as u8,
                    owner: hex(field(6)).unwrap_or(0),
                    bnpc_base: dec(10).unwrap_or(0),
                    hp: dec(11),
                    max_hp: dec(12),
                });
            }
        }
        "21" | "22" => {
            let (Some(source), Some(target)) = (hex(field(2)), hex(field(6))) else {
                return Some(Line { time_ms, events });
            };

            let sequence = hex(field(44));
            let mut damage = 0u64;
            let mut kind = None;

            for effect_index in 0..8 {
                let Some(flags) = hex(field(8 + effect_index * 2)) else {
                    continue;
                };

                let value = field(9 + effect_index * 2);
                let second = hex(value).unwrap_or(0);

                match flags & 0xFF {
                    0x03 | 0x05 | 0x06 => {
                        damage += unscramble_damage(value);
                        kind.get_or_insert(damage_type(flags));
                    }
                    0x04 => {
                        let amount = unscramble_damage(value);
                        if amount > 0 {
                            events.push(Event::Heal {
                                source,
                                target: if second & 0x8000 != 0 { source } else { target },
                                amount,
                                sequence,
                            });
                        }
                    }
                    _ => {}
                }
            }

            if damage > 0 {
                events.push(Event::Damage {
                    source,
                    source_name: field(3),
                    ability: field(5),
                    target,
                    amount: damage,
                    kind,
                });
            }

            if let Some(sequence) = sequence {
                events.push(Event::AbilityHit {
                    source,
                    action: hex(field(4)).unwrap_or(0),
                    ability: field(5),
                    target,
                    sequence,
                });
            }
        }
        "04" => {
            if let Some(id) = hex(field(2)) {
                events.push(Event::RemoveCombatant { id });
            }
        }
        "25" => {
            if let Some(target) = hex(field(2)) {
                events.push(Event::Death {
                    target,
                    source_name: field(5),
                });
            }
        }
        "33" => {
            if let Some(command) = hex(field(3)) {
                events.push(Event::Director { command });
            }
        }
        "24" => {
            let target = hex(field(2));
            let source = hex(field(17)).unwrap_or(0);
            let amount = hex(field(6)).unwrap_or(0) as u64;

            match (field(4), target) {
                ("DoT", Some(target)) if amount > 0 => events.push(Event::Damage {
                    source,
                    source_name: field(18),
                    ability: "DoT",
                    target,
                    amount,
                    kind: None,
                }),
                ("HoT", Some(target)) if amount > 0 => events.push(Event::Heal {
                    source,
                    target,
                    amount,
                    sequence: None,
                }),
                _ => {}
            }
        }
        "26" | "30" => {
            if let (Some(source), Some(target)) = (hex(field(5)), hex(field(7))) {
                events.push(Event::Status {
                    gained: fields[0] == "26",
                    id: hex(field(2)).unwrap_or(0),
                    name: field(3),
                    source,
                    target,
                });
            }
        }
        "12" => {
            if let (Some(job), Some(skill_speed), Some(spell_speed)) = (dec(2), dec(15), dec(16)) {
                events.push(Event::PlayerStats {
                    job: job as u8,
                    skill_speed,
                    spell_speed,
                });
            }
        }
        "37" => {
            if let (Some(target), Some(hp)) = (hex(field(2)), dec(5)) {
                events.push(Event::Vitals {
                    target,
                    hp,
                    max_hp: dec(6),
                    shield: field(9).parse().ok(),
                    sequence: hex(field(4)),
                });
            }
        }
        "38" => {
            if let (Some(target), Some(hp)) = (hex(field(2)), dec(5)) {
                events.push(Event::Vitals {
                    target,
                    hp,
                    max_hp: dec(6),
                    shield: field(9).parse().ok(),
                    sequence: None,
                });
            }
        }
        "39" => {
            if let (Some(target), Some(hp)) = (hex(field(2)), dec(4)) {
                events.push(Event::Vitals {
                    target,
                    hp,
                    max_hp: dec(5),
                    shield: None,
                    sequence: None,
                });
            }
        }
        _ => {}
    }

    let positions: &[(usize, usize)] = match fields[0] {
        "03" => &[(2, 17)],
        "20" => &[(2, 9)],
        "21" | "22" => &[(6, 30), (2, 40)],
        "24" => &[(2, 13), (17, 26)],
        "37" | "38" => &[(2, 11)],
        "39" => &[(2, 10)],
        _ => &[],
    };

    let mut moved = Vec::new();

    for &(id, x_field) in positions {
        let float = |index: usize| {
            field(index)
                .parse::<f32>()
                .ok()
                .filter(|value| value.is_finite())
        };

        if let (Some(id), Some(px), Some(py), Some(heading)) = (
            hex(field(id)),
            float(x_field),
            float(x_field + 1),
            float(x_field + 3),
        ) {
            if id != 0 && id != 0xE0000000 {
                moved.push(Event::Position {
                    id,
                    x: px,
                    y: py,
                    heading,
                });
            }
        }
    }

    events.splice(0..0, moved);

    if fields[0] == "20" {
        if let Some(source) = hex(field(2)) {
            events.push(Event::Cast {
                source,
                action: hex(field(4)).unwrap_or(0),
                ability: field(5),
                target: hex(field(6)).unwrap_or(0),
                secs: field(8).parse().unwrap_or(0.0),
            });
        }
    }

    if fields[0] == "264" {
        let float = |index: usize| {
            field(index)
                .parse::<f32>()
                .ok()
                .filter(|value| value.is_finite())
        };

        if let (Some(source), Some(sequence), "1", Some(x), Some(y)) =
            (hex(field(2)), hex(field(4)), field(5), float(6), float(7))
        {
            events.push(Event::EffectPosition {
                source,
                sequence,
                x,
                y,
            });
        }
    }

    if fields[0] == "263" {
        let float = |index: usize| {
            field(index)
                .parse::<f32>()
                .ok()
                .filter(|value| value.is_finite())
        };

        if let (Some(source), Some(action), Some(x), Some(y), Some(heading)) =
            (hex(field(2)), hex(field(3)), float(4), float(5), float(7))
        {
            events.push(Event::CastPosition {
                source,
                action,
                x,
                y,
                heading,
            });
        }
    }
    Some(Line { time_ms, events })
}

fn hex(text: &str) -> Option<u32> {
    if text.is_empty() {
        return None;
    }

    u32::from_str_radix(text, 16).ok()
}

pub fn unscramble_damage(field: &str) -> u64 {
    let len = field.len();

    if len <= 4 || !field.is_ascii() {
        return 0;
    }

    let Ok(mut damage) = u64::from_str_radix(&field[..len - 4], 16) else {
        return 0;
    };

    if field.as_bytes()[len - 4] == b'4' {
        let Ok(right) = u64::from_str_radix(&field[len - 2..], 16) else {
            return 0;
        };

        damage = damage.wrapping_sub(right).wrapping_add(right << 16);
    }

    damage
}

pub fn parse_timestamp(text: &str) -> Option<i64> {
    let bytes = text.as_bytes();

    if bytes.len() < 19 || bytes[4] != b'-' || bytes[7] != b'-' || bytes[10] != b'T' {
        return None;
    }

    let num = |range: std::ops::Range<usize>| text.get(range)?.parse::<i64>().ok();
    let year = num(0..4)?;
    let month = num(5..7)? as u32;
    let day = num(8..10)? as u32;
    let hour = num(11..13)?;
    let minute = num(14..16)?;
    let second = num(17..19)?;

    let mut index = 19;
    let mut millis = 0i64;

    if bytes.get(index) == Some(&b'.') {
        index += 1;
        let start = index;

        while index < bytes.len() && bytes[index].is_ascii_digit() {
            index += 1;
        }

        let digits = &text[start..index];
        let first3 = &digits[..digits.len().min(3)];
        millis = first3.parse::<i64>().ok()? * 10i64.pow(3 - first3.len() as u32);
    }

    let offset_minutes = match bytes.get(index) {
        Some(&sign @ (b'+' | b'-')) => {
            let hours = num(index + 1..index + 3)?;
            let minutes = num(index + 4..index + 6)?;
            let total = hours * 60 + minutes;
            if sign == b'-' { -total } else { total }
        }
        _ => 0,
    };

    let days = days_from_civil(year, month, day);
    let secs = days * 86400 + hour * 3600 + minute * 60 + second - offset_minutes * 60;
    Some(secs * 1000 + millis)
}
