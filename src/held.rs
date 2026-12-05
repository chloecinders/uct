use crate::abc::{Span, intersect, length, merge, subtract};
use crate::act::aoe;

pub fn tracked(action: u32) -> bool {
    aoe::recast(action).is_some_and(|recast| recast.ms >= 15000)
}

pub fn windows(threat: &[Span], dead: Vec<Span>) -> Vec<Span> {
    let mut phases: Vec<Span> = Vec::new();

    for &(from, to) in threat {
        match phases.last_mut() {
            Some(last) if from - last.1 < 1000 => last.1 = to,
            _ => phases.push((from, to)),
        }
    }

    let grace: Vec<Span> = phases
        .iter()
        .map(|&(from, to)| (from + 25000, to))
        .collect();

    subtract(&intersect(threat, &merge(grace)), &merge(dead))
}

pub fn capped(uses: &[i64], recast_ms: i64, charges: u32, end: i64) -> Vec<Span> {
    let mut out = Vec::new();
    let mut charges_left = charges;
    let mut recharge = i64::MIN;
    let mut full_since = Some(i64::MIN / 2);

    for &time in uses {
        while charges_left < charges && recharge + recast_ms <= time {
            charges_left += 1;
            recharge += recast_ms;

            if charges_left == charges {
                full_since = Some(recharge);
            }
        }

        if let Some(from) = full_since.take() {
            out.push((from, time));
            recharge = time;
        }

        charges_left = charges_left.saturating_sub(1);
    }

    while charges_left < charges && recharge + recast_ms <= end {
        charges_left += 1;
        recharge += recast_ms;

        if charges_left == charges {
            full_since = Some(recharge);
        }
    }

    if let Some(from) = full_since {
        out.push((from, end));
    }

    out
}

pub struct Held {
    pub held_ms: i64,
    pub missed: u32,
}

pub fn held(uses: &[i64], recast_ms: i64, charges: u32, windows: &[Span], end: i64) -> Held {
    let held = intersect(windows, &merge(capped(uses, recast_ms, charges, end)));
    let held_ms = length(&held);

    Held {
        held_ms,
        missed: (held_ms / recast_ms.max(1)) as u32,
    }
}
