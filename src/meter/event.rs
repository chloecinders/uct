use super::*;

impl Meter {
    pub fn event(&mut self, now: i64, event: Event) {
        match event {
            Event::ZoneChange { id, name } => {
                if self.zone_id == Some(id) {
                    return;
                }

                self.zone_id = Some(id);
                self.in_duty = false;
                self.close_dots(now, None);
                self.finish();
                self.last = None;
                self.zone = if name.is_empty() {
                    format!("Territory {id}")
                } else {
                    name.to_string()
                };

                self.vitals.clear();
                self.mitigations.clear();
                self.dots.clear();
                self.dot_on.clear();
                self.dot_fit = dots::Fit::default();
                self.last_hit.clear();
                self.last_position.clear();
                self.signs.clear();
                self.casting.clear();
                self.last_gcd.clear();
                self.haste_on.clear();
                self.prepull.clear();
            }
            Event::PrimaryPlayer { id } => self.primary = id,
            Event::PlayerStats {
                job,
                skill_speed,
                spell_speed,
            } => {
                self.stats = Some((
                    job,
                    abc::Stats {
                        skill_speed,
                        spell_speed,
                    },
                ))
            }
            Event::AddCombatant {
                id,
                name,
                job,
                owner,
                bnpc_base,
                hp,
                max_hp,
            } => {
                self.combatants.insert(
                    id,
                    Combatant {
                        name: name.to_string(),
                        job,
                        owner,
                        bnpc_base,
                    },
                );

                if let (Some(hp), Some(max_hp)) = (hp, max_hp) {
                    let vitals = self.vitals.entry(id).or_default();
                    vitals.hp.get_or_insert(hp);

                    if vitals.max_hp == 0 {
                        vitals.max_hp = max_hp;
                    }
                }
            }
            Event::Damage {
                source,
                source_name,
                ability,
                target,
                amount,
                kind,
            } => self.on_damage(now, source, source_name, ability, target, amount, kind),
            Event::Heal {
                source,
                target,
                amount,
                sequence,
            } => self.on_heal(now, source, target, amount, sequence),
            Event::Status {
                gained,
                id,
                name,
                source,
                target,
            } => {
                if let (Some(_), Some(enc)) = (Mark::of_status(id), self.encounter.as_mut()) {
                    let at = (now - enc.start_ms) as i32;
                    enc.positions.status(target, id, gained, at);
                }

                if is_player(target) {
                    if let Some(percent) = abc::status_haste(name) {
                        let key = (target, name.to_string());

                        if let Some((from, was)) = self.haste_on.remove(&key) {
                            if let Some(enc) = self.encounter.as_mut() {
                                let start = enc.start_ms;
                                enc.haste.push((target, from - start, now - start, was));
                            }
                        }

                        if gained {
                            self.haste_on.insert(key, (now, percent));
                        }
                    }
                }

                if !is_player(target) && dots::potency(name).is_some() {
                    let key = self.dot_fit.key(name, source).unwrap();
                    let list = self.dots.entry(target).or_default();
                    list.retain(|&entry| entry != key);

                    if gained {
                        list.push(key);
                        self.dot_on.entry((target, key)).or_insert(now);
                    } else if let Some(from) = self.dot_on.remove(&(target, key)) {
                        if let Some(enc) = self.encounter.as_mut() {
                            enc.dot_spans.push((key, from, now));
                        }
                    }

                    return;
                }

                if mitigation::lookup(name).is_none() {
                    return;
                }

                let list = self.mitigations.entry(target).or_default();
                list.retain(|(dot_name, dot_source)| !(dot_name == name && *dot_source == source));

                if gained {
                    list.push((name.to_string(), source));
                }
            }
            Event::Death {
                target,
                source_name,
            } => {
                self.vitals.entry(target).or_default().hp = Some(0);

                if let Some(foe) = self
                    .encounter
                    .as_mut()
                    .and_then(|enc| enc.foes.get_mut(&target))
                {
                    foe.hp = 0;
                }

                self.close_dots(now, Some(target));

                if let Some(enc) = self.encounter.as_mut() {
                    enc.positions.died(target, (now - enc.start_ms) as i32);
                }

                let hit = self.last_hit.remove(&target);

                if let (true, Some(enc)) = (is_player(target), self.encounter.as_mut()) {
                    let hit = hit.or_else(|| {
                        (!source_name.is_empty()).then(|| Hit {
                            ability: String::new(),
                            source: source_name.to_string(),
                            amount: 0,
                        })
                    });

                    enc.deaths.push((now, target, hit));
                }
            }
            Event::RemoveCombatant { id } => {
                self.vitals.remove(&id);
                self.mitigations.remove(&id);
                self.dots.remove(&id);
                self.close_dots(now, Some(id));
            }
            Event::Director { command } => match command {
                0x40000003 => {
                    if let Some(enc) = self.encounter.as_mut() {
                        enc.cleared = true;
                    }

                    self.finish();
                }
                0x40000001 | 0x4000000F | 0x40000010 => {
                    self.in_duty = true;
                    self.finish();
                }
                _ => {}
            },
            Event::AbilityHit {
                source,
                action,
                ability,
                target,
                sequence,
            } => self.on_ability_hit(now, source, action, ability, target, sequence),
            Event::Vitals {
                target,
                hp,
                max_hp,
                shield,
                sequence,
            } => {
                if let (true, Some(enc)) = (hp > 0, self.encounter.as_mut()) {
                    enc.positions.alive(target, (now - enc.start_ms) as i32);
                }
                if let Some(enc) = self.encounter.as_mut() {
                    let at = now - enc.start_ms;

                    if let Some(foe) = enc.foes.get_mut(&target) {
                        let max = max_hp.filter(|&max| max > 0).unwrap_or(foe.max_hp);
                        let reset = foe.max_hp > 0
                            && (max != foe.max_hp
                                || (foe.hp as u64 * 100 <= foe.max_hp as u64
                                    && hp as u64 * 2 > max as u64));

                        if reset {
                            let next = Foe {
                                name: foe.name.clone(),
                                first_ms: at,
                                last_ms: at,
                                damage: 0,
                                hp,
                                max_hp: max,
                            };

                            enc.retired.push(std::mem::replace(foe, next));
                        } else {
                            foe.hp = hp;
                            foe.max_hp = max;
                        }
                    }
                }
                self.vitals_report(now, target, hp, max_hp, shield, sequence)
            }
            Event::Position { id, x, y, heading } => {
                self.last_position.insert(id, (now, x, y, heading));

                if let Some(enc) = self.encounter.as_mut() {
                    enc.positions.paths.entry(id).or_default().push(Sample {
                        ms: (now - enc.start_ms) as i32,
                        x,
                        y,
                        heading,
                    });
                }
            }
            Event::Sign {
                added,
                sign,
                target,
            } => {
                let at = self
                    .encounter
                    .as_ref()
                    .map(|enc| (now - enc.start_ms) as i32);

                let clear = |meter: &mut Self, slot: u8, target_id: u32| {
                    if meter.signs.get(&slot) == Some(&target_id) {
                        meter.signs.remove(&slot);

                        if let (Some(enc), Some(at)) = (meter.encounter.as_mut(), at) {
                            enc.positions.unsign(target_id, slot, at);
                        }
                    }
                };

                if let Some(&old) = self.signs.get(&sign) {
                    clear(self, sign, old);
                }

                if !added {
                    return;
                }

                let held: Vec<u8> = self
                    .signs
                    .iter()
                    .filter(|&(_, &target_id)| target_id == target)
                    .map(|(&slot, _)| slot)
                    .collect();

                for slot in held {
                    clear(self, slot, target);
                }

                self.signs.insert(sign, target);

                if let (Some(enc), Some(at)) = (self.encounter.as_mut(), at) {
                    enc.positions.sign(target, sign, at);
                }
            }
            Event::Cast {
                source,
                action,
                ability,
                target,
                secs,
            } => {
                if is_player(source) {
                    if aoe::gcd(action).is_some() {
                        self.casting
                            .insert(source, (now, action, (secs * 1000.) as i64));
                    }
                }

                if self.attribute(source).is_none() && self.encounter.is_some() {
                    let at = self.position_of(source);
                    let enc = self.encounter.as_mut().unwrap();
                    let start_ms = (now - enc.start_ms) as i32;

                    enc.positions.casts.push(RecordedCast {
                        start_ms,
                        end_ms: start_ms + ((secs * 1000.) as i32).max(1000),
                        caster: source,
                        action,
                        ability: ability.to_string(),
                        target,
                        source_position: at,
                        cast_position: None,
                    });
                }
            }
            Event::EffectPosition {
                source,
                sequence,
                x,
                y,
            } => {
                if let Some(enc) = self.encounter.as_mut() {
                    let rec = &mut enc.positions;

                    if rec.last_hit_ability == (source, sequence) {
                        if let Some(landed) = rec.hit_abilities.last_mut() {
                            landed.cast_position = Some((x, y));
                        }
                    }
                }
            }
            Event::CastPosition {
                source,
                action,
                x,
                y,
                heading,
            } => {
                if x <= -900. || y <= -900. {
                    return;
                }

                if let Some(enc) = self.encounter.as_mut() {
                    if let Some(cast) = enc.positions.casts.last_mut() {
                        if cast.caster == source && cast.action == action {
                            cast.cast_position = Some((x, y, heading));
                        }
                    }
                }
            }
        }
    }

    fn close_dots(&mut self, now: i64, target: Option<u32>) {
        let closed: Vec<(u32, usize)> = self
            .dot_on
            .keys()
            .filter(|(target_id, _)| target.is_none_or(|id| id == *target_id))
            .copied()
            .collect();

        for key in closed {
            let from = self.dot_on.remove(&key).unwrap();

            if let Some(enc) = self.encounter.as_mut() {
                enc.dot_spans.push((key.1, from, now));
            }
        }
    }

    pub fn credit_mitigation(&mut self, target: u32, dealt: u64, kind: DamageType) {
        if self.encounter.is_none() {
            return;
        }

        let active: Vec<(u32, f64)> = self
            .mitigations
            .get(&target)
            .into_iter()
            .flatten()
            .filter_map(|(name, source)| Some((*source, mitigation::lookup(name)?.against(kind))))
            .collect();

        let fractions: Vec<f64> = active.iter().map(|(_, fraction)| *fraction).collect();

        for (index, amount) in mitigation::prevented(dealt, &fractions) {
            let source = active[index].0;

            if let Some(player) = self.attribute(source) {
                let enc = self.encounter.as_mut().unwrap();
                *enc.mitigated.entry(player).or_default() += amount;
            }

            self.credit_effective(source, amount);
        }
    }
}
