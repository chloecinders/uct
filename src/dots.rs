pub fn potency(name: &str) -> Option<u64> {
    [
        ("Thunder", 45),
        ("Thunder II", 30),
        ("Thunder III", 50),
        ("Thunder IV", 35),
        ("High Thunder", 60),
        ("High Thunder II", 40),
        ("Aero", 30),
        ("Aero II", 50),
        ("Dia", 85),
        ("Bio", 20),
        ("Bio II", 40),
        ("Biolysis", 85),
        ("Combust", 50),
        ("Combust II", 60),
        ("Combust III", 70),
        ("Eukrasian Dosis", 40),
        ("Eukrasian Dosis II", 60),
        ("Eukrasian Dosis III", 90),
        ("Eukrasian Dyskrasia", 40),
        ("Venomous Bite", 15),
        ("Windbite", 20),
        ("Caustic Bite", 20),
        ("Stormbite", 25),
        ("Chaos Thrust", 40),
        ("Chaotic Spring", 45),
        ("Higanbana", 50),
        ("Sonic Break", 120),
        ("Bow Shock", 60),
        ("Circle of Scorn", 30),
        ("Bioblaster", 50),
        ("Baneful Impaction", 140),
    ]
    .iter()
    .find(|(dot_name, _)| *dot_name == name)
    .map(|&(_, potency)| potency)
}

pub fn maintained(name: &str) -> bool {
    potency(name).is_some()
        && ![
            "Sonic Break",
            "Bow Shock",
            "Circle of Scorn",
            "Bioblaster",
            "Baneful Impaction",
        ]
        .contains(&name)
}

#[derive(Default)]
pub struct Fit {
    keys: Vec<(String, u32)>,
    potencies: Vec<f64>,
    together: Vec<Vec<f64>>,
    sums: Vec<f64>,
    amount_potency: f64,
    potency_squared: f64,
    weights: Vec<f64>,
    solved_ms: i64,
    dirty: bool,
}

impl Fit {
    pub fn key(&mut self, name: &str, source: u32) -> Option<usize> {
        let potency = potency(name)? as f64;

        if let Some(index) = self
            .keys
            .iter()
            .position(|(dot_name, dot_source)| dot_name == name && *dot_source == source)
        {
            return Some(index);
        }

        self.keys.push((name.to_string(), source));
        self.potencies.push(potency);

        for row in &mut self.together {
            row.push(0.0);
        }

        self.together.push(vec![0.0; self.keys.len()]);
        self.sums.push(0.0);
        Some(self.keys.len() - 1)
    }

    pub fn source(&self, key: usize) -> u32 {
        self.keys[key].1
    }

    pub fn name(&self, key: usize) -> &str {
        &self.keys[key].0
    }

    pub fn add(&mut self, now: i64, dots: &[usize], amount: u64) {
        let amount = amount as f64;

        for &row in dots {
            for &column in dots {
                self.together[row][column] += 1.0;
            }

            self.sums[row] += amount;
        }

        let potency: f64 = dots.iter().map(|&index| self.potencies[index]).sum();
        self.amount_potency += amount * potency;
        self.potency_squared += potency * potency;
        self.dirty = true;

        if now - self.solved_ms >= 1000 {
            self.solve(now);
        }
    }

    pub fn solve(&mut self, now: i64) {
        if !self.dirty {
            return;
        }

        self.dirty = false;
        self.solved_ms = now;

        let size = self.keys.len();
        let prior: Vec<f64> = (0..size).map(|index| self.prior(index)).collect();
        let mut matrix: Vec<Vec<f64>> = self.together.clone();
        let mut rhs = self.sums.clone();

        for index in 0..size {
            matrix[index][index] += 3.0;
            rhs[index] += 3.0 * prior[index];
        }

        self.weights = solve_linear(matrix, rhs)
            .iter()
            .zip(&prior)
            .map(|(&weight, &prior_weight)| weight.max(prior_weight * 0.1))
            .collect();
    }

    fn prior(&self, key: usize) -> f64 {
        let per_potency = if self.potency_squared > 0.0 {
            self.amount_potency / self.potency_squared
        } else {
            1.0
        };

        self.potencies[key] * per_potency
    }

    pub fn shares(&self, dots: &[usize], amount: u64) -> Vec<f64> {
        let weights: Vec<f64> = dots
            .iter()
            .map(|&index| {
                self.weights
                    .get(index)
                    .copied()
                    .unwrap_or_else(|| self.prior(index))
            })
            .collect();

        let total: f64 = weights.iter().sum();

        if total <= 0.0 {
            return vec![amount as f64 / dots.len() as f64; dots.len()];
        }

        weights
            .iter()
            .map(|weight| amount as f64 * weight / total)
            .collect()
    }
}

fn solve_linear(mut matrix: Vec<Vec<f64>>, mut rhs: Vec<f64>) -> Vec<f64> {
    let size = rhs.len();

    for col in 0..size {
        let pivot = (col..size)
            .max_by(|&left_row, &right_row| {
                matrix[left_row][col]
                    .abs()
                    .total_cmp(&matrix[right_row][col].abs())
            })
            .unwrap();

        matrix.swap(col, pivot);
        rhs.swap(col, pivot);
        let pivot = matrix[col][col];

        if pivot == 0.0 {
            continue;
        }

        for row in col + 1..size {
            let factor = matrix[row][col] / pivot;

            if factor == 0.0 {
                continue;
            }

            for column in col..size {
                matrix[row][column] -= factor * matrix[col][column];
            }

            rhs[row] -= factor * rhs[col];
        }
    }

    let mut solution = vec![0.0; size];

    for row in (0..size).rev() {
        let rest: f64 = (row + 1..size)
            .map(|column| matrix[row][column] * solution[column])
            .sum();

        solution[row] = if matrix[row][row] == 0.0 {
            0.0
        } else {
            (rhs[row] - rest) / matrix[row][row]
        };
    }
    solution
}
