use super::*;

#[derive(Clone, PartialEq, Default)]
pub struct Row {
    pub name: String,
    pub job: u8,
    pub damage: u64,
    pub dps: f64,
    pub is_you: bool,
}

#[derive(Clone, PartialEq, Default)]
pub struct HealRow {
    pub name: String,
    pub job: u8,
    pub effective: u64,
    pub ehps: f64,
    pub raw: u64,
    pub mitigated: u64,
    pub is_you: bool,
}

#[derive(Clone, PartialEq, Default)]
pub struct DeathRow {
    pub secs: i64,
    pub name: String,
    pub job: u8,
    pub is_you: bool,
    pub ability: String,
    pub source: String,
    pub amount: u64,
}

#[derive(Clone, PartialEq, Default)]
pub struct CooldownRow {
    pub name: String,
    pub job: u8,
    pub is_self: bool,
    pub uses: Vec<CooldownUse>,
}

#[derive(Clone, PartialEq, Default)]
pub struct CooldownUse {
    pub ability: String,
    pub secs: i64,
}

#[derive(Clone, PartialEq, Default)]
pub struct AbcRow {
    pub name: String,
    pub job: u8,
    pub is_self: bool,
    pub idle_secs: f64,
    pub uptime: f64,
    pub longest_secs: f64,
}

#[derive(Clone, PartialEq, Default)]
pub struct DotRow {
    pub name: String,
    pub job: u8,
    pub is_self: bool,
    pub dot: String,
    pub uptime: f64,
}

#[derive(Clone, PartialEq, Default)]
pub struct HeldRow {
    pub name: String,
    pub job: u8,
    pub is_self: bool,
    pub ability: String,
    pub uses: u32,
    pub held_secs: f64,
    pub missed: u32,
}

#[derive(Clone, PartialEq, Default)]
pub struct Snapshot {
    pub zone: String,
    pub status: String,
    pub started: String,
    pub start_ms: i64,
    pub cleared: bool,
    pub duty: bool,
    pub incomplete: bool,
    pub duration_secs: u64,
    pub boss: Option<Boss>,
    pub active: bool,
    pub total_dps: f64,
    pub rows: Vec<Row>,
    pub total_ehps: f64,
    pub heal_rows: Vec<HealRow>,
    pub deaths: Vec<DeathRow>,
    pub cooldowns: Vec<CooldownRow>,
    pub abc: Vec<AbcRow>,
    pub dots: Vec<DotRow>,
    pub held: Vec<HeldRow>,
    pub replay: Option<ReplayRef>,
}

impl Snapshot {
    pub fn summary(&self) -> Summary {
        Summary {
            zone: self.zone.clone(),
            started: self.started.clone(),
            start_ms: self.start_ms,
            cleared: self.cleared,
            duty: self.duty,
            incomplete: self.incomplete,
            duration_secs: self.duration_secs,
            job: self.rows.iter().find(|row| row.is_you).map(|row| row.job),
            boss: self.boss.clone(),
            party: {
                let mut party: Vec<String> = self.rows.iter().map(|row| row.name.clone()).collect();
                party.sort_unstable();
                party.dedup();
                party
            },
        }
    }
}

#[derive(Clone, PartialEq, Default)]
pub struct Summary {
    pub zone: String,
    pub started: String,
    pub start_ms: i64,
    pub cleared: bool,
    pub duty: bool,
    pub incomplete: bool,
    pub duration_secs: u64,
    pub job: Option<u8>,
    pub boss: Option<Boss>,
    pub party: Vec<String>,
}

#[derive(Clone, PartialEq, Default)]
pub struct Boss {
    pub name: String,
    pub hp_percent: f32,
    pub phase: u8,
}

pub struct LogRange {
    pub path: std::path::PathBuf,
    pub seed: Vec<String>,
    pub from: u64,
    pub to: u64,
}

#[derive(Clone)]
pub enum Detail {
    Loaded(std::sync::Arc<Snapshot>),
    File(std::sync::Arc<LogRange>),
    None,
}

#[derive(Clone)]
pub struct Past {
    pub summary: Summary,
    pub detail: Detail,
}
