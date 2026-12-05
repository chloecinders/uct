use uct_shared::record::{Reader, Record, SlotData};

pub fn put_str(builder: Record, text: &str) -> Record {
    builder.u32(text.len() as u32).bytes(text.as_bytes())
}

pub fn get_str(reader: &mut Reader) -> Option<String> {
    let len = count(reader)?;
    Some(String::from_utf8_lossy(reader.bytes(len)).into_owned())
}

pub fn put_opt_str(builder: Record, text: Option<&str>) -> Record {
    match text {
        Some(text) => put_str(builder.u8(1), text),
        None => builder.u8(0),
    }
}

pub fn get_opt_str(reader: &mut Reader) -> Option<Option<String>> {
    match reader.u8() {
        0 => Some(None),
        1 => Some(Some(get_str(reader)?)),
        _ => None,
    }
}

pub fn put_slot(builder: Record, slot: &Option<SlotData>) -> Record {
    match slot {
        Some(data) => data.write(builder.u8(1)),
        None => builder.u8(0),
    }
}

pub fn get_slot(reader: &mut Reader) -> Option<Option<SlotData>> {
    match reader.u8() {
        0 => Some(None),
        1 => Some(Some(SlotData::read(reader))),
        _ => None,
    }
}

pub fn count(reader: &mut Reader) -> Option<usize> {
    let count = reader.u32() as usize;
    (count <= reader.remaining()).then_some(count)
}
