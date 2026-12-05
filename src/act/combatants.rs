use uct_shared::record::{Reader, Record, SlotData};

use super::state::{count, get_opt_str, get_slot, get_str, put_opt_str, put_slot, put_str};

use super::format::{Props, hex, net_fixed, opt, props_text};
use super::names::Names;
use super::{LineKind, Lines};

#[derive(Clone, Default)]
pub struct NetworkBuff {
    pub buff_id: u16,
    pub extra: u16,
    pub actor_id: u32,
    pub actor_name: Option<String>,
    pub duration: f32,
    pub target_id: u32,
    pub target_name: Option<String>,
    pub timestamp_ms: i64,
    pub refresh_pending: bool,
}

#[derive(Clone)]
pub struct Combatant {
    pub order: usize,
    pub address: u64,
    pub id: u32,
    pub name: Option<String>,
    pub kind: u8,
    pub job: u8,
    pub level: u8,
    pub owner: u32,
    pub hp: u32,
    pub max_hp: u32,
    pub mp: u32,
    pub max_mp: u32,
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub heading: f32,
    pub bnpc_id: u32,
    pub bnpc_name_id: u32,
    pub world_id: u32,
    pub current_world_id: u32,
    pub world_name: String,
    pub buffs: Vec<NetworkBuff>,
}

impl Combatant {
    fn new(order: usize) -> Self {
        Self {
            order,
            address: 0,
            id: 0,
            name: None,
            kind: 0,
            job: 0,
            level: 0,
            owner: 0,
            hp: 0,
            max_hp: 0,
            mp: 0,
            max_mp: 0,
            x: 0.0,
            y: 0.0,
            z: 0.0,
            heading: 0.0,
            bnpc_id: 0,
            bnpc_name_id: 0,
            world_id: 0,
            current_world_id: 0,
            world_name: String::new(),
            buffs: vec![NetworkBuff::default(); 30],
        }
    }

    pub fn props(&self) -> Props {
        Props {
            hp: Some(self.hp),
            max_hp: Some(self.max_hp),
            mp: Some(self.mp),
            max_mp: Some(self.max_mp),
            shield: None,
            x: Some(self.x),
            y: Some(self.y),
            z: Some(self.z),
            heading: Some(self.heading),
        }
    }

    fn is_pc_or_npc(&self) -> bool {
        self.kind == 1 || self.kind == 2
    }
}

pub fn props_of(combatant: Option<&Combatant>) -> Props {
    combatant.map(Combatant::props).unwrap_or_default()
}

pub struct Combatants {
    slots: Vec<Combatant>,
    addresses: Vec<u64>,
    data: Vec<Option<SlotData>>,
    zone: u32,
    map: u32,
    in_party: bool,
    party_size: u8,
    party: [u32; 28],
}

impl Default for Combatants {
    fn default() -> Self {
        Self {
            slots: (0..200).map(Combatant::new).collect(),
            addresses: vec![0; 200],
            data: vec![None; 200],
            zone: 0,
            map: 0,
            in_party: false,
            party_size: 0,
            party: [0; 28],
        }
    }
}

fn slot_name(data: &SlotData) -> String {
    let len = data.name.iter().position(|&byte| byte == 0).unwrap_or(64);
    String::from_utf8_lossy(&data.name[..len]).into_owned()
}

impl Combatants {
    pub fn save(&self, mut builder: Record) -> Record {
        builder = builder.u32(self.slots.len() as u32);
        for combatant in &self.slots {
            builder = builder
                .u64(combatant.order as u64)
                .u64(combatant.address)
                .u32(combatant.id);

            builder = put_opt_str(builder, combatant.name.as_deref())
                .u8(combatant.kind)
                .u8(combatant.job)
                .u8(combatant.level)
                .u32(combatant.owner)
                .u32(combatant.hp)
                .u32(combatant.max_hp)
                .u32(combatant.mp)
                .u32(combatant.max_mp)
                .u32(combatant.x.to_bits())
                .u32(combatant.y.to_bits())
                .u32(combatant.z.to_bits())
                .u32(combatant.heading.to_bits())
                .u32(combatant.bnpc_id)
                .u32(combatant.bnpc_name_id)
                .u32(combatant.world_id)
                .u32(combatant.current_world_id);

            builder = put_str(builder, &combatant.world_name).u32(combatant.buffs.len() as u32);

            for buff in &combatant.buffs {
                builder = builder.u16(buff.buff_id).u16(buff.extra).u32(buff.actor_id);
                builder = put_opt_str(builder, buff.actor_name.as_deref())
                    .u32(buff.duration.to_bits())
                    .u32(buff.target_id);
                builder = put_opt_str(builder, buff.target_name.as_deref())
                    .u64(buff.timestamp_ms as u64)
                    .u8(buff.refresh_pending as u8);
            }
        }

        for address in &self.addresses {
            builder = builder.u64(*address);
        }

        for data in &self.data {
            builder = put_slot(builder, data);
        }

        builder = builder
            .u32(self.zone)
            .u32(self.map)
            .u8(self.in_party as u8)
            .u8(self.party_size);

        for id in self.party {
            builder = builder.u32(id);
        }

        builder
    }

    pub fn restore(reader: &mut Reader) -> Option<Self> {
        if count(reader)? != 200 {
            return None;
        }

        let mut slots = Vec::with_capacity(200);

        for _ in 0..200 {
            let mut combatant = Combatant::new(reader.u64() as usize);
            combatant.address = reader.u64();
            combatant.id = reader.u32();
            combatant.name = get_opt_str(reader)?;
            combatant.kind = reader.u8();
            combatant.job = reader.u8();
            combatant.level = reader.u8();
            combatant.owner = reader.u32();
            combatant.hp = reader.u32();
            combatant.max_hp = reader.u32();
            combatant.mp = reader.u32();
            combatant.max_mp = reader.u32();
            combatant.x = reader.f32();
            combatant.y = reader.f32();
            combatant.z = reader.f32();
            combatant.heading = reader.f32();
            combatant.bnpc_id = reader.u32();
            combatant.bnpc_name_id = reader.u32();
            combatant.world_id = reader.u32();
            combatant.current_world_id = reader.u32();
            combatant.world_name = get_str(reader)?;

            let count = count(reader)?;
            combatant.buffs = Vec::with_capacity(count);

            for _ in 0..count {
                combatant.buffs.push(NetworkBuff {
                    buff_id: reader.u16(),
                    extra: reader.u16(),
                    actor_id: reader.u32(),
                    actor_name: get_opt_str(reader)?,
                    duration: reader.f32(),
                    target_id: reader.u32(),
                    target_name: get_opt_str(reader)?,
                    timestamp_ms: reader.u64() as i64,
                    refresh_pending: reader.u8() != 0,
                });
            }

            slots.push(combatant);
        }

        let addresses = (0..200).map(|_| reader.u64()).collect();
        let mut data = Vec::with_capacity(200);

        for _ in 0..200 {
            data.push(get_slot(reader)?);
        }

        let zone = reader.u32();
        let map = reader.u32();
        let in_party = reader.u8() != 0;
        let party_size = reader.u8();
        let mut party = [0u32; 28];

        for id in &mut party {
            *id = reader.u32();
        }

        Some(Self {
            slots,
            addresses,
            data,
            zone,
            map,
            in_party,
            party_size,
            party,
        })
    }

    pub fn by_id(&self, id: u32) -> Option<&Combatant> {
        self.slots
            .iter()
            .find(|combatant| combatant.id == id && combatant.address != 0)
    }

    pub fn has_player(&self) -> bool {
        self.addresses[0] != 0 && self.zone != 0
    }

    fn index_by_id(&self, id: u32) -> Option<usize> {
        self.slots
            .iter()
            .position(|combatant| combatant.id == id && combatant.address != 0)
    }

    pub fn set_slot(&mut self, index: usize, address: u64, data: Option<SlotData>) {
        if index < 200 {
            self.addresses[index] = address;
            self.data[index] = data;
        }
    }

    pub fn apply_scan(
        &mut self,
        time_ms: i64,
        refresh: bool,
        place: (u32, Option<u32>),
        party_size: u8,
        party: [u32; 28],
        names: &Names,
        out: &mut Lines,
    ) {
        if self.addresses[0] == 0 {
            return;
        }

        let (territory, map) = place;
        let old_zone = self.zone;
        let zone = if territory > 4095 { 0 } else { territory };

        if zone != self.zone {
            self.zone = zone;

            if zone != 0 {
                out.push(
                    LineKind::ChangeZone,
                    time_ms,
                    format!("{}|{}", hex(zone, 2), names.territory(zone)),
                );
            }
        }

        let map = match map {
            _ if zone == 0 => 0,
            Some(map) => map,
            None => names.maps.get(&zone).copied().unwrap_or(0),
        };

        if map != self.map {
            self.map = map;

            if map != 0 {
                out.push(
                    LineKind::ChangeMap,
                    time_ms,
                    format!("{map}|{}", names.map(map).join("|")),
                );
            }
        }

        if self.zone == 0 {
            return;
        }

        if old_zone != self.zone {
            self.rescan(time_ms, names, out);
        } else {
            for index in 0..200 {
                if refresh || self.addresses[index] != self.slots[index].address {
                    self.refresh_combatant(index, refresh, time_ms, names, out);
                }
            }
        }

        self.refresh_party(time_ms, party_size, party, out);
    }

    fn rescan(&mut self, time_ms: i64, names: &Names, out: &mut Lines) {
        let old = std::mem::replace(&mut self.slots, (0..200).map(Combatant::new).collect());

        for index in 0..200 {
            if self.addresses[index] == 0 {
                continue;
            }

            self.refresh_internal(index, true, names);

            if index == 0 {
                self.primary_changed(time_ms, out);
            }

            let id = self.slots[index].id;

            if id != 0 {
                if let Some(prev) = old.iter().find(|combatant| combatant.id == id) {
                    self.slots[index].buffs = prev.buffs.clone();
                }

                self.added(index, time_ms, names, out);
            }
        }
    }

    fn refresh_combatant(
        &mut self,
        index: usize,
        refresh: bool,
        time_ms: i64,
        names: &Names,
        out: &mut Lines,
    ) {
        let address = self.addresses[index];

        if address != self.slots[index].address {
            if self.slots[index].address != 0 {
                self.removed(index, time_ms, names, out);
                clear(&mut self.slots[index]);
            }

            if address != 0 {
                self.refresh_internal(index, refresh, names);

                if self.slots[index].id != 0 {
                    self.added(index, time_ms, names, out);
                }
            }
        } else if address != 0 {
            let combatant = &self.slots[index];
            let (job, level, id, name) = (
                combatant.job,
                combatant.level,
                combatant.id,
                combatant.name.clone(),
            );

            self.refresh_internal(index, refresh, names);
            let combatant = &self.slots[index];

            if id != combatant.id || name != combatant.name {
                if combatant.order == 0 {
                    self.primary_changed(time_ms, out);
                }

                self.added(index, time_ms, names, out);
            } else if job != combatant.job || level != combatant.level {
                self.added(index, time_ms, names, out);
            }
        }
    }

    fn refresh_internal(&mut self, index: usize, refresh: bool, names: &Names) {
        let address = self.addresses[index];

        let combatant = &mut self.slots[index];

        if combatant.address == address && !refresh {
            return;
        }

        let changed = match &self.data[index] {
            Some(data) => copy(combatant, data),
            None => {
                clear(combatant);
                false
            }
        };

        combatant.address = address;
        if combatant.world_id == 65535 {
            combatant.world_id = 0;
        }

        if combatant.current_world_id == 65535 {
            combatant.current_world_id = 0;
        }

        if combatant.owner == 0xE0000000 {
            combatant.owner = 0;
        }

        if changed {
            clear_buffs(combatant);
        }

        combatant.world_name = if combatant.is_pc_or_npc() {
            names.world(combatant.world_id)
        } else {
            String::new()
        };
    }

    fn primary_changed(&self, time_ms: i64, out: &mut Lines) {
        let address = self.addresses[0];

        if self.zone == 0 || address == 0 {
            return;
        }

        let combatant = self.slots.iter().find(|candidate| {
            candidate.address == address && candidate.id != 0 && candidate.id != 0xE0000000
        });

        out.push(
            LineKind::ChangePrimaryPlayer,
            time_ms,
            format!(
                "{}|{}",
                hex(combatant.map_or(0, |combatant| combatant.id), 4),
                combatant
                    .and_then(|combatant| combatant.name.as_deref())
                    .unwrap_or("")
            ),
        );
    }

    fn combatant_line(&self, combatant: &Combatant, names: &Names) -> String {
        let world_name = if combatant.is_pc_or_npc() && combatant.world_id != 0 {
            names.world(combatant.world_id)
        } else {
            String::new()
        };

        format!(
            "{}|{}|{}|{:X}|{}|{}|{world_name}|{}|{}|{}",
            hex(combatant.id, 4),
            combatant.name.as_deref().unwrap_or(""),
            hex(combatant.job, 2),
            combatant.level,
            hex(combatant.owner, 4),
            hex(combatant.world_id, 2),
            combatant.bnpc_name_id,
            combatant.bnpc_id,
            props_text(&combatant.props())
        )
    }

    fn added(&self, index: usize, time_ms: i64, names: &Names, out: &mut Lines) {
        let combatant = &self.slots[index];

        if !combatant.is_pc_or_npc() {
            return;
        }

        out.push(
            LineKind::AddCombatant,
            time_ms,
            self.combatant_line(combatant, names),
        );

        for buff in &combatant.buffs {
            if buff.buff_id > 0 {
                let source_max = self
                    .by_id(buff.actor_id)
                    .map(|source| source.max_hp)
                    .unwrap_or(0);

                out.push(
                    LineKind::StatusAdd,
                    time_ms,
                    format!(
                        "{}|{}|{}|{}|{}|{}|{}|{}|{}|{source_max}",
                        hex(buff.buff_id, 2),
                        names.status(buff.buff_id as u32),
                        net_fixed(buff.duration, 2),
                        hex(buff.actor_id, 4),
                        buff.actor_name.as_deref().unwrap_or(""),
                        hex(buff.target_id, 4),
                        buff.target_name.as_deref().unwrap_or(""),
                        hex(buff.extra, 2),
                        combatant.max_hp
                    ),
                );
            }
        }
    }

    fn removed(&self, index: usize, time_ms: i64, names: &Names, out: &mut Lines) {
        let combatant = &self.slots[index];

        if combatant.is_pc_or_npc() {
            out.push(
                LineKind::RemoveCombatant,
                time_ms,
                self.combatant_line(combatant, names),
            );
        }
    }

    fn refresh_party(&mut self, time_ms: i64, size: u8, ids: [u32; 28], out: &mut Lines) {
        let mut changed = false;

        if size > 0 {
            changed = !self.in_party;
            self.in_party = true;
            self.party_size = size;

            for (slot, id) in self.party.iter_mut().zip(ids) {
                if *slot != id {
                    changed = true;
                    *slot = id;
                }
            }
        } else if self.party_size > 0 {
            changed = true;
            self.in_party = false;
            self.party_size = 0;
            self.party = [0; 28];
        }

        if changed {
            let mut text = self.party_size.to_string();

            for &id in &self.party {
                if id != 0 && id != 0xE0000000 {
                    text.push('|');
                    text += &hex(id, 4);
                }
            }

            out.push(LineKind::PartyList, time_ms, text);
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn add_update_buff(
        &mut self,
        mut actor_id: u32,
        target_id: u32,
        buff_id: u16,
        extra: u16,
        mut duration: f32,
        packet_ms: i64,
        index: usize,
        missing_info: bool,
        names: &Names,
        out: &mut Lines,
    ) {
        let Some(target) = self.index_by_id(target_id) else {
            return;
        };

        if index >= self.slots[target].buffs.len() {
            return;
        }

        if duration == 0.0 || duration > 9999.0 {
            duration = 9999.0;
        }

        let existing = self.slots[target].buffs[index].clone();
        let mut update = false;

        if existing.buff_id == 0 {
            update = true;
        } else if buff_id == existing.buff_id && actor_id == existing.actor_id {
            if duration != 9999.0 {
                let new_end = packet_ms as f64 + duration as f64 * 1000.0;
                let old_end = existing.timestamp_ms as f64 + existing.duration as f64 * 1000.0;
                let diff = ((new_end - old_end) / 1000.0).abs();

                if diff > 2.0 {
                    update = true;
                } else if existing.refresh_pending && diff > 0.2 {
                    update = true;
                    self.slots[target].buffs[index].refresh_pending = false;
                }
            }

            if extra != existing.extra {
                update = true;
            }
        } else if missing_info {
            if extra != existing.extra {
                update = true;
                actor_id = existing.actor_id;
            }
        } else {
            self.remove_buff(target_id, index, packet_ms, names, out);
            update = true;
        }

        if !update {
            return;
        }

        let source_name = self.by_id(actor_id).and_then(|source| source.name.clone());
        let source_max = self.by_id(actor_id).map(|source| source.max_hp);
        let target_name = self.slots[target].name.clone();
        let target_max = self.slots[target].max_hp;
        let buff = &mut self.slots[target].buffs[index];

        if !missing_info {
            buff.actor_id = actor_id;
            buff.actor_name = source_name;
            buff.duration = duration;
            buff.timestamp_ms = packet_ms;
        }

        buff.extra = extra;
        buff.buff_id = buff_id;
        buff.target_id = target_id;
        buff.target_name = target_name;

        let line = format!(
            "{}|{}|{}|{}|{}|{}|{}|{}|{target_max}|{}",
            hex(buff.buff_id, 2),
            names.status(buff.buff_id as u32),
            net_fixed(buff.duration, 2),
            hex(buff.actor_id, 4),
            buff.actor_name.as_deref().unwrap_or(""),
            hex(buff.target_id, 4),
            buff.target_name.as_deref().unwrap_or(""),
            hex(buff.extra, 2),
            opt(source_max)
        );

        out.push(LineKind::StatusAdd, packet_ms, line);
    }

    fn remove_buff(
        &mut self,
        target_id: u32,
        index: usize,
        packet_ms: i64,
        names: &Names,
        out: &mut Lines,
    ) {
        let Some(target) = self.index_by_id(target_id) else {
            return;
        };

        let buff = self.slots[target].buffs[index].clone();
        let source_max = self.by_id(buff.actor_id).map(|source| source.max_hp);

        let line = format!(
            "{}|{}|0.00|{}|{}|{}|{}|{}|{}|{}",
            hex(buff.buff_id, 2),
            names.status(buff.buff_id as u32),
            hex(buff.actor_id, 4),
            buff.actor_name.as_deref().unwrap_or(""),
            hex(buff.target_id, 4),
            buff.target_name.as_deref().unwrap_or(""),
            hex(buff.extra, 2),
            self.slots[target].max_hp,
            opt(source_max)
        );

        self.slots[target].buffs[index] = NetworkBuff {
            actor_name: Some(String::new()),
            target_name: Some(String::new()),
            ..Default::default()
        };

        out.push(LineKind::StatusRemove, packet_ms, line);
    }

    #[allow(clippy::too_many_arguments)]
    pub fn lose_buff(
        &mut self,
        target_id: u32,
        buff_id: u16,
        unkeyed_id: u16,
        source_id: u32,
        packet_ms: i64,
        names: &Names,
        out: &mut Lines,
    ) {
        let Some(target) = self.index_by_id(target_id) else {
            return;
        };

        let known_source = source_id != 0 && source_id != 0xE0000000;

        let find = |id: u16| {
            if id == 0 {
                return None;
            }

            let buffs = &self.slots[target].buffs;

            buffs
                .iter()
                .position(|buff| buff.buff_id == id && known_source && buff.actor_id == source_id)
                .or_else(|| buffs.iter().position(|buff| buff.buff_id == id))
        };

        if let Some(index) = find(buff_id).or_else(|| find(unkeyed_id)) {
            self.remove_buff(target_id, index, packet_ms, names, out);
        }
    }

    pub fn replace_all_buffs(
        &mut self,
        target_id: u32,
        buffs: &[NetworkBuff],
        packet_ms: i64,
        names: &Names,
        out: &mut Lines,
    ) {
        let Some(target) = self.index_by_id(target_id) else {
            return;
        };

        if buffs.len() > self.slots[target].buffs.len() {
            self.slots[target]
                .buffs
                .resize(buffs.len(), NetworkBuff::default());
        }

        for buff_index in 0..self.slots[target].buffs.len() {
            if buff_index >= buffs.len() {
                if self.slots[target].buffs[buff_index].buff_id > 0 {
                    self.remove_buff(target_id, buff_index, packet_ms, names, out);
                }
            } else if !names.is_ignored_status(buffs[buff_index].buff_id as u32) {
                if buffs[buff_index].buff_id != 0 {
                    let network_buff = &buffs[buff_index];

                    self.add_update_buff(
                        network_buff.actor_id,
                        target_id,
                        network_buff.buff_id,
                        network_buff.extra,
                        network_buff.duration,
                        packet_ms,
                        buff_index,
                        false,
                        names,
                        out,
                    );
                } else if self.slots[target].buffs[buff_index].buff_id != 0 {
                    self.remove_buff(target_id, buff_index, packet_ms, names, out);
                }
            }
        }
    }

    pub fn mark_refresh(&mut self, target_id: u32, statuses: &[u16]) {
        if let Some(target) = self.index_by_id(target_id) {
            for buff in &mut self.slots[target].buffs {
                if statuses.contains(&buff.buff_id) {
                    buff.refresh_pending = true;
                }
            }
        }
    }
}

fn copy(combatant: &mut Combatant, data: &SlotData) -> bool {
    let name = slot_name(data);

    if data.id == 0 || data.id == 0xE0000000 || name.trim().is_empty() {
        clear(combatant);
        return false;
    }

    let changed = combatant.name.as_deref() != Some(name.as_str()) || combatant.id != data.id;

    combatant.name = Some(name);
    combatant.bnpc_id = data.bnpc_id;
    combatant.bnpc_name_id = data.bnpc_name_id;
    combatant.hp = data.hp;
    combatant.mp = data.mp;
    combatant.id = data.id;
    combatant.job = data.job;
    combatant.level = data.level;
    combatant.max_hp = data.max_hp;
    combatant.max_mp = 10000;
    combatant.owner = data.owner;
    combatant.x = data.pos[0];
    combatant.y = data.pos[2];
    combatant.z = data.pos[1];
    combatant.heading = data.heading;
    combatant.kind = data.kind;
    combatant.world_id = data.home_world as u32;
    combatant.current_world_id = data.current_world as u32;

    changed
}

fn clear(combatant: &mut Combatant) {
    if combatant.address == 0 {
        return;
    }

    let order = combatant.order;
    let buffs = std::mem::take(&mut combatant.buffs);

    *combatant = Combatant::new(order);
    combatant.buffs = buffs;
    clear_buffs(combatant);
}

fn clear_buffs(combatant: &mut Combatant) {
    for buff in &mut combatant.buffs {
        *buff = NetworkBuff::default();
    }
}
