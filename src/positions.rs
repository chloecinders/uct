use std::collections::HashMap;
use std::sync::Arc;

use crate::act::aoe::Shape;

#[derive(Clone, Copy, PartialEq)]
pub struct Sample {
    pub ms: i32,
    pub x: f32,
    pub y: f32,
    pub heading: f32,
}

#[derive(Default)]
pub struct Track {
    samples: Vec<Sample>,
    pending: Option<Sample>,
}

impl Track {
    pub fn push(&mut self, sample: Sample) {
        if let Some(last) = self.samples.last() {
            if sample.ms < last.ms {
                return;
            }

            let moved = (sample.x - last.x).hypot(sample.y - last.y);

            if moved < 0.2 && turn(last.heading, sample.heading) < 0.15 {
                self.pending = Some(sample);
                return;
            }
        }

        if let Some(pending) = self.pending.take() {
            self.samples.push(pending);
        }

        self.samples.push(sample);
    }

    pub fn finish(mut self) -> Vec<Sample> {
        if let Some(pending) = self.pending.take() {
            self.samples.push(pending);
        }

        self.samples
    }
}

fn turn(from: f32, to: f32) -> f32 {
    let difference = (from - to).rem_euclid(std::f32::consts::TAU);
    difference.min(std::f32::consts::TAU - difference)
}

#[derive(Clone, Copy, PartialEq)]
pub enum Side {
    Party,
    Enemy,
}

pub struct Actor {
    pub name: String,
    pub job: u8,
    pub radius: f32,
    pub side: Side,
    pub is_you: bool,
    pub samples: Vec<Sample>,
    pub dead: Vec<(i32, Option<i32>)>,
    pub hits: Vec<i32>,
    pub signs: Vec<(u8, i32, Option<i32>)>,
    pub statuses: Vec<(u32, i32, Option<i32>)>,
}

#[derive(Clone, Copy, PartialEq)]
pub enum Mark {
    BeamLeft,
    BeamRight,
}

impl Mark {
    pub fn of_status(id: u32) -> Option<Self> {
        match id {
            0xD7C => Some(Self::BeamRight),
            0xD7D => Some(Self::BeamLeft),
            _ => None,
        }
    }
}

pub struct Cast {
    pub start_ms: i32,
    pub end_ms: i32,
    pub caster: String,
    pub ability: String,
}

pub struct Aoe {
    pub start_ms: i32,
    pub end_ms: i32,
    pub shape: Shape,
    pub x: f32,
    pub y: f32,
    pub heading: f32,
    pub target: Option<usize>,
}

pub struct Action {
    pub ms: i32,
    pub cast_ms: i32,
    pub caster: String,
    pub ability: String,
}

pub struct Replay {
    pub duration_ms: i32,
    pub actors: Vec<Actor>,
    pub casts: Vec<Cast>,
    pub aoes: Vec<Aoe>,
    pub actions: Vec<Action>,
}

impl Actor {
    pub fn at(&self, ms: f32) -> Option<Sample> {
        let first = self.samples.first()?;

        if ms < first.ms as f32 {
            return (first.ms <= 0).then_some(*first);
        }

        let index = self
            .samples
            .partition_point(|sample| (sample.ms as f32) <= ms);

        let before = self.samples[index - 1];

        let Some(&after) = self.samples.get(index) else {
            let gone = self.side == Side::Enemy && ms > before.ms as f32 + 8000.;
            return (!gone).then_some(before);
        };

        let fraction =
            ((ms - before.ms as f32) / (after.ms - before.ms).max(1) as f32).clamp(0., 1.);
        let mut difference = (after.heading - before.heading).rem_euclid(std::f32::consts::TAU);

        if difference > std::f32::consts::PI {
            difference -= std::f32::consts::TAU;
        }

        Some(Sample {
            ms: ms as i32,
            x: before.x + (after.x - before.x) * fraction,
            y: before.y + (after.y - before.y) * fraction,
            heading: before.heading + difference * fraction,
        })
    }

    pub fn sign_at(&self, ms: f32) -> Option<u8> {
        self.signs
            .iter()
            .rev()
            .find(|&&(_, from, to)| ms >= from as f32 && to.is_none_or(|until| ms < until as f32))
            .map(|sign| sign.0)
    }

    pub fn marks_at(&self, ms: f32) -> impl Iterator<Item = Mark> + '_ {
        self.statuses
            .iter()
            .filter(move |&&(_, from, to)| {
                ms >= from as f32 && to.is_none_or(|until| ms < until as f32)
            })
            .filter_map(|status| Mark::of_status(status.0))
    }

    pub fn dead_at(&self, ms: f32) -> bool {
        self.dead.iter().any(|&(died, raised)| {
            ms >= died as f32 && raised.is_none_or(|raised_at| ms < raised_at as f32)
        })
    }
}

#[derive(Clone)]
pub struct ReplayRef(pub Arc<Replay>);

impl PartialEq for ReplayRef {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

#[derive(Default)]
pub struct Recorder {
    pub paths: HashMap<u32, Track>,
    pub deaths: Vec<(u32, i32, Option<i32>)>,
    pub casts: Vec<RecordedCast>,
    pub hit_abilities: Vec<HitAbilities>,
    pub hits: Vec<(i32, u32)>,
    pub last_hit_ability: (u32, u32),
    pub signs: Vec<(u32, u8, i32, Option<i32>)>,
    pub statuses: Vec<(u32, u32, i32, Option<i32>)>,
}

pub struct RecordedCast {
    pub start_ms: i32,
    pub end_ms: i32,
    pub caster: u32,
    pub action: u32,
    pub ability: String,
    pub target: u32,
    pub source_position: Option<(f32, f32, f32)>,
    pub cast_position: Option<(f32, f32, f32)>,
}

pub struct HitAbilities {
    pub ms: i32,
    pub caster: u32,
    pub action: u32,
    pub ability: String,
    pub target: u32,
    pub source_position: Option<(f32, f32, f32)>,
    pub cast_position: Option<(f32, f32)>,
}

impl Recorder {
    pub fn died(&mut self, id: u32, ms: i32) {
        if !self
            .deaths
            .iter()
            .any(|death| death.0 == id && death.2.is_none())
        {
            self.deaths.push((id, ms, None));
        }
    }

    pub fn sign(&mut self, target: u32, sign: u8, ms: i32) {
        self.signs.push((target, sign, ms, None));
    }

    pub fn unsign(&mut self, target: u32, sign: u8, ms: i32) {
        for entry in &mut self.signs {
            if entry.0 == target && entry.1 == sign && entry.3.is_none() {
                entry.3 = Some(ms);
            }
        }
    }

    pub fn status(&mut self, target: u32, id: u32, gained: bool, ms: i32) {
        for status in &mut self.statuses {
            if status.0 == target && status.1 == id && status.3.is_none() {
                status.3 = Some(ms);
            }
        }
        if gained {
            self.statuses.push((target, id, ms, None));
        }
    }

    pub fn alive(&mut self, id: u32, ms: i32) {
        for death in &mut self.deaths {
            if death.0 == id && death.2.is_none() && ms > death.1 + 2000 {
                death.2 = Some(ms);
            }
        }
    }
}
