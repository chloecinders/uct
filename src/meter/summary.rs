use super::*;

impl Meter {
    pub fn snapshot(&self) -> Snapshot {
        let mut snap = match &self.encounter {
            Some(enc) => {
                let end = if self.engaged(enc) {
                    self.latest_ms.max(enc.last_ms)
                } else {
                    enc.last_ms
                };

                self.summary(enc, end)
            }
            None => self.last.clone().unwrap_or_default(),
        };

        if snap.zone.is_empty() {
            snap.zone = self.zone.clone();
        }

        snap.status = self.status.clone();
        snap
    }

    pub fn summary(&self, enc: &Encounter, end_ms: i64) -> Snapshot {
        let mut snap = Snapshot {
            zone: enc.zone.clone(),
            started: enc.started.clone(),
            start_ms: enc.start_ms,
            cleared: enc.cleared,
            duty: enc.duty,
            active: true,
            ..Default::default()
        };

        let duration_ms = (end_ms - enc.start_ms).max(1000);
        let secs = duration_ms as f64 / 1000.0;
        snap.duration_secs = (duration_ms / 1000) as u64;
        snap.boss = final_boss(enc);

        let name_job = |id: u32| {
            let combatant = self.combatants.get(&id);
            (
                combatant
                    .map(|combatant| combatant.name.clone())
                    .unwrap_or_else(|| format!("{id:08X}")),
                combatant.map(|combatant| combatant.job).unwrap_or(0),
            )
        };

        let damage = self.damage(enc);
        snap.incomplete = partial_pull(enc, &damage);
        snap.rows = damage
            .into_iter()
            .map(|(id, damage)| {
                let (name, job) = name_job(id);
                Row {
                    name,
                    job,
                    damage,
                    dps: damage as f64 / secs,
                    is_you: id == self.primary,
                }
            })
            .collect();

        snap.rows
            .sort_by(|left, right| right.damage.cmp(&left.damage));

        snap.total_dps = snap.rows.iter().map(|row| row.dps).sum();

        let mut healers: Vec<u32> = enc
            .effective
            .keys()
            .chain(enc.healing.keys())
            .copied()
            .collect();

        healers.sort_unstable();
        healers.dedup();

        snap.heal_rows = healers
            .into_iter()
            .map(|id| {
                let (name, job) = name_job(id);
                let effective = enc.effective.get(&id).copied().unwrap_or(0);
                HealRow {
                    name,
                    job,
                    effective,
                    ehps: effective as f64 / secs,
                    raw: enc.healing.get(&id).copied().unwrap_or(0),
                    mitigated: enc.mitigated.get(&id).copied().unwrap_or(0),
                    is_you: id == self.primary,
                }
            })
            .filter(|row| {
                matches!(job_role(row.job), Role::Healer) && (row.effective > 0 || row.raw > 0)
            })
            .collect();

        snap.heal_rows
            .sort_by(|left, right| right.effective.cmp(&left.effective));

        snap.total_ehps = snap.heal_rows.iter().map(|row| row.ehps).sum();

        let secs_in = |time: i64| (time - enc.start_ms).div_euclid(1000);

        snap.deaths = enc
            .deaths
            .iter()
            .map(|(time, id, hit)| {
                let (name, job) = name_job(*id);
                DeathRow {
                    secs: secs_in(*time),
                    name,
                    job,
                    is_you: *id == self.primary,
                    ability: hit
                        .as_ref()
                        .map(|hit| hit.ability.clone())
                        .unwrap_or_default(),
                    source: hit
                        .as_ref()
                        .map(|hit| hit.source.clone())
                        .unwrap_or_default(),
                    amount: hit.as_ref().map_or(0, |hit| hit.amount),
                }
            })
            .collect();

        let end = end_ms - enc.start_ms;
        let threat = abc::threat(&enc.hits, end);

        let dead_of = |id: u32| -> Vec<abc::Span> {
            enc.positions
                .deaths
                .iter()
                .filter(|death| death.0 == id)
                .map(|&(_, died, raised)| {
                    (
                        died as i64,
                        raised.map_or(end, |raised_at| raised_at as i64),
                    )
                })
                .collect()
        };

        snap.abc = enc
            .damage
            .keys()
            .filter(|&&id| is_player(id))
            .filter_map(|&id| {
                let dead = dead_of(id);
                let (name, job) = name_job(id);
                let uses: Vec<abc::Use> = enc
                    .gcds
                    .iter()
                    .filter(|gcd| gcd.0 == id)
                    .map(|gcd| gcd.1)
                    .collect();

                let haste: Vec<(i64, i64, u32)> = enc
                    .haste
                    .iter()
                    .filter(|heal| heal.0 == id)
                    .map(|heal| (heal.1, heal.2, heal.3))
                    .chain(
                        self.haste_on
                            .iter()
                            .filter(|((owner_id, _), _)| *owner_id == id)
                            .map(|(_, &(from, pct))| (from - enc.start_ms, end, pct)),
                    )
                    .collect();

                let stats = self
                    .stats
                    .filter(|(job_id, _)| id == self.primary && (*job_id == job || *job_id == 0))
                    .map(|(_, st)| st);

                let rolling = abc::rolling(&uses, &haste, job, stats)
                    .into_iter()
                    .map(|(from, to)| (from, to + 100))
                    .collect();

                let idle = abc::idle(&threat, dead, rolling);

                if idle.active_ms == 0 {
                    return None;
                }

                Some(AbcRow {
                    name,
                    job,
                    is_self: id == self.primary,
                    idle_secs: idle.idle_ms as f64 / 1000.,
                    uptime: 1. - idle.idle_ms as f64 / idle.active_ms as f64,
                    longest_secs: idle.longest_ms as f64 / 1000.,
                })
            })
            .collect();
        snap.abc
            .sort_by(|left, right| right.idle_secs.total_cmp(&left.idle_secs));

        let graced = abc::intersect(
            &threat,
            &abc::merge(
                enc.enemy_hits
                    .values()
                    .map(|&(first, last)| (first + 10000, (last + 2500).min(end)))
                    .filter(|(from, to)| from < to)
                    .collect(),
            ),
        );

        let mut on: HashMap<usize, Vec<abc::Span>> = HashMap::new();
        let open = self
            .dot_on
            .iter()
            .map(|(&(_, key), &from)| (key, from, end_ms));

        for (key, from, to) in enc.dot_spans.iter().copied().chain(open) {
            on.entry(key)
                .or_default()
                .push((from - enc.start_ms, to - enc.start_ms));
        }

        snap.dots = on
            .into_iter()
            .filter_map(|(key, spans)| {
                let dot = self.dot_fit.name(key);
                let id = self.attribute(self.dot_fit.source(key))?;

                if !dots::maintained(dot) {
                    return None;
                }

                let active = abc::subtract(&graced, &abc::merge(dead_of(id)));
                let active_ms = abc::length(&active);

                if active_ms == 0 {
                    return None;
                }

                let off = abc::subtract(&active, &abc::merge(spans));
                let (name, job) = name_job(id);

                Some(DotRow {
                    name,
                    job,
                    is_self: id == self.primary,
                    dot: dot.to_string(),
                    uptime: 1. - abc::length(&off) as f64 / active_ms as f64,
                })
            })
            .collect();

        snap.dots
            .sort_by(|left, right| left.uptime.total_cmp(&right.uptime));

        let mut groups: Vec<((u32, u32), Vec<i64>, aoe::Recast, Vec<(String, u32)>)> = Vec::new();

        for (time, id, ability, action) in &enc.casts {
            let Some(recast) = aoe::recast(*action).filter(|_| held::tracked(*action)) else {
                continue;
            };

            let key = (*id, recast.group);
            let group_index = match groups.iter().position(|group| group.0 == key) {
                Some(index) => index,
                None => {
                    groups.push((key, Vec::new(), recast, Vec::new()));
                    groups.len() - 1
                }
            };

            let group = &mut groups[group_index];
            group.2.ms = group.2.ms.max(recast.ms);
            group.2.charges = group
                .2
                .charges
                .max(recast.charges)
                .max(cooldowns::trait_charges(ability));

            let at = time - enc.start_ms;

            if group.1.last().is_some_and(|&last| at - last < 500) {
                continue;
            }

            group.1.push(at);

            if cooldowns::on_cooldown(ability) {
                match group.3.iter_mut().find(|(entry, _)| entry == ability) {
                    Some(entry) => entry.1 += 1,
                    None => group.3.push((ability.clone(), 1)),
                }
            }
        }
        snap.held = groups
            .into_iter()
            .filter_map(|((id, _), uses, recast, names)| {
                let windows = held::windows(&threat, dead_of(id));

                if abc::length(&windows) == 0 {
                    return None;
                }

                let held_result = held::held(&uses, recast.ms, recast.charges, &windows, end);
                let ability = names.into_iter().max_by_key(|(_, count)| *count)?.0;
                let (name, job) = name_job(id);

                Some(HeldRow {
                    name,
                    job,
                    is_self: id == self.primary,
                    ability,
                    uses: uses.len() as u32,
                    held_secs: held_result.held_ms as f64 / 1000.,
                    missed: held_result.missed,
                })
            })
            .collect();

        snap.held
            .sort_by(|left, right| right.held_secs.total_cmp(&left.held_secs));

        let mut cooldowns: Vec<(u32, CooldownRow)> = Vec::new();
        for (time, id, ability, _) in &enc.casts {
            let Some(cooldown) = cooldowns::lookup(ability) else {
                continue;
            };

            let secs = secs_in(*time);

            let row = match cooldowns.iter().position(|(player_id, _)| player_id == id) {
                Some(index) => &mut cooldowns[index].1,
                None => {
                    let (name, job) = name_job(*id);

                    cooldowns.push((
                        *id,
                        CooldownRow {
                            name,
                            job,
                            is_self: *id == self.primary,
                            uses: Vec::new(),
                        },
                    ));

                    &mut cooldowns.last_mut().unwrap().1
                }
            };

            let repeat = row.uses.iter().any(|action_use| {
                action_use.ability == cooldown.name && secs - action_use.secs <= 5
            });

            if !repeat {
                row.uses.push(CooldownUse {
                    ability: cooldown.name.to_string(),
                    secs,
                });
            }
        }

        cooldowns.sort_by_key(|(_, row)| {
            let role = match job_role(row.job) {
                Role::Tank => 0,
                Role::Healer => 1,
                Role::Dps => 2,
            };
            (role, row.uses[0].secs)
        });

        let cooldowns: Vec<CooldownRow> = cooldowns.into_iter().map(|(_, row)| row).collect();
        snap.cooldowns = cooldowns;
        snap
    }
}
