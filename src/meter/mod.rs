use std::collections::{HashMap, HashSet, VecDeque};

use crate::abc;
use crate::act::aoe;
use crate::cooldowns;
use crate::dots;
use crate::held;
use crate::logline::{self, Event, is_player};
use crate::mitigation::{self, DamageType};
use crate::positions::{
    self, HitAbilities, Mark, RecordedCast, Recorder, Replay, ReplayRef, Sample, Side, Track,
};

mod event;
mod hits;
mod recording;
mod rows;
mod summary;

pub use rows::*;

struct Combatant {
    name: String,
    job: u8,
    owner: u32,
    bnpc_base: u32,
}

pub struct Encounter {
    start_ms: i64,
    last_ms: i64,
    started: String,
    zone: String,
    cleared: bool,
    enemies: HashSet<u32>,
    enemy_hits: HashMap<u32, (i64, i64)>,
    foes: HashMap<u32, Foe>,
    retired: Vec<Foe>,
    damage: HashMap<u32, u64>,
    healing: HashMap<u32, u64>,
    effective: HashMap<u32, u64>,
    mitigated: HashMap<u32, u64>,
    deaths: Vec<(i64, u32, Option<Hit>)>,
    casts: Vec<(i64, u32, String, u32)>,
    positions: Recorder,
    duty: bool,
    gcds: Vec<(u32, abc::Use)>,
    haste: Vec<(u32, i64, i64, u32)>,
    hits: Vec<i64>,
    dot_ticks: Vec<(u64, Vec<(usize, Option<u32>)>)>,
    dot_spans: Vec<(usize, i64, i64)>,
}

struct Foe {
    name: String,
    first_ms: i64,
    last_ms: i64,
    damage: u64,
    hp: u32,
    max_hp: u32,
}

#[derive(Clone)]
struct Hit {
    ability: String,
    source: String,
    amount: u64,
}

struct PendingHeal {
    time_ms: i64,
    sequence: u32,
    source: u32,
    amount: u64,
}

#[derive(Default)]
struct Vitals {
    hp: Option<u32>,
    max_hp: u32,
    shield_hp: u64,
    shields: VecDeque<(u32, u64)>,
    damage_since_report: u64,
    pending: Vec<PendingHeal>,
    hits: VecDeque<(u32, u32)>,
}

#[derive(Default)]
pub struct Meter {
    combatants: HashMap<u32, Combatant>,
    vitals: HashMap<u32, Vitals>,
    mitigations: HashMap<u32, Vec<(String, u32)>>,
    dots: HashMap<u32, Vec<usize>>,
    dot_fit: dots::Fit,
    dot_on: HashMap<(u32, usize), i64>,
    last_hit: HashMap<u32, Hit>,
    last_position: HashMap<u32, (i64, f32, f32, f32)>,
    signs: HashMap<u8, u32>,
    prepull: VecDeque<(i64, u32, String, u32)>,
    last_cast: (u32, u32),
    casting: HashMap<u32, (i64, u32, i64)>,
    haste_on: HashMap<(u32, String), (i64, u32)>,
    stats: Option<(u8, abc::Stats)>,
    last_gcd: HashMap<u32, u32>,
    primary: u32,
    zone: String,
    zone_id: Option<u32>,
    in_duty: bool,
    encounter: Option<Encounter>,
    last: Option<Snapshot>,
    history: Vec<Past>,
    history_version: u64,
    file_history: usize,
    processing: bool,
    light: bool,
    latest_ms: i64,
    line_time: String,
    status: String,
}

impl Meter {
    pub fn light() -> Self {
        Self {
            light: true,
            ..Default::default()
        }
    }

    pub fn zone_id(&self) -> Option<u32> {
        self.zone_id
    }

    pub fn set_status(&mut self, status: impl Into<String>) {
        self.status = status.into();
    }

    pub fn feed(&mut self, line: &str) {
        let Some(parsed) = logline::parse(line) else {
            return;
        };

        let now = parsed.time_ms;
        self.latest_ms = self.latest_ms.max(now);
        self.line_time.clear();
        self.line_time
            .push_str(&line.split('|').nth(1).unwrap_or("").replacen('T', " ", 1));

        self.line_time.truncate(19);

        if self.encounter_over(now) {
            self.finish();
        }

        for event in parsed.events {
            self.event(now, event);
        }
    }

    fn engaged(&self, enc: &Encounter) -> bool {
        enc.enemies.iter().any(|id| {
            self.vitals
                .get(id)
                .is_some_and(|vitals| matches!(vitals.hp, Some(hp) if hp > 0 && hp < vitals.max_hp))
        })
    }

    fn encounter_over(&self, now: i64) -> bool {
        let Some(enc) = &self.encounter else {
            return false;
        };

        if self.in_duty {
            return false;
        }

        let idle = now - enc.last_ms;
        idle > 15000 && (idle > 180000 || !self.engaged(enc))
    }

    pub fn finish(&mut self) {
        let Some(enc) = self.encounter.take() else {
            return;
        };

        self.dot_fit.solve(self.latest_ms);
        let mut snap = self.summary(&enc, enc.last_ms);
        snap.active = false;

        if snap.rows.is_empty() {
            return;
        }

        let summary = snap.summary();

        let detail = if self.light {
            Detail::None
        } else {
            snap.replay = Some(ReplayRef(std::sync::Arc::new(self.replay(enc))));
            Detail::Loaded(std::sync::Arc::new(snap.clone()))
        };

        self.last = Some(snap);
        self.history.push(Past { summary, detail });
        self.history_version += 1;
    }

    pub fn set_file_history(&mut self, mut older: Vec<Past>) {
        let shown = self.file_history.min(self.history.len());
        let live: HashSet<i64> = self.history[shown..]
            .iter()
            .map(|past| past.summary.start_ms)
            .chain(self.encounter.as_ref().map(|encounter| encounter.start_ms))
            .collect();

        older.retain(|past| !live.contains(&past.summary.start_ms));
        self.file_history = older.len();
        older.extend(self.history.drain(shown..));
        self.history = older;
        self.history_version += 1;
    }

    pub fn processing(&self) -> bool {
        self.processing
    }

    pub fn set_processing(&mut self, processing: bool) {
        self.processing = processing;
    }

    pub fn history_version(&self) -> u64 {
        self.history_version
    }

    pub fn in_encounter(&self) -> bool {
        self.encounter.is_some()
    }

    pub fn in_duty(&self) -> bool {
        self.in_duty
    }

    pub fn set_in_duty(&mut self, in_duty: bool) {
        self.in_duty = in_duty;
    }

    pub fn history(&self) -> &[Past] {
        &self.history
    }

    pub fn take_history(&mut self) -> Vec<Past> {
        std::mem::take(&mut self.history)
    }

    fn credit_effective(&mut self, source: u32, amount: u64) {
        if amount == 0 || self.encounter.is_none() {
            return;
        }

        if let Some(player) = self.attribute(source) {
            *self
                .encounter
                .as_mut()
                .unwrap()
                .effective
                .entry(player)
                .or_default() += amount;
        }
    }
}

fn partial_pull(enc: &Encounter, damage: &HashMap<u32, u64>) -> bool {
    if !enc.duty {
        return false;
    }

    let mut present: HashSet<u32> = damage.keys().copied().filter(|&id| is_player(id)).collect();
    present.extend(
        enc.deaths
            .iter()
            .map(|death| death.1)
            .filter(|&id| is_player(id)),
    );

    present.extend(
        enc.healing
            .keys()
            .chain(enc.effective.keys())
            .copied()
            .filter(|&id| is_player(id)),
    );

    let dealt: Vec<u64> = damage
        .iter()
        .filter(|(id, _)| is_player(**id))
        .map(|(_, &dealt_amount)| dealt_amount)
        .collect();

    let top = dealt.iter().copied().max().unwrap_or(0);
    let real = dealt
        .iter()
        .filter(|&&dealt_amount| dealt_amount > 0 && dealt_amount * 10 >= top)
        .count();

    present.len() <= 24 && real * 2 < present.len()
}

fn final_boss(enc: &Encounter) -> Option<Boss> {
    let mut foes: Vec<&Foe> = enc
        .foes
        .values()
        .chain(&enc.retired)
        .filter(|foe| !foe.name.is_empty() && foe.max_hp > 0 && foe.damage > 0)
        .collect();

    foes.sort_by_key(|foe| (foe.first_ms, foe.last_ms));
    let total: u64 = foes.iter().map(|foe| foe.damage).sum();

    let mut phases: Vec<(i64, u64, Vec<&Foe>)> = Vec::new();

    for foe in foes {
        match phases.last_mut() {
            Some((end, damage, members)) if foe.first_ms < *end - 5000 => {
                *end = (*end).max(foe.last_ms);
                *damage += foe.damage;
                members.push(foe);
            }
            _ => phases.push((foe.last_ms, foe.damage, vec![foe])),
        }
    }

    phases.retain(|(_, damage, _)| damage * 100 >= total * 3);
    let phase = u8::try_from(phases.len()).unwrap_or(u8::MAX);
    let last = phases
        .last()?
        .2
        .iter()
        .max_by_key(|foe| (foe.max_hp, foe.last_ms))?;

    let hp_percent = if enc.cleared {
        0.
    } else {
        last.hp.min(last.max_hp) as f32 * 100. / last.max_hp as f32
    };

    Some(Boss {
        name: last.name.clone(),
        hp_percent,
        phase,
    })
}

fn landed(amount: u64, hp: Option<u32>, max_hp: u32) -> u64 {
    match hp {
        Some(hp) if max_hp > 0 => amount.min(max_hp.saturating_sub(hp) as u64),
        _ => amount,
    }
}

pub enum Role {
    Tank,
    Healer,
    Dps,
}

pub fn job_role(job: u8) -> Role {
    match job {
        1 | 3 | 19 | 21 | 32 | 37 => Role::Tank,
        6 | 24 | 28 | 33 | 40 => Role::Healer,
        _ => Role::Dps,
    }
}
