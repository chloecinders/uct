#[derive(Clone, Copy, Debug)]
pub struct Mitigation {
    pub physical: f64,
    pub magical: f64,
}

const fn both(percent: f64) -> Mitigation {
    Mitigation {
        physical: percent,
        magical: percent,
    }
}

const fn magic(percent: f64) -> Mitigation {
    Mitigation {
        physical: 0.0,
        magical: percent,
    }
}

const TABLE: &[(&str, Mitigation)] = &[
    ("Confession", both(0.10)),
    ("Temperance", both(0.10)),
    ("Aquaveil", both(0.15)),
    ("Fey Illumination", magic(0.05)),
    ("Sacred Soil", both(0.10)),
    ("Expedience", both(0.10)),
    ("Collective Unconscious", both(0.10)),
    ("Exaltation", both(0.10)),
    ("The Bole", both(0.10)),
    ("Kerachole", both(0.10)),
    ("Taurochole", both(0.10)),
    ("Holos", both(0.10)),
];

pub fn lookup(status_name: &str) -> Option<Mitigation> {
    TABLE
        .iter()
        .find(|(name, _)| *name == status_name)
        .map(|(_, fraction)| *fraction)
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum DamageType {
    Physical,
    Magical,
    Unique,
}

impl Mitigation {
    pub fn against(&self, kind: DamageType) -> f64 {
        match kind {
            DamageType::Physical => self.physical,
            DamageType::Magical => self.magical,
            DamageType::Unique => {
                if self.physical == self.magical {
                    self.physical
                } else {
                    0.0
                }
            }
        }
    }
}

pub fn prevented(dealt: u64, fractions: &[f64]) -> Vec<(usize, u64)> {
    let weights: Vec<f64> = fractions
        .iter()
        .map(|&fraction| {
            if fraction > 0.0 && fraction < 1.0 {
                -(1.0 - fraction).ln()
            } else {
                0.0
            }
        })
        .collect();

    let total_weight: f64 = weights.iter().sum();

    if total_weight <= 0.0 || dealt == 0 {
        return Vec::new();
    }

    let remaining: f64 = fractions
        .iter()
        .map(|&fraction| 1.0 - fraction.clamp(0.0, 0.99))
        .product();

    let before = dealt as f64 / remaining;
    let total = before - dealt as f64;

    weights
        .iter()
        .enumerate()
        .filter(|(_, weight)| **weight > 0.0)
        .map(|(index, weight)| (index, (total * weight / total_weight).round() as u64))
        .collect()
}
