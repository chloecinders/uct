use std::fmt::Write as _;

use super::*;

impl Tracker {
    pub fn effect_result(&mut self, time: i64, actor: u32, payload: &[u8], out: &mut Lines) {
        let sequence = u32_at(payload, 4);
        let hp = u32_at(payload, 12);
        let max_hp = u32_at(payload, 16);
        let mp = u16_at(payload, 20) as u32;
        let unknown3 = u16_at(payload, 22) as u32;
        let shield = u8_at(payload, 24);
        let effect_count = u8_at(payload, 25);
        let unknown6 = u16_at(payload, 26) as u32;
        let count = effect_count.min(4) as usize;
        let mut data = [0u32; 20];

        data[0] = unknown3;
        data[2] = unknown6;
        data[3] = effect_count as u32;

        struct Entry {
            index: u8,
            id: u16,
            extra: u16,
            duration: f32,
            source: u32,
        }

        let mut entries = Vec::new();

        for entry_number in 0..count {
            let offset = 28 + entry_number * 16;
            let index = u8_at(payload, offset);
            let unknown1 = u8_at(payload, offset + 1) as u32;
            let id = u16_at(payload, offset + 2);
            let unknown2 = u16_at(payload, offset + 4);
            let unknown3e = u16_at(payload, offset + 6) as u32;
            let duration = f32_at(payload, offset + 8);
            let source = u32_at(payload, offset + 12);

            data[4 + entry_number * 4] = id as u32 + (unknown1 << 16) + ((index as u32) << 24);
            data[4 + entry_number * 4 + 1] = unknown2 as u32 + (unknown3e << 16);
            data[4 + entry_number * 4 + 2] = duration.to_bits();
            data[4 + entry_number * 4 + 3] = source;

            entries.push(Entry {
                index,
                id,
                extra: unknown2,
                duration,
                source,
            });
        }

        let combatant = self.combatants.by_id(actor);
        let pos = props_of(combatant);
        let props = Props {
            hp: Some(hp),
            max_hp: Some(max_hp),
            mp: Some(mp),
            max_mp: Some(10000),
            shield: Some(shield),
            ..pos
        };

        let buff_slots = combatant.map_or(30, |combatant| combatant.buffs.len());

        let mut text = format!(
            "{}|{}|{sequence:08X}|{}",
            hex(actor, 4),
            combatant
                .and_then(|combatant| combatant.name.as_deref())
                .unwrap_or(""),
            props_text(&props)
        );

        for chunk in data.chunks_exact(4) {
            if chunk.iter().any(|&value| value != 0) {
                for &value in chunk {
                    text.push('|');
                    text += &simple_uint(value);
                }
            }
        }

        out.push(LineKind::EffectResult, time, text);

        for entry in entries {
            if entry.id == 0 {
                continue;
            }

            if entry.index as usize >= buff_slots {
                continue;
            }

            self.combatants.add_update_buff(
                entry.source,
                actor,
                entry.id,
                entry.extra,
                entry.duration.abs(),
                time,
                entry.index as usize,
                false,
                &self.names,
                out,
            );
        }
    }

    pub fn effect_result_basic(&mut self, time: i64, actor: u32, payload: &[u8], out: &mut Lines) {
        let sequence = u32_at(payload, 4);
        let hp = u32_at(payload, 12);
        let combatant = self.combatants.by_id(actor);
        let props = Props {
            hp: Some(hp),
            max_hp: None,
            mp: None,
            max_mp: None,
            shield: None,
            ..props_of(combatant)
        };

        out.push(
            LineKind::EffectResult,
            time,
            format!(
                "{}|{}|{sequence:08X}|{}",
                hex(actor, 4),
                combatant
                    .and_then(|combatant| combatant.name.as_deref())
                    .unwrap_or(""),
                props_text(&props)
            ),
        );
    }

    pub fn waymark(
        &mut self,
        time: i64,
        actor: u32,
        mark: u8,
        status: u8,
        pos: [i32; 3],
        out: &mut Lines,
    ) {
        let mark = mark as usize;

        if mark >= self.waymarks.len() || status > 1 {
            return;
        }

        let name = if actor == 0 || actor == 0xE0000000 {
            None
        } else {
            self.name(actor)
        };

        let [x, y, z] = pos.map(|value| net_fixed(value as f32 / 1000.0, 2));
        let old = std::mem::replace(&mut self.waymarks[mark], status == 1);

        for action in [old.then_some("Delete"), (status == 1).then_some("Add")]
            .into_iter()
            .flatten()
        {
            out.push(
                LineKind::WaymarkMarker,
                time,
                format!(
                    "{action}|{mark}|{}|{}|{x}|{y}|{z}",
                    hex(actor, 4),
                    name.as_deref().unwrap_or("")
                ),
            );
        }
    }

    pub fn player_stats(&mut self, actor: u32, payload: &[u8]) {
        if payload.len() >= 26 * 4 {
            self.held_stats = Some((actor, payload.to_vec()));
        }
    }

    pub fn write_held_stats(&mut self, time: i64, from: usize, lines: &mut Lines) {
        if !self.combatants.has_player() || self.content_id == 0 {
            return;
        }

        let Some((actor, stats)) = self.held_stats.take() else {
            return;
        };

        let stat = |index: usize| u32_at(&stats, index * 4);
        let job = self
            .combatants
            .by_id(actor)
            .map_or(0, |combatant| combatant.job);

        let mut text = job.to_string();

        for index in [0, 1, 2, 3, 4, 5, 13, 15, 18, 19, 20, 22, 23, 24, 12] {
            let _ = write!(text, "|{}", stat(index));
        }

        let _ = write!(text, "|{:X}", self.content_id);

        if text != self.last_stats {
            self.last_stats.clone_from(&text);

            let at = lines.0[from..]
                .iter()
                .position(|(kind, _, _)| *kind == LineKind::PartyList)
                .map_or(lines.0.len(), |index| from + index);

            lines.0.insert(at, (LineKind::PlayerStats, time, text));
        }
    }

    pub fn update_hp(&mut self, time: i64, actor: u32, payload: &[u8], out: &mut Lines) {
        let hp = u32_at(payload, 0);
        let mp = u16_at(payload, 4) as u32;
        let combatant = self.combatants.by_id(actor);

        let props = Props {
            hp: Some(hp),
            max_hp: combatant.map(|combatant| combatant.max_hp),
            mp: Some(mp),
            max_mp: combatant.map(|combatant| combatant.max_mp),
            shield: None,
            ..props_of(combatant)
        };

        out.push(
            LineKind::UpdateHp,
            time,
            format!(
                "{}|{}|{}",
                hex(actor, 2),
                combatant
                    .and_then(|combatant| combatant.name.as_deref())
                    .unwrap_or(""),
                props_text(&props)
            ),
        );
    }

    pub fn action_effect(&mut self, record: &[u8], out: &mut Lines) {
        let mut reader = Reader::new(record);
        let time = reader.u64() as i64;
        let opcode = reader.u16();
        let actor = reader.u32();
        let header = reader.bytes(0x28).to_vec();
        let count = reader.u8() as usize;
        let effects = reader.bytes(count * 64).to_vec();
        let targets = reader.bytes(count * 8).to_vec();
        let effect_pos =
            (reader.remaining() >= 12).then(|| [reader.f32(), reader.f32(), reader.f32()]);

        let action_id = u32_at(&header, 8);
        let sequence = u32_at(&header, 12);
        let lock_time = f32_at(&header, 16);
        let rotation = u16_at(&header, 26);
        let animation_id = u16_at(&header, 28) as u32;
        let display_type = u8_at(&header, 31);
        let effect_count = u8_at(&header, 33) as usize;

        let max_targets = opcodes::ability_max_targets(opcode).unwrap_or(match effect_count {
            0..=1 => 1,
            2..=8 => 8,
            9..=16 => 16,
            17..=24 => 24,
            _ => 32,
        }) as usize;

        let skill = match display_type {
            13 => 0xD000000 + action_id,
            2 => 0x2000000 + action_id,
            _ => animation_id,
        };

        let skill_name = self.names.action(skill);
        let count = effect_count.min(max_targets).min(count);

        let source = self.combatants.by_id(actor);
        let source_name = source.and_then(|combatant| combatant.name.clone());
        let source_props = props_of(source);
        let owner = source
            .filter(|combatant| combatant.owner != 0)
            .and_then(|combatant| self.combatants.by_id(combatant.owner));

        let owner_id = owner.map_or(0, |owner| owner.id);
        let owner_name = owner.and_then(|owner| owner.name.clone());

        let hits: Vec<(usize, u32, [u64; 8])> = if count == 0 {
            vec![(0, 0xE0000000, [0; 8])]
        } else {
            (0..count)
                .map(|index| (index, u64_at(&targets, index * 8) as u32))
                .filter(|&(_, target)| target != 0)
                .map(|(index, target)| {
                    let effects = std::array::from_fn(|effect_index| {
                        u64_at(&effects, index * 64 + effect_index * 8)
                    });
                    (index, target, effects)
                })
                .collect()
        };

        let line_kind = if count == 0 || max_targets == 1 {
            LineKind::ActionEffect
        } else {
            LineKind::AoeActionEffect
        };

        let total = if count == 0 { 0 } else { hits.len() };

        for &(index, target, effects) in &hits {
            let target_combatant = self.combatants.by_id(target);
            let mut text = format!(
                "{}|{}|{}|{skill_name}|{}|{}|",
                hex(actor, 2),
                source_name.as_deref().unwrap_or(""),
                hex(skill, 2),
                hex(target, 2),
                target_combatant
                    .and_then(|combatant| combatant.name.as_deref())
                    .unwrap_or("")
            );

            for effect in effects {
                let _ = write!(text, "{:X}|{:X}|", effect & 0xFFFF_FFFF, effect >> 32);
            }

            let _ = write!(
                text,
                "{}|{}|{sequence:08X}|{index}|{total}|{}|{}|{}|{}|{}|{}|{}",
                props_text(&props_of(target_combatant)),
                props_text(&source_props),
                hex(owner_id, 2),
                owner_name.as_deref().unwrap_or(""),
                hex(display_type, 2),
                hex(action_id, 2),
                hex(animation_id, 2),
                net_fixed(lock_time, 3),
                hex(rotation, 4)
            );

            out.push(line_kind, time, text);
        }

        if let Some([x, up, z]) = effect_pos.filter(|position| {
            position.iter().all(|value| value.is_finite()) && *position != [0.; 3]
        }) {
            let heading = rotation as f32 / 65535. * std::f32::consts::TAU - std::f32::consts::PI;

            out.push(
                LineKind::EffectPosition,
                time,
                format!(
                    "{}|{}|{sequence:08X}|1|{}|{}|{}|{}",
                    hex(actor, 4),
                    hex(skill, 4),
                    net_fixed(x, 3),
                    net_fixed(z, 3),
                    net_fixed(up, 3),
                    net_fixed(heading, 3)
                ),
            );
        }

        if skill == 3560 && count != 0 {
            for &(_, target, _) in &hits {
                self.combatants.mark_refresh(target, &[1201, 1200]);
            }
        }
    }
}
