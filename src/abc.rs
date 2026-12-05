use crate::act::aoe;

pub type Span = (i64, i64);

pub fn merge(mut spans: Vec<Span>) -> Vec<Span> {
    spans.retain(|span| span.1 > span.0);
    spans.sort_unstable();

    let mut out: Vec<Span> = Vec::with_capacity(spans.len());

    for span in spans {
        match out.last_mut() {
            Some(last) if span.0 <= last.1 => last.1 = last.1.max(span.1),
            _ => out.push(span),
        }
    }

    out
}

pub fn subtract(spans: &[Span], removed: &[Span]) -> Vec<Span> {
    let mut out = Vec::new();
    let mut first_removed = 0;

    for &(start, end) in spans {
        let mut from = start;

        while first_removed < removed.len() && removed[first_removed].1 <= from {
            first_removed += 1;
        }

        let mut removed_index = first_removed;

        while removed_index < removed.len() && removed[removed_index].0 < end {
            if removed[removed_index].0 > from {
                out.push((from, removed[removed_index].0));
            }

            from = from.max(removed[removed_index].1);
            removed_index += 1;
        }

        if from < end {
            out.push((from, end));
        }
    }
    out
}

pub fn intersect(spans: &[Span], other: &[Span]) -> Vec<Span> {
    subtract(spans, &subtract(spans, other))
}

pub fn length(spans: &[Span]) -> i64 {
    spans.iter().map(|span| span.1 - span.0).sum()
}

#[derive(Clone, Copy)]
pub struct Use {
    pub start: i64,
    pub action: u32,
    pub cast_ms: i64,
}

#[derive(Clone, Copy, PartialEq)]
pub struct Stats {
    pub skill_speed: u32,
    pub spell_speed: u32,
}

pub fn status_haste(name: &str) -> Option<u32> {
    match name {
        "Fuka" => Some(13),
        "Swiftscaled" => Some(15),
        "Presence of Mind" => Some(20),
        "Circle of Power" => Some(15),
        "Inspiration" => Some(25),
        _ => None,
    }
}

pub fn trait_haste(job: u8) -> u32 {
    match job {
        20 => 20,
        30 => 15,
        _ => 0,
    }
}

const LEVELS: [(u32, u32); 4] = [(364, 900), (380, 1300), (400, 1900), (420, 2780)];

fn formula(base_ms: i64, speed: u32, level: usize, haste: u32) -> i64 {
    let (sub, div) = LEVELS[level];
    let speed_mod = 130 * (speed.max(sub) - sub) as i64 / div as i64;
    let gcd = (1000 - speed_mod) * base_ms / 1000;
    let gcd = gcd * (100 - haste as i64) / 100;
    gcd / 10 * 10
}

fn measured(base_ms: i64, ratio: f64, haste: u32) -> i64 {
    let gcd = ((base_ms as f64 * ratio) as i64) / 10 * 10;
    let gcd = gcd * (100 - haste as i64) / 100;
    gcd / 10 * 10
}

pub fn rolling(
    uses: &[Use],
    haste: &[(i64, i64, u32)],
    job: u8,
    stats: Option<Stats>,
) -> Vec<Span> {
    let base_haste = trait_haste(job);
    let haste_at = |time: i64| {
        haste
            .iter()
            .filter(|haste| haste.0 <= time && time < haste.1)
            .map(|haste| haste.2)
            .fold(base_haste, u32::max)
    };

    let gcds: Vec<Option<aoe::Gcd>> = uses
        .iter()
        .map(|action_use| aoe::gcd(action_use.action))
        .collect();

    let mut ratios = Vec::new();

    for (index, pair) in uses.windows(2).enumerate() {
        let (first, second) = (pair[0], pair[1]);
        let Some(gcd) = gcds[index].filter(|gcd| gcd.scaled) else {
            continue;
        };

        if first.cast_ms >= gcd.recast_ms as i64 {
            continue;
        }

        let with_haste = gcd.recast_ms as f64 * (100 - haste_at(first.start)) as f64 / 100.;
        let ratio = (second.start - first.start) as f64 / with_haste;

        if (0.72..=1.02).contains(&ratio) {
            ratios.push(ratio);
        }
    }
    let ratio = most_common(&ratios);

    let spells = gcds.iter().flatten().filter(|gcd| gcd.spell).count();
    let weaponskills = gcds.iter().flatten().filter(|gcd| !gcd.spell).count();

    let level = match (stats, ratio) {
        (Some(st), Some(ratio)) => {
            let speed = if spells > weaponskills {
                st.spell_speed
            } else {
                st.skill_speed
            };

            (0..LEVELS.len())
                .min_by(|&left, &right| {
                    let off = |level| (formula(2500, speed, level, 0) as f64 / 2500. - ratio).abs();
                    off(left).total_cmp(&off(right))
                })
                .unwrap_or(LEVELS.len() - 1)
        }
        _ => LEVELS.len() - 1,
    };

    uses.iter()
        .zip(&gcds)
        .map(|(action_use, gcd)| {
            let recast = match gcd {
                None => 0,
                Some(gcd) if !gcd.scaled => gcd.recast_ms as i64,
                Some(gcd) => {
                    let base = gcd.recast_ms as i64;
                    let haste = haste_at(action_use.start);

                    match stats {
                        Some(st) => {
                            let speed = if gcd.spell {
                                st.spell_speed
                            } else {
                                st.skill_speed
                            };
                            formula(base, speed, level, haste)
                        }

                        None => measured(base, ratio.unwrap_or(1.), haste),
                    }
                }
            };

            (
                action_use.start,
                action_use.start + recast.max(action_use.cast_ms),
            )
        })
        .collect()
}

fn most_common(ratios: &[f64]) -> Option<f64> {
    if ratios.len() < 8 {
        return None;
    }

    let mut bins: std::collections::HashMap<i64, usize> = std::collections::HashMap::new();

    for ratio in ratios {
        *bins.entry((ratio / 0.005).round() as i64).or_default() += 1;
    }

    let (&bin, _) = bins
        .iter()
        .max_by_key(|&(bin_key, bin_count)| (*bin_count, -bin_key))?;

    let centre = bin as f64 * 0.005;
    let near: Vec<f64> = ratios
        .iter()
        .copied()
        .filter(|ratio| (ratio - centre).abs() <= 0.008)
        .collect();

    Some(near.iter().sum::<f64>() / near.len() as f64)
}

pub fn threat(hits: &[i64], end: i64) -> Vec<Span> {
    merge(
        hits.iter()
            .map(|&time| ((time - 2500).max(0), (time + 2500).min(end)))
            .collect(),
    )
}

pub struct Idle {
    pub active_ms: i64,
    pub idle_ms: i64,
    pub longest_ms: i64,
}

pub fn idle(threat: &[Span], dead: Vec<Span>, rolling: Vec<Span>) -> Idle {
    let active = subtract(threat, &merge(dead));
    let idle = subtract(&active, &merge(rolling));

    Idle {
        active_ms: length(&active),
        idle_ms: length(&idle),
        longest_ms: idle.iter().map(|span| span.1 - span.0).max().unwrap_or(0),
    }
}
