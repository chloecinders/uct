#[repr(u8)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum RecordKind {
    Packet = 1,
    ActionEffect = 2,
    Slots = 6,
    Scan = 7,
    Chat = 8,
    ChatRecovery = 9,
}

impl RecordKind {
    pub fn from_u8(value: u8) -> Option<Self> {
        match value {
            1 => Some(Self::Packet),
            2 => Some(Self::ActionEffect),
            6 => Some(Self::Slots),
            7 => Some(Self::Scan),
            8 => Some(Self::Chat),
            9 => Some(Self::ChatRecovery),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
pub struct SlotData {
    pub id: u32,
    pub name: [u8; 64],
    pub kind: u8,
    pub job: u8,
    pub level: u8,
    pub owner: u32,
    pub hp: u32,
    pub max_hp: u32,
    pub mp: u32,
    pub pos: [f32; 3],
    pub heading: f32,
    pub bnpc_id: u32,
    pub bnpc_name_id: u32,
    pub home_world: u16,
    pub current_world: u16,
}

impl Default for SlotData {
    fn default() -> Self {
        Self {
            id: 0,
            name: [0; 64],
            kind: 0,
            job: 0,
            level: 0,
            owner: 0,
            hp: 0,
            max_hp: 0,
            mp: 0,
            pos: [0.0; 3],
            heading: 0.0,
            bnpc_id: 0,
            bnpc_name_id: 0,
            home_world: 0,
            current_world: 0,
        }
    }
}

impl SlotData {
    pub fn write(&self, builder: Record) -> Record {
        let mut builder = builder
            .u32(self.id)
            .bytes(&self.name)
            .u8(self.kind)
            .u8(self.job)
            .u8(self.level)
            .u32(self.owner)
            .u32(self.hp)
            .u32(self.max_hp)
            .u32(self.mp);

        for coordinate in self.pos {
            builder = builder.u32(coordinate.to_bits());
        }

        builder
            .u32(self.heading.to_bits())
            .u32(self.bnpc_id)
            .u32(self.bnpc_name_id)
            .u16(self.home_world)
            .u16(self.current_world)
    }

    pub fn read(reader: &mut Reader) -> Self {
        let id = reader.u32();
        let mut name = [0u8; 64];
        let bytes = reader.bytes(64);
        name[..bytes.len()].copy_from_slice(bytes);

        Self {
            id,
            name,
            kind: reader.u8(),
            job: reader.u8(),
            level: reader.u8(),
            owner: reader.u32(),
            hp: reader.u32(),
            max_hp: reader.u32(),
            mp: reader.u32(),
            pos: [reader.f32(), reader.f32(), reader.f32()],
            heading: reader.f32(),
            bnpc_id: reader.u32(),
            bnpc_name_id: reader.u32(),
            home_world: reader.u16(),
            current_world: reader.u16(),
        }
    }
}

pub struct Record(pub Vec<u8>);

impl Record {
    pub fn new(kind: u8) -> Self {
        let mut data = Vec::with_capacity(256);
        data.push(kind);
        Self(data)
    }

    pub fn u8(mut self, value: u8) -> Self {
        self.0.push(value);
        self
    }

    pub fn u16(mut self, value: u16) -> Self {
        self.0.extend_from_slice(&value.to_le_bytes());
        self
    }

    pub fn u32(mut self, value: u32) -> Self {
        self.0.extend_from_slice(&value.to_le_bytes());
        self
    }

    pub fn u64(mut self, value: u64) -> Self {
        self.0.extend_from_slice(&value.to_le_bytes());
        self
    }

    pub fn bytes(mut self, value: &[u8]) -> Self {
        self.0.extend_from_slice(value);
        self
    }
}

pub struct Reader<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    pub fn new(record: &'a [u8]) -> Self {
        Self {
            data: record,
            pos: 1,
        }
    }

    pub fn bytes(&mut self, count: usize) -> &'a [u8] {
        let start = self.pos.min(self.data.len());
        let end = (self.pos + count).min(self.data.len());
        self.pos += count;
        &self.data[start..end]
    }

    pub fn remaining(&self) -> usize {
        self.data.len().saturating_sub(self.pos)
    }

    pub fn rest(&mut self) -> &'a [u8] {
        let start = self.pos.min(self.data.len());
        self.pos = self.data.len();
        &self.data[start..]
    }

    fn array<const N: usize>(&mut self) -> [u8; N] {
        let mut out = [0u8; N];
        let bytes = self.bytes(N);
        out[..bytes.len()].copy_from_slice(bytes);
        out
    }

    pub fn u8(&mut self) -> u8 {
        self.array::<1>()[0]
    }

    pub fn u16(&mut self) -> u16 {
        u16::from_le_bytes(self.array())
    }

    pub fn u32(&mut self) -> u32 {
        u32::from_le_bytes(self.array())
    }

    pub fn u64(&mut self) -> u64 {
        u64::from_le_bytes(self.array())
    }

    pub fn f32(&mut self) -> f32 {
        f32::from_bits(self.u32())
    }
}
