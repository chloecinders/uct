use super::*;

struct StatusEntry {
    id: u16,
    other: u16,
    duration: f32,
    source: u32,
}

fn status_entry(payload: &[u8], offset: usize, key: u8) -> StatusEntry {
    StatusEntry {
        id: u16_at(payload, offset).wrapping_sub(key as u16),
        other: u16_at(payload, offset + 2),
        duration: f32_at(payload, offset + 4),
        source: u32_at(payload, offset + 8),
    }
}

impl Tracker {
    pub fn status_effect_list(
        &mut self,
        time: i64,
        actor: u32,
        payload: &[u8],
        more: &[u8],
        key: u8,
        line: LineKind,
        out: &mut Lines,
    ) {
        let job_levels = u32_at(payload, 0);
        let hp = u32_at(payload, 4);
        let max_hp = u32_at(payload, 8);
        let mp = u16_at(payload, 12) as u32;
        let max_mp = u16_at(payload, 14) as u32;
        let shield = u8_at(payload, 16);
        let unknown1 = u16_at(payload, 17) as u32;
        let unknown2 = u8_at(payload, 19) as u32;
        let entries: Vec<StatusEntry> = (0..30)
            .map(|index| status_entry(payload, 20 + index * 12, key))
            .chain((0..more.len() / 12).map(|index| status_entry(more, index * 12, key)))
            .collect();

        let first = if line == LineKind::StatusListForay3 {
            0
        } else {
            3
        };

        let mut data = vec![0u32; first + entries.len() * 3];

        if first > 0 {
            data[0] = unknown1;
            data[1] = unknown2;
        }

        let mut buffs = Vec::with_capacity(entries.len());

        for (index, entry) in entries.iter().enumerate() {
            if entry.id != 0 {
                data[first + index * 3] = entry.id as u32 + ((entry.other as u32) << 16);
                data[first + index * 3 + 1] = entry.duration.to_bits();
                data[first + index * 3 + 2] = entry.source;
            }

            let mut buff = NetworkBuff {
                buff_id: entry.id,
                ..Default::default()
            };

            if entry.id != 0 {
                buff.extra = entry.other;
                buff.actor_id = entry.source;
                buff.duration = entry.duration.abs();
                buff.timestamp_ms = time;
            }

            buffs.push(buff);
        }

        let combatant = self.combatants.by_id(actor);
        let props = Props {
            hp: Some(hp),
            max_hp: Some(max_hp),
            mp: Some(mp),
            max_mp: Some(max_mp),
            shield: Some(shield),
            ..props_of(combatant)
        };

        let mut text = format!(
            "{}|{}|{job_levels:08X}|{}",
            hex(actor, 4),
            combatant
                .and_then(|combatant| combatant.name.as_deref())
                .unwrap_or(""),
            props_text(&props)
        );

        status_entries(&mut text, &data);
        out.push(line, time, text);
        self.combatants
            .replace_all_buffs(actor, &buffs, time, &self.names, out);
    }

    pub fn status_effect_list_3(
        &mut self,
        time: i64,
        actor: u32,
        payload: &[u8],
        key: u8,
        out: &mut Lines,
    ) {
        let mut data = vec![0u32; 90];
        let mut buffs = Vec::with_capacity(30);

        for index in 0..30 {
            let entry = status_entry(payload, index * 12, key);
            let mut buff = NetworkBuff {
                buff_id: entry.id,
                ..Default::default()
            };

            if entry.id != 0 {
                data[index * 3] = entry.id as u32 + ((entry.other as u32) << 16);
                data[index * 3 + 1] = entry.duration.to_bits();
                data[index * 3 + 2] = entry.source;
                buff.extra = entry.other;
                buff.actor_id = entry.source;
                buff.duration = entry.duration.abs();
                buff.timestamp_ms = time;
            }
            buffs.push(buff);
        }

        let mut text = format!("{}|{}", hex(actor, 4), self.name(actor).unwrap_or_default());
        status_entries(&mut text, &data);
        out.push(LineKind::StatusList3, time, text);

        self.combatants
            .replace_all_buffs(actor, &buffs, time, &self.names, out);
    }
}
