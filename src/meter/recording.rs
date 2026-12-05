use super::*;

impl Meter {
    pub fn vitals_report(
        &mut self,
        now: i64,
        target: u32,
        hp: u32,
        max_hp: Option<u32>,
        shield: Option<u8>,
        sequence: Option<u32>,
    ) {
        let mut credits: Vec<(u32, u64)> = Vec::new();
        {
            let vitals = self.vitals.entry(target).or_default();

            if let Some(max) = max_hp.filter(|&max_value| max_value > 0) {
                vitals.max_hp = max;
            }

            let max = vitals.max_hp.max(hp);

            let (mine, rest): (Vec<_>, Vec<_>) = std::mem::take(&mut vitals.pending)
                .into_iter()
                .partition(|pending| Some(pending.sequence) == sequence);
            let (stale, keep): (Vec<_>, Vec<_>) = rest
                .into_iter()
                .partition(|pending| now - pending.time_ms > 2000);

            vitals.pending = keep;

            for pending in stale {
                let effective = landed(pending.amount, vitals.hp, vitals.max_hp);
                credits.push((pending.source, effective));
            }

            if !mine.is_empty() {
                let total: u64 = mine.iter().map(|pending| pending.amount).sum();
                let effective_total = if hp < max {
                    total
                } else {
                    let missing = max.saturating_sub(vitals.hp.unwrap_or(max)) as u64;
                    total.min(missing)
                };

                for pending in mine {
                    let share = (pending.amount as u128 * effective_total as u128
                        / total.max(1) as u128) as u64;
                    credits.push((pending.source, share));
                }
            }

            if let (Some(pct), true) = (shield, max > 0) {
                let now_hp = pct as u64 * max as u64 / 100;

                if now_hp > vitals.shield_hp {
                    let added = now_hp - vitals.shield_hp;
                    let source = sequence
                        .and_then(|sequence| {
                            vitals.hits.iter().rev().find(|(seq, _)| *seq == sequence)
                        })
                        .or(vitals.hits.back())
                        .map_or(0, |(_, source)| *source);

                    vitals.shields.push_back((source, added));
                } else if now_hp < vitals.shield_hp {
                    let gone = vitals.shield_hp - now_hp;
                    let mut absorbed = gone.min(vitals.damage_since_report);
                    let mut expired = gone - absorbed;

                    while absorbed > 0 {
                        let Some(front) = vitals.shields.front_mut() else {
                            break;
                        };

                        let used = front.1.min(absorbed);
                        credits.push((front.0, used));
                        front.1 -= used;
                        absorbed -= used;

                        if front.1 == 0 {
                            vitals.shields.pop_front();
                        }
                    }
                    while expired > 0 {
                        let Some(front) = vitals.shields.front_mut() else {
                            break;
                        };

                        let used = front.1.min(expired);
                        front.1 -= used;
                        expired -= used;

                        if front.1 == 0 {
                            vitals.shields.pop_front();
                        }
                    }
                }

                if now_hp == 0 {
                    vitals.shields.clear();
                }

                vitals.shield_hp = now_hp;
                vitals.damage_since_report = 0;
            }

            vitals.hp = Some(hp);
        }

        for (source, amount) in credits {
            self.credit_effective(source, amount);
        }
    }

    pub fn replay(&self, enc: Encounter) -> Replay {
        let mut party: Vec<u32> = enc
            .damage
            .keys()
            .chain(enc.healing.keys())
            .chain(enc.effective.keys())
            .chain(enc.deaths.iter().map(|(_, id, _)| id))
            .copied()
            .collect();

        party.sort_unstable();
        party.dedup();
        let mut enemies: Vec<u32> = enc.enemies.iter().copied().collect();
        enemies.sort_unstable();

        let mut rec = enc.positions;

        let name_of = |id: u32| {
            self.combatants
                .get(&id)
                .map(|combatant| combatant.name.clone())
                .unwrap_or_else(|| format!("{id:08X}"))
        };

        let mut actors = Vec::new();

        for (side, ids) in [(Side::Party, &party), (Side::Enemy, &enemies)] {
            for &id in ids {
                let samples = rec.paths.remove(&id).map(Track::finish).unwrap_or_default();

                if samples.is_empty() {
                    continue;
                }

                actors.push((
                    id,
                    positions::Actor {
                        name: name_of(id),
                        job: self
                            .combatants
                            .get(&id)
                            .map_or(0, |combatant| combatant.job),
                        radius: match side {
                            Side::Party => 0.,
                            Side::Enemy => self
                                .combatants
                                .get(&id)
                                .and_then(|combatant| aoe::hitbox(combatant.bnpc_base))
                                .unwrap_or(0.),
                        },
                        side,
                        is_you: id == self.primary,
                        samples,
                        dead: rec
                            .deaths
                            .iter()
                            .filter(|death| death.0 == id)
                            .map(|death| (death.1, death.2))
                            .collect(),
                        hits: rec
                            .hits
                            .iter()
                            .filter(|hit| hit.1 == id)
                            .map(|hit| hit.0)
                            .collect(),
                        signs: rec
                            .signs
                            .iter()
                            .filter(|sample| sample.0 == id)
                            .map(|sample| (sample.1, sample.2, sample.3))
                            .collect(),
                        statuses: rec
                            .statuses
                            .iter()
                            .filter(|status| status.0 == id)
                            .map(|status| (status.1, status.2, status.3))
                            .collect(),
                    },
                ));
            }
        }

        actors.sort_by_key(|(_, actor)| {
            let role = match (actor.side, job_role(actor.job)) {
                (Side::Enemy, _) => 3,
                (_, Role::Tank) => 0,
                (_, Role::Healer) => 1,
                (_, Role::Dps) => 2,
            };
            (role, actor.name.clone())
        });

        let (ids, actors): (Vec<u32>, Vec<positions::Actor>) = actors.into_iter().unzip();
        let index_of = |id: u32| ids.iter().position(|&known_id| known_id == id);

        let mut aoes: Vec<positions::Aoe> = Vec::new();
        let mut cast_of: Vec<(u32, u32)> = Vec::new();

        for cast in &rec.casts {
            let target = index_of(cast.target).filter(|_| cast.target != cast.caster);
            let origin = match target {
                Some(_) => cast.source_position,
                None => cast.cast_position.or(cast.source_position),
            };

            let (Some(shape), Some((x, y, heading))) = (aoe::shape(cast.action), origin) else {
                continue;
            };

            if shape.is_raidwide() {
                continue;
            }

            aoes.push(positions::Aoe {
                start_ms: cast.start_ms,
                end_ms: cast.end_ms,
                shape,
                x,
                y,
                heading,
                target,
            });
            cast_of.push((cast.caster, cast.action));
        }

        let mut landed_cast = vec![false; aoes.len()];

        for landed in &rec.hit_abilities {
            let shape = aoe::shape(landed.action);
            let centered = matches!(
                shape,
                Some(aoe::Shape::Circle { .. } | aoe::Shape::Donut { .. })
            );

            let origin = match (landed.cast_position, landed.source_position) {
                (Some((x, y)), at) if centered => {
                    Some((x, y, at.map_or(0., |position| position.2)))
                }
                (_, at) => at,
            };

            let (Some(shape), Some((x, y, heading))) = (shape, origin) else {
                continue;
            };

            if shape.is_raidwide() {
                continue;
            }

            let cast = (0..cast_of.len()).find(|&index| {
                !landed_cast[index]
                    && cast_of[index] == (landed.caster, landed.action)
                    && landed.ms >= aoes[index].end_ms - 500
                    && landed.ms <= aoes[index].end_ms + 3000
            });

            match cast {
                Some(index) => {
                    landed_cast[index] = true;
                    aoes[index].end_ms = landed.ms;
                }
                None => aoes.push(positions::Aoe {
                    start_ms: landed.ms,
                    end_ms: landed.ms,
                    shape,
                    x,
                    y,
                    heading,
                    target: index_of(landed.target).filter(|_| {
                        landed.target != landed.caster
                            && !(centered && landed.cast_position.is_some())
                    }),
                }),
            }
        }

        aoes.sort_by_key(|aoe| aoe.start_ms);

        let enemy_names: HashSet<String> = actors
            .iter()
            .filter(|aoe| aoe.side == Side::Enemy)
            .map(|aoe| aoe.name.clone())
            .collect();

        let named = |ability: &str| {
            !ability.is_empty() && ability != "attack" && !ability.starts_with("unknown_")
        };

        let mut actions: Vec<positions::Action> = Vec::new();

        for cast in &rec.casts {
            let caster = name_of(cast.caster);

            if enemy_names.contains(&caster) && named(&cast.ability) {
                actions.push(positions::Action {
                    ms: cast.start_ms,
                    cast_ms: cast.end_ms - cast.start_ms,
                    caster,
                    ability: cast.ability.clone(),
                });
            }
        }

        for landed in &rec.hit_abilities {
            let caster = name_of(landed.caster);
            let from_cast = rec.casts.iter().any(|cast| {
                (cast.caster, cast.action) == (landed.caster, landed.action)
                    && landed.ms >= cast.start_ms
                    && landed.ms <= cast.end_ms + 3000
            });

            if !from_cast && enemy_names.contains(&caster) && named(&landed.ability) {
                actions.push(positions::Action {
                    ms: landed.ms,
                    cast_ms: 0,
                    caster,
                    ability: landed.ability.clone(),
                });
            }
        }

        actions.sort_by_key(|action| action.ms);
        let mut shown: Vec<positions::Action> = Vec::new();

        for action in actions {
            let repeat = shown
                .iter()
                .rev()
                .take_while(|previous| action.ms - previous.ms <= 1000)
                .any(|previous| previous.ability == action.ability);

            if !repeat {
                shown.push(action);
            }
        }

        let casts = rec
            .casts
            .into_iter()
            .filter_map(|cast| {
                let caster = name_of(cast.caster);
                (enemy_names.contains(&caster) && !cast.ability.is_empty()).then_some(
                    positions::Cast {
                        start_ms: cast.start_ms,
                        end_ms: cast.end_ms,
                        caster,
                        ability: cast.ability,
                    },
                )
            })
            .collect();

        Replay {
            duration_ms: (enc.last_ms - enc.start_ms) as i32,
            actors,
            casts,
            aoes,
            actions: shown,
        }
    }

    pub fn position_of(&self, id: u32) -> Option<(f32, f32, f32)> {
        self.last_position
            .get(&id)
            .map(|&(_, x, y, heading)| (x, y, heading))
    }

    pub fn attribute(&self, source: u32) -> Option<u32> {
        if is_player(source) {
            return Some(source);
        }

        let owner = self.combatants.get(&source)?.owner;
        is_player(owner).then_some(owner)
    }

    pub fn damage(&self, enc: &Encounter) -> HashMap<u32, u64> {
        let mut dot: HashMap<u32, f64> = HashMap::new();

        for (amount, on) in &enc.dot_ticks {
            let keys: Vec<usize> = on.iter().map(|&(key, _)| key).collect();
            for ((_, player), share) in on.iter().zip(self.dot_fit.shares(&keys, *amount)) {
                if let Some(player) = player {
                    *dot.entry(*player).or_default() += share;
                }
            }
        }

        let mut damage = enc.damage.clone();

        for (player, amount) in dot {
            *damage.entry(player).or_default() += amount.round() as u64;
        }

        damage
    }
}
