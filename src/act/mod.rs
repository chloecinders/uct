pub mod aoe;
pub mod combatants;
mod effects;
pub mod format;
pub mod names;
pub mod opcodes;
pub mod output;
mod packets;
pub mod sqpack;
mod state;
mod status;

use uct_shared::record::{Reader, Record, RecordKind, SlotData};

use combatants::{Combatants, NetworkBuff, props_of};
use format::{Props, hex, net_fixed, opt_fixed, props_text, simple_uint, status_entries};
use names::Names;
use output::LogOutput;

#[repr(u16)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum LineKind {
    Chat = 0,
    ChangeZone = 1,
    ChangePrimaryPlayer = 2,
    AddCombatant = 3,
    RemoveCombatant = 4,
    PartyList = 11,
    PlayerStats = 12,
    StartsCasting = 20,
    ActionEffect = 21,
    AoeActionEffect = 22,
    CancelAction = 23,
    DotHot = 24,
    Death = 25,
    StatusAdd = 26,
    TargetIcon = 27,
    WaymarkMarker = 28,
    SignMarker = 29,
    StatusRemove = 30,
    Gauge = 31,
    ActorControl = 33,
    Targetable = 34,
    Tether = 35,
    LimitBreak = 36,
    EffectResult = 37,
    StatusList = 38,
    UpdateHp = 39,
    ChangeMap = 40,
    SystemLogMessage = 41,
    StatusList3 = 42,
    StatusListForay3 = 43,
    Settings = 249,
    Version = 253,
    CastPosition = 263,
    EffectPosition = 264,
}

#[derive(Default)]
pub struct Lines(Vec<(LineKind, i64, String)>);

impl Lines {
    pub fn push(&mut self, kind: LineKind, time_ms: i64, text: String) {
        self.0.push((kind, time_ms, text));
    }
}

pub struct Tracker {
    combatants: Combatants,
    names: Names,
    output: LogOutput,
    pending_slots: Vec<(usize, u64, Option<SlotData>)>,
    last_stats: String,
    held_stats: Option<(u32, Vec<u8>)>,
    held_chat: Vec<(i64, String)>,
    signs: [u32; 32],
    waymarks: [bool; 32],
    content_id: u64,
}

impl Default for Tracker {
    fn default() -> Self {
        Self::new()
    }
}

pub fn version_text() -> String {
    "UCT based on FFXIV_ACT_Plugin Version: 3.0.3.7 (50BCD605C50A749F)".to_string()
}

fn u16_at(payload: &[u8], offset: usize) -> u16 {
    payload
        .get(offset..offset + 2)
        .map_or(0, |bytes| u16::from_le_bytes([bytes[0], bytes[1]]))
}

fn u32_at(payload: &[u8], offset: usize) -> u32 {
    payload.get(offset..offset + 4).map_or(0, |bytes| {
        u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]])
    })
}

fn u64_at(payload: &[u8], offset: usize) -> u64 {
    payload
        .get(offset..offset + 8)
        .map_or(0, |bytes| u64::from_le_bytes(bytes.try_into().unwrap()))
}

fn f32_at(payload: &[u8], offset: usize) -> f32 {
    f32::from_bits(u32_at(payload, offset))
}

fn u8_at(payload: &[u8], offset: usize) -> u8 {
    payload.get(offset).copied().unwrap_or(0)
}

impl Tracker {
    pub fn new() -> Self {
        Self {
            combatants: Combatants::default(),
            names: Names::default(),
            output: LogOutput::new(),
            pending_slots: Vec::new(),
            last_stats: String::new(),
            held_stats: None,
            held_chat: Vec::new(),
            signs: [0; 32],
            waymarks: [false; 32],
            content_id: 0,
        }
    }

    pub fn set_names(&mut self, names: Names) {
        self.names = names;
    }

    pub fn start(&mut self, time_ms: i64) -> Vec<String> {
        let mut lines = vec![
            self.output
                .line(LineKind::Version, time_ms, &version_text()),
        ];

        for text in [
            "Selected Language ID: English, Disable Damage Shield: False, Disable Combine Pets: False, Parse Filter: None, DoTCrits: False, RealDoTs: False",
            "Selected Process ID: 0, Dump All Network Data: False, Disable Combat Log: False, Region: Global",
        ] {
            lines.push(self.output.line(LineKind::Settings, time_ms, text));
        }

        lines
    }

    pub fn last_ms(&self) -> i64 {
        self.output.last_ms()
    }

    pub fn save(&self) -> Vec<u8> {
        use state::{put_slot, put_str};
        let mut builder = self.combatants.save(Record::new(1));

        builder = self
            .output
            .save(builder)
            .u32(self.pending_slots.len() as u32);

        for (index, address, data) in &self.pending_slots {
            builder = put_slot(builder.u32(*index as u32).u64(*address), data);
        }

        builder = put_str(builder, &self.last_stats);
        builder = match &self.held_stats {
            Some((actor_id, stats)) => builder
                .u8(1)
                .u32(*actor_id)
                .u32(stats.len() as u32)
                .bytes(stats),
            None => builder.u8(0),
        };

        builder = builder.u32(self.held_chat.len() as u32);

        for (time, line) in &self.held_chat {
            builder = put_str(builder.u64(*time as u64), line);
        }

        for sign in self.signs {
            builder = builder.u32(sign);
        }

        for waymark in self.waymarks {
            builder = builder.u8(waymark as u8);
        }

        builder.u64(self.content_id).u32(0x55435453).0
    }

    pub fn restore(&mut self, data: &[u8]) -> bool {
        use state::{count, get_slot, get_str};

        if data.first() != Some(&1) {
            return false;
        }

        let mut reader = Reader::new(data);

        let parsed = (|| {
            let combatants = Combatants::restore(&mut reader)?;
            let output = LogOutput::restore(&mut reader);
            let entry_count = count(&mut reader)?;
            let mut pending_slots = Vec::with_capacity(entry_count);

            for _ in 0..entry_count {
                let index = reader.u32() as usize;
                let address = reader.u64();
                pending_slots.push((index, address, get_slot(&mut reader)?));
            }

            let last_stats = get_str(&mut reader)?;
            let held_stats = match reader.u8() {
                0 => None,
                1 => {
                    let actor_id = reader.u32();
                    let count = count(&mut reader)?;
                    Some((actor_id, reader.bytes(count).to_vec()))
                }
                _ => return None,
            };

            let count = count(&mut reader)?;
            let mut held_chat = Vec::with_capacity(count);

            for _ in 0..count {
                let time = reader.u64() as i64;
                held_chat.push((time, get_str(&mut reader)?));
            }

            let mut signs = [0u32; 32];

            for sign in &mut signs {
                *sign = reader.u32();
            }

            let mut waymarks = [false; 32];

            for waymark in &mut waymarks {
                *waymark = reader.u8() != 0;
            }

            let content_id = reader.u64();

            if reader.u32() != 0x55435453 || reader.remaining() != 0 {
                return None;
            }

            Some((
                combatants,
                output,
                pending_slots,
                last_stats,
                held_stats,
                held_chat,
                signs,
                waymarks,
                content_id,
            ))
        })();

        let Some((
            combatants,
            output,
            pending_slots,
            last_stats,
            held_stats,
            held_chat,
            signs,
            waymarks,
            content_id,
        )) = parsed
        else {
            return false;
        };

        self.combatants = combatants;
        self.output = output;
        self.pending_slots = pending_slots;
        self.last_stats = last_stats;
        self.held_stats = held_stats;
        self.held_chat = held_chat;
        self.signs = signs;
        self.waymarks = waymarks;
        self.content_id = content_id;
        true
    }

    pub fn handle(&mut self, record: &[u8]) -> Vec<String> {
        let mut lines = Lines::default();

        match record.first().copied().and_then(RecordKind::from_u8) {
            Some(RecordKind::Packet) => self.packet(record, &mut lines),
            Some(RecordKind::ActionEffect) => self.action_effect(record, &mut lines),
            Some(RecordKind::Chat) => {
                let mut reader = Reader::new(record);
                let time = reader.u32() as i64 * 1000;
                let kind = reader.u16();
                let _flags = reader.u16();
                let rest = reader.rest();
                let columns = sqpack::se_columns(rest.strip_prefix(&[0x1F]).unwrap_or(rest));
                let text = |column: usize| {
                    columns.get(column).map_or(String::new(), |column_text| {
                        sqpack::se_chat_text(column_text)
                    })
                };

                let line = format!(
                    "{kind:04X}|{}|{}",
                    text(0),
                    text(1).replace(['\r', '\n'], " ")
                );

                if self.combatants.has_player() || self.held_chat.len() >= 200 {
                    for (held_time, held) in self.held_chat.drain(..) {
                        lines.push(LineKind::Chat, held_time, held);
                    }
                    lines.push(LineKind::Chat, time, line);
                } else {
                    self.held_chat.push((time, line));
                }
            }

            Some(RecordKind::Slots) => {
                let mut reader = Reader::new(record);
                let count = reader.u8() as usize;
                for _ in 0..count {
                    let index = reader.u8() as usize;
                    let address = reader.u64();
                    let data = (address != 0).then(|| SlotData::read(&mut reader));
                    self.pending_slots.push((index, address, data));
                }
            }

            Some(RecordKind::Scan) => {
                let mut reader = Reader::new(record);
                let time = reader.u64() as i64;
                let refresh = reader.u8() != 0;
                let territory = reader.u32();
                let party_size = reader.u8();
                let mut party = [0u32; 28];

                for id in &mut party {
                    *id = reader.u32();
                }

                self.content_id = reader.u64();

                let map =
                    (record.len() >= (1 + 8 + 1 + 4 + 1 + 28 * 4 + 8 + 4)).then(|| reader.u32());
                for (index, address, data) in self.pending_slots.drain(..) {
                    self.combatants.set_slot(index, address, data);
                }

                let from = lines.0.len();

                self.combatants.apply_scan(
                    time,
                    refresh,
                    (territory, map),
                    party_size,
                    party,
                    &self.names,
                    &mut lines,
                );

                self.write_held_stats(time, from, &mut lines);

                if self.combatants.has_player() {
                    for (held_time, held) in self.held_chat.drain(..) {
                        lines.push(LineKind::Chat, held_time, held);
                    }
                }
            }
            Some(RecordKind::ChatRecovery) | None => {}
        }

        lines
            .0
            .into_iter()
            .map(|(kind, time, text)| self.output.line(kind, time, &text))
            .collect()
    }

    fn name(&self, id: u32) -> Option<String> {
        self.combatants
            .by_id(id)
            .and_then(|combatant| combatant.name.clone())
    }
}
