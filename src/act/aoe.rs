use std::collections::HashMap;
use std::sync::OnceLock;

use super::names::game_dir;
use super::sqpack::{Pack, Sheet};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Shape {
    Circle { radius: f32 },
    Donut { inner: f32, outer: f32 },
    Cone { radius: f32, angle: f32 },
    Line { length: f32, width: f32 },
    Charge { width: f32 },
    Cross { length: f32, width: f32 },
}

impl Shape {
    pub fn is_raidwide(&self) -> bool {
        matches!(self, Shape::Circle { radius } if *radius >= 40.)
    }
}

#[derive(Default)]
struct Data {
    shapes: HashMap<u32, Shape>,
    hitboxes: HashMap<u32, f32>,
    gcds: HashMap<u32, Gcd>,
    recasts: HashMap<u32, Recast>,
}

#[derive(Clone, Copy)]
pub struct Recast {
    pub group: u32,
    pub ms: i64,
    pub charges: u32,
}

#[derive(Clone, Copy)]
pub struct Gcd {
    pub recast_ms: u32,
    pub spell: bool,
    pub scaled: bool,
}

pub fn shape(action: u32) -> Option<Shape> {
    data().shapes.get(&action).copied()
}

pub fn hitbox(bnpc_base: u32) -> Option<f32> {
    data().hitboxes.get(&bnpc_base).copied()
}

pub fn gcd(action: u32) -> Option<Gcd> {
    data().gcds.get(&action).copied()
}

pub fn recast(action: u32) -> Option<Recast> {
    data().recasts.get(&action).copied()
}

pub fn load() {
    data();
}

fn data() -> &'static Data {
    static DATA: OnceLock<Data> = OnceLock::new();
    DATA.get_or_init(|| read().unwrap_or_default())
}

fn read() -> Option<Data> {
    let pack = Pack::open_exd(&game_dir()?).ok()?;
    let action = Sheet::load(&pack, "Action")?;

    Some(Data {
        shapes: read_shapes(&pack, &action)?,
        hitboxes: read_hitboxes(&pack)?,
        gcds: read_gcds(&action),
        recasts: read_recasts(&action),
    })
}

fn read_gcds(action: &Sheet) -> HashMap<u32, Gcd> {
    let mut out = HashMap::new();

    for id in action.ids() {
        let int = |column| action.int(id, column).unwrap_or(0);
        let (recast_ms, scaled) = if int(41) == 58 {
            ((int(40) * 100) as u32, true)
        } else if int(42) == 58 {
            (500, false)
        } else {
            continue;
        };

        out.insert(
            id,
            Gcd {
                recast_ms,
                spell: int(3) == 2,
                scaled,
            },
        );
    }

    out
}

fn read_recasts(action: &Sheet) -> HashMap<u32, Recast> {
    let mut out = HashMap::new();

    for id in action.ids() {
        let int = |column| action.int(id, column).unwrap_or(0);

        if int(41) == 58 || int(40) <= 0 {
            continue;
        }

        out.insert(
            id,
            Recast {
                group: int(41) as u32,
                ms: int(40) * 100,
                charges: int(43).max(1) as u32,
            },
        );
    }

    out
}

fn read_hitboxes(pack: &Pack) -> Option<HashMap<u32, f32>> {
    let base = Sheet::load(pack, "BNpcBase")?;
    let chara = Sheet::load(pack, "ModelChara")?;
    let skeleton = Sheet::load(pack, "ModelSkeleton")?;
    let mut out = HashMap::new();

    for id in base.ids() {
        let scale = base.float(id, 4).unwrap_or(1.);
        let Some(model) = base
            .int(id, 5)
            .and_then(|chara_row| chara.int(chara_row as u32, 1))
        else {
            continue;
        };

        if let Some(radius) = skeleton.float(model as u32, 0) {
            if radius > 0. && scale > 0. {
                out.insert(id, radius * scale);
            }
        }
    }

    Some(out)
}

fn read_shapes(pack: &Pack, action: &Sheet) -> Option<HashMap<u32, Shape>> {
    let omen = Sheet::load(pack, "Omen")?;
    let mut out = HashMap::new();

    for id in action.ids() {
        let int = |column| action.int(id, column).unwrap_or(0);
        let range = int(29) as f32;
        let width = int(30) as f32;
        let path = match int(54) {
            omen_id if omen_id > 0 => omen.string(omen_id as u32, 0).unwrap_or_default(),
            _ => String::new(),
        };

        let shape = match int(28) {
            2 | 5 | 6 | 7 if range > 0. => Shape::Circle { radius: range },
            3 | 13 if range > 0. => Shape::Cone {
                radius: range,
                angle: cone_angle(&path).unwrap_or(90.).to_radians(),
            },
            4 | 12 if range > 0. && width > 0. => Shape::Line {
                length: range,
                width,
            },
            8 if width > 0. => Shape::Charge { width },
            10 if range > 0. => Shape::Donut {
                inner: range * donut_hole(&path).unwrap_or(0.3),
                outer: range,
            },
            11 if range > 0. && width > 0. => Shape::Cross {
                length: range,
                width,
            },
            _ => continue,
        };
        out.insert(id, shape);
    }

    Some(out)
}

fn digits_after<'a>(path: &'a str, marker: &str) -> Option<&'a str> {
    let rest = &path[path.find(marker)? + marker.len()..];
    let rest = rest.trim_start_matches('_');
    let end = rest
        .find(|character: char| !character.is_ascii_digit())
        .unwrap_or(rest.len());

    (end > 0).then(|| &rest[..end])
}

fn cone_angle(path: &str) -> Option<f32> {
    let angle: f32 = digits_after(path, "fan")?.parse().ok()?;
    (angle > 0. && angle <= 360.).then_some(angle)
}

fn donut_hole(path: &str) -> Option<f32> {
    for marker in ["sircle", "circle", "sicle"] {
        if let Some(digits) = digits_after(path, marker).filter(|found| found.len() == 4) {
            let outer: f32 = digits[..2].parse().ok()?;
            let inner: f32 = digits[2..].parse().ok()?;
            if outer > 0. && inner < outer {
                return Some(inner / outer);
            }
        }
    }

    let rest = &path[path.find("donut")? + 5..];
    let mut parts = rest.split('_');
    let outer: f32 = parts.next()?.parse().ok()?;
    let inner: f32 = parts.next()?.parse().ok()?;

    (outer > 0. && inner < outer).then(|| inner / outer)
}
