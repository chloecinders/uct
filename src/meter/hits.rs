use super::*;

impl Meter {
    pub fn on_damage(
        &mut self,
        now: i64,
        source: u32,
        source_name: &str,
        ability: &str,
        target: u32,
        amount: u64,
        kind: Option<DamageType>,
    ) {
        if is_player(target) {
            let source_name = if source == target { "" } else { source_name };

            self.last_hit.insert(
                target,
                Hit {
                    ability: ability.to_string(),
                    source: source_name.to_string(),
                    amount,
                },
            );

            self.vitals.entry(target).or_default().damage_since_report += amount;

            if let Some(kind) = kind {
                self.credit_mitigation(target, amount, kind);
            }

            return;
        }

        let dots = match self.dots.get(&target) {
            Some(dot_name) if ability == "DoT" => dot_name.clone(),
            _ => Vec::new(),
        };

        let direct = if dots.is_empty() {
            self.attribute(source)
        } else {
            self.dot_fit.add(now, &dots, amount);
            None
        };

        let dot_players: Vec<Option<u32>> = dots
            .iter()
            .map(|&key| self.attribute(self.dot_fit.source(key)))
            .collect();

        if direct.is_none() && dot_players.iter().all(Option::is_none) {
            return;
        }

        if is_player(source) && !self.combatants.contains_key(&source) {
            self.combatants.insert(
                source,
                Combatant {
                    name: source_name.to_string(),
                    job: 0,
                    owner: 0,
                    bnpc_base: 0,
                },
            );
        }

        if self.encounter.is_none() {
            let mut recorder = Recorder::default();

            for (&sign, &target) in &self.signs {
                recorder.sign(target, sign, 0);
            }

            for (&id, &(time, x, y, heading)) in &self.last_position {
                if now - time <= 60000 {
                    recorder.paths.entry(id).or_default().push(Sample {
                        ms: 0,
                        x,
                        y,
                        heading,
                    });
                }
            }

            self.encounter = Some(Encounter {
                start_ms: now,
                last_ms: now,
                started: self.line_time.clone(),
                zone: self.zone.clone(),
                cleared: false,
                enemies: HashSet::new(),
                enemy_hits: HashMap::new(),
                foes: HashMap::new(),
                retired: Vec::new(),
                damage: HashMap::new(),
                healing: HashMap::new(),
                effective: HashMap::new(),
                mitigated: HashMap::new(),
                deaths: Vec::new(),
                casts: self
                    .prepull
                    .drain(..)
                    .filter(|(time, ..)| now - time <= 20000)
                    .collect(),
                positions: recorder,
                duty: self.in_duty,
                gcds: Vec::new(),
                haste: Vec::new(),
                hits: Vec::new(),
                dot_ticks: Vec::new(),
                dot_spans: Vec::new(),
            });
        }

        let enc = self.encounter.as_mut().unwrap();
        enc.last_ms = enc.last_ms.max(now);

        if ability != "DoT" {
            enc.hits.push(now - enc.start_ms);
        }

        enc.enemies.insert(target);
        let at = now - enc.start_ms;
        let span = enc.enemy_hits.entry(target).or_insert((at, at));
        span.1 = span.1.max(at);

        let foe = enc.foes.entry(target).or_insert_with(|| {
            let vitals = self.vitals.get(&target);
            let max_hp = vitals.map_or(0, |vitals| vitals.max_hp);

            Foe {
                name: self
                    .combatants
                    .get(&target)
                    .map(|combatant| combatant.name.clone())
                    .unwrap_or_default(),
                first_ms: at,
                last_ms: at,
                damage: 0,
                hp: vitals.and_then(|vitals| vitals.hp).unwrap_or(max_hp),
                max_hp,
            }
        });

        foe.last_ms = at;
        foe.damage += amount;

        if let Some(player) = direct {
            *enc.damage.entry(player).or_default() += amount;
        }

        if !dots.is_empty() {
            for &player in dot_players.iter().flatten() {
                enc.damage.entry(player).or_default();
            }

            enc.dot_ticks
                .push((amount, dots.into_iter().zip(dot_players).collect()));
        }
    }

    pub fn on_heal(
        &mut self,
        now: i64,
        source: u32,
        target: u32,
        amount: u64,
        sequence: Option<u32>,
    ) {
        if !is_player(target) {
            return;
        }

        if self.encounter.is_some() {
            if let Some(player) = self.attribute(source) {
                *self
                    .encounter
                    .as_mut()
                    .unwrap()
                    .healing
                    .entry(player)
                    .or_default() += amount;
            }
        }

        match sequence {
            Some(sequence) => self
                .vitals
                .entry(target)
                .or_default()
                .pending
                .push(PendingHeal {
                    time_ms: now,
                    sequence,
                    source,
                    amount,
                }),
            None => {
                let vitals = self.vitals.entry(target).or_default();
                let effective = landed(amount, vitals.hp, vitals.max_hp);

                if let Some(hp) = vitals.hp.as_mut() {
                    *hp = hp
                        .saturating_add(effective as u32)
                        .min(vitals.max_hp.max(*hp));
                }

                self.credit_effective(source, effective);
            }
        }
    }

    pub fn on_ability_hit(
        &mut self,
        now: i64,
        source: u32,
        action: u32,
        ability: &str,
        target: u32,
        sequence: u32,
    ) {
        if self.attribute(source).is_none() && self.encounter.is_some() {
            let at = self.position_of(source);
            let enc = self.encounter.as_mut().unwrap();
            let ms = (now - enc.start_ms) as i32;
            let rec = &mut enc.positions;

            if is_player(target) {
                rec.hits.push((ms, target));
            }

            if rec.last_hit_ability != (source, sequence) {
                rec.last_hit_ability = (source, sequence);
                rec.hit_abilities.push(HitAbilities {
                    ms,
                    caster: source,
                    action,
                    ability: ability.to_string(),
                    target,
                    source_position: at,
                    cast_position: None,
                });
            }
        }

        if is_player(source) && self.last_gcd.get(&source) != Some(&sequence) {
            if aoe::gcd(action).is_some() {
                self.last_gcd.insert(source, sequence);

                let (start, cast_ms) = match self.casting.remove(&source) {
                    Some((start, cast_action, cast_ms))
                        if cast_action == action && now - start < 30000 =>
                    {
                        (start, cast_ms)
                    }
                    _ => (now, 0),
                };

                if let Some(enc) = self.encounter.as_mut() {
                    enc.gcds.push((
                        source,
                        abc::Use {
                            start: start - enc.start_ms,
                            action,
                            cast_ms,
                        },
                    ));
                }
            }
        }
        if (cooldowns::lookup(ability).is_some() || held::tracked(action))
            && self.last_cast != (source, sequence)
        {
            self.last_cast = (source, sequence);

            if let Some(player) = self.attribute(source) {
                let cast = (now, player, ability.to_string(), action);

                match self.encounter.as_mut() {
                    Some(enc) => enc.casts.push(cast),
                    None => {
                        while self
                            .prepull
                            .front()
                            .is_some_and(|(time, ..)| now - time > 20000)
                        {
                            self.prepull.pop_front();
                        }

                        self.prepull.push_back(cast);
                    }
                }
            }
        }

        let vitals = self.vitals.entry(target).or_default();

        if vitals.hits.len() == 16 {
            vitals.hits.pop_front();
        }

        vitals.hits.push_back((sequence, source));
    }
}
