use super::*;

impl Tracker {
    pub fn packet(&mut self, record: &[u8], out: &mut Lines) {
        let mut reader = Reader::new(record);
        let time = reader.u64() as i64;
        let actor = reader.u32();
        let opcode = reader.u16();
        let status_list_key = reader.u8();
        let marker_key = reader.u8();

        reader.u8();

        let len = reader.u16() as usize;
        let bytes = reader.bytes(len);

        if bytes.len() < 16 {
            return;
        }

        let payload = &bytes[16..];

        match opcode {
            0x175 => self.actor_control(time, actor, payload, status_list_key, marker_key, out),
            0x34E => self.actor_control_self(time, payload, out),
            0x27F => self.actor_control_target(time, payload, out),
            0x324 => self.actor_cast(time, actor, payload, out),
            0x25D => self.effect_result(time, actor, payload, out),
            0x126 => self.effect_result_basic(time, actor, payload, out),
            0x393 => self.status_effect_list(
                time,
                actor,
                payload,
                &[],
                status_list_key,
                LineKind::StatusList,
                out,
            ),
            0xEC if payload.len() >= 4 => self.status_effect_list(
                time,
                actor,
                &payload[4..],
                &[],
                status_list_key,
                LineKind::StatusList,
                out,
            ),
            0x9D if payload.len() >= 30 * 12 => self.status_effect_list(
                time,
                actor,
                &payload[(30 * 12)..],
                &payload[..30 * 12],
                0,
                LineKind::StatusList,
                out,
            ),
            0x2DC if payload.len() >= 4 => self.status_effect_list(
                time,
                actor,
                &payload[4..],
                &[],
                status_list_key,
                LineKind::StatusListForay3,
                out,
            ),
            0x156 => {
                let pos = [4, 12, 8].map(|offset| u32_at(payload, offset) as i32);
                self.waymark(time, actor, u8_at(payload, 0), u8_at(payload, 1), pos, out);
            }
            0x33B => {
                let placed = u8_at(payload, 0);

                for index in 0..8u8 {
                    let at = 4 + index as usize * 4;
                    let pos = [at, at + 64, at + 32].map(|offset| u32_at(payload, offset) as i32);
                    self.waymark(time, actor, index, (placed >> index) & 1, pos, out);
                }
            }
            0x271 => self.status_effect_list_3(time, actor, payload, marker_key, out),
            0x39A => out.push(
                LineKind::Gauge,
                time,
                format!(
                    "{}|{}",
                    hex(actor, 8),
                    [0, 4, 8, 12]
                        .map(|offset| hex(u32_at(payload, offset), 2))
                        .join("|")
                ),
            ),
            0x2E2 => out.push(
                LineKind::SystemLogMessage,
                time,
                [0, 4, 8, 12, 16]
                    .map(|offset| hex(u32_at(payload, offset), 2))
                    .join("|"),
            ),
            0x20D => self.update_hp(time, actor, payload, out),
            0x1B7 => self.player_stats(actor, payload),
            _ => {}
        }
    }

    fn actor_control(
        &mut self,
        time: i64,
        actor: u32,
        payload: &[u8],
        status_key: u8,
        marker_key: u8,
        out: &mut Lines,
    ) {
        let category = u16_at(payload, 0);
        let padding = u16_at(payload, 2) as u32;
        let [p1, p2, p3, p4, padding1] = [4, 8, 12, 16, 20].map(|offset| u32_at(payload, offset));
        let combatant = self.combatants.by_id(actor);
        let name = combatant
            .and_then(|combatant| combatant.name.clone())
            .unwrap_or_default();

        match category {
            1541 | 1540 => {
                let source = (p3 != 0 && p3 != 0xE0000000)
                    .then(|| self.combatants.by_id(p3))
                    .flatten();
                out.push(
                    LineKind::DotHot,
                    time,
                    format!(
                        "{}|{name}|{}|{p1:X}|{p2:X}|{}|{}|{}|{p4:X}|{}",
                        hex(actor, 4),
                        if category == 1540 { "HoT" } else { "DoT" },
                        props_text(&props_of(combatant)),
                        hex(p3, 4),
                        source
                            .and_then(|source| source.name.as_deref())
                            .unwrap_or(""),
                        props_text(&props_of(source))
                    ),
                );
            }
            15 => {
                out.push(
                    LineKind::CancelAction,
                    time,
                    format!(
                        "{}|{name}|{}|{}|{}",
                        hex(actor, 2),
                        hex(p3, 2),
                        self.names.action(p3),
                        match p4 {
                            0 => "Cancelled",
                            1 => "Interrupted",
                            _ => "",
                        }
                    ),
                );
            }
            6 => {
                out.push(
                    LineKind::Death,
                    time,
                    format!(
                        "{}|{name}|{}|{}",
                        hex(actor, 2),
                        hex(p1, 2),
                        self.name(p1).unwrap_or_default()
                    ),
                );
            }
            34 => {
                out.push(
                    LineKind::TargetIcon,
                    time,
                    format!(
                        "{}|{name}|{}",
                        hex(actor, 2),
                        [0, padding, p1.wrapping_sub(marker_key as u32), p2, p3, p4]
                            .map(|param| hex(param, 4))
                            .join("|")
                    ),
                );
            }
            21 => {
                let buff = (p1 & 0xFFFF) as u16;

                self.combatants.lose_buff(
                    actor,
                    buff,
                    buff.wrapping_sub(status_key as u16),
                    p3,
                    time,
                    &self.names,
                    out,
                );
            }
            22 => {
                let buff = (p2 & 0xFFFF) as u16;
                let extra = (p3 & 0xFFFF) as u16;
                let index = (p1 & 0xFF) as usize;

                self.combatants.add_update_buff(
                    0xE0000000,
                    actor,
                    buff,
                    extra,
                    0.0,
                    time,
                    index,
                    true,
                    &self.names,
                    out,
                );
            }
            54 => {
                out.push(
                    LineKind::Targetable,
                    time,
                    format!(
                        "{0}|{name}|{0}|{name}|{1}",
                        hex(actor, 2),
                        hex(p1 & 0xFF, 2)
                    ),
                );
            }
            35 => {
                out.push(
                    LineKind::Tether,
                    time,
                    format!(
                        "{}|{name}|{}|{}|{}",
                        hex(actor, 2),
                        hex(p3, 2),
                        self.name(p3).unwrap_or_default(),
                        [padding, p1, p2, p3, p4, padding1]
                            .map(|param| hex(param, 4))
                            .join("|")
                    ),
                );
            }
            _ => {}
        }
    }

    fn actor_control_target(&mut self, time: i64, payload: &[u8], out: &mut Lines) {
        if u16_at(payload, 0) != 502 {
            return;
        }

        let sign = (u32_at(payload, 4) & 0xFF) as usize;
        let actor = match u32_at(payload, 8) {
            0xE0000000 => 0,
            actor_id => actor_id,
        };

        let target = u32_at(payload, 24);

        if sign >= self.signs.len() {
            return;
        }

        let actor_name = if actor == 0 { None } else { self.name(actor) };
        let new = if target == 0xE0000000 { 0 } else { target };
        let old = std::mem::replace(&mut self.signs[sign], new);

        for (action, target) in [("Delete", old), ("Add", new)] {
            if target != 0 {
                out.push(
                    LineKind::SignMarker,
                    time,
                    format!(
                        "{action}|{sign}|{}|{}|{}|{}",
                        hex(actor, 4),
                        actor_name.as_deref().unwrap_or(""),
                        hex(target, 4),
                        self.name(target).unwrap_or_default()
                    ),
                );
            }
        }
    }

    fn actor_control_self(&mut self, time: i64, payload: &[u8], out: &mut Lines) {
        let category = u16_at(payload, 0);
        let params = [4, 8, 12, 16, 20, 24].map(|offset| u32_at(payload, offset));

        match category {
            109 => {
                if params[1] & 0xFFFF != 0 && params[1] & 0xFF000000 != 0 {
                    out.push(
                        LineKind::ActorControl,
                        time,
                        params.map(|param| hex(param, 2)).join("|"),
                    );
                }
            }
            505 => {
                out.push(
                    LineKind::LimitBreak,
                    time,
                    format!("{}|{}", hex(params[1] & 0xFFFF, 4), params[0] & 0xFF),
                );
            }
            _ => {}
        }
    }

    fn actor_cast(&mut self, time: i64, actor: u32, payload: &[u8], out: &mut Lines) {
        let action = u16_at(payload, 0) as u32;
        let cast_time = f32_at(payload, 8);
        let target = u32_at(payload, 12);
        let combatant = self.combatants.by_id(actor);
        let pos = props_of(combatant);

        out.push(
            LineKind::StartsCasting,
            time,
            format!(
                "{}|{}|{}|{}|{}|{}|{}|{}|{}|{}|{}",
                hex(actor, 4),
                combatant
                    .and_then(|combatant| combatant.name.as_deref())
                    .unwrap_or(""),
                hex(action, 2),
                self.names.action(action),
                hex(target, 4),
                self.name(target).unwrap_or_default(),
                net_fixed(cast_time, 3),
                opt_fixed(pos.x, 2),
                opt_fixed(pos.y, 2),
                opt_fixed(pos.z, 2),
                opt_fixed(pos.heading, 2)
            ),
        );

        let coord = |offset| u16_at(payload, offset) as f32 * 3.0518043 / 100. - 1000.;
        let heading =
            u16_at(payload, 16) as f32 / 65535. * std::f32::consts::TAU - std::f32::consts::PI;

        out.push(
            LineKind::CastPosition,
            time,
            format!(
                "{}|{}|{}|{}|{}|{}",
                hex(actor, 4),
                hex(action, 4),
                net_fixed(coord(24), 3),
                net_fixed(coord(28), 3),
                net_fixed(coord(26), 3),
                net_fixed(heading, 3)
            ),
        );
    }
}
