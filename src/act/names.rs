use std::collections::HashMap;
use std::path::{Path, PathBuf};

use super::sqpack::{Pack, Sheet};

#[derive(Default, Clone)]
pub struct Names {
    pub actions: HashMap<u32, String>,
    pub statuses: HashMap<u32, String>,
    pub territories: HashMap<u32, String>,
    pub worlds: HashMap<u32, String>,
    pub maps: HashMap<u32, u32>,
    pub map_names: HashMap<u32, [String; 3]>,
}

pub fn game_dir() -> Option<PathBuf> {
    if let Some(dir) = crate::inject::find_process_path("ffxiv_dx11.exe")
        .and_then(|exe| exe.parent().map(Path::to_path_buf))
    {
        return Some(dir);
    }

    let default =
        PathBuf::from(r"C:\Program Files (x86)\SquareEnix\FINAL FANTASY XIV - A Realm Reborn\game");

    default.join("sqpack").exists().then_some(default)
}

fn names_of(sheet: &Sheet, column: usize) -> HashMap<u32, String> {
    sheet
        .ids()
        .filter_map(|id| {
            let name = sheet.string(id, column)?;
            let name = name.replace('*', "");
            (!name.is_empty()).then_some((id, name))
        })
        .collect()
}

fn fix_zone_number(name: &str) -> String {
    if !name.trim().is_empty() && name.ends_with(|character: char| character.is_ascii_digit()) {
        return match name.rfind(' ') {
            Some(index) => format!("{} ({})", &name[..index], &name[index + 1..]),
            None => format!("({name})"),
        };
    }

    name.to_string()
}

impl Names {
    pub fn load(game_dir: &Path) -> Result<Self, String> {
        let pack =
            Pack::open_exd(game_dir).map_err(|error| format!("reading the game data: {error}"))?;
        let sheet =
            |name: &str| Sheet::load(&pack, name).ok_or(format!("the {name} sheet is missing"));

        let actions = names_of(&sheet("Action")?, 0);
        let statuses = names_of(&sheet("Status")?, 0);
        let worlds = names_of(&sheet("World")?, 1);

        let mut territories = HashMap::new();
        let cfc = sheet("ContentFinderCondition")?;
        let mut cfc_ids: Vec<u32> = cfc.ids().collect();
        cfc_ids.sort_unstable();

        for id in cfc_ids {
            let (Some(territory), Some(name)) = (cfc.int(id, 1), cfc.string(id, 43)) else {
                continue;
            };

            if territory > 0 && !name.is_empty() {
                territories.entry(territory as u32).or_insert(name);
            }
        }

        let tt = sheet("TerritoryType")?;
        let place = sheet("PlaceName")?;

        for id in tt.ids() {
            if territories.contains_key(&id) {
                continue;
            }

            let Some(place_id) = tt.int(id, 5) else {
                continue;
            };

            if let Some(name) = place
                .string(place_id as u32, 0)
                .filter(|name| !name.is_empty())
            {
                territories.insert(id, name);
            }
        }

        let map = sheet("Map")?;
        let place_of = |place_id: Option<i64>| {
            place_id
                .filter(|&id| id > 0)
                .and_then(|id| place.string(id as u32, 0))
                .unwrap_or_default()
        };

        let map_names: HashMap<u32, [String; 3]> = map
            .ids()
            .map(|map_id| {
                (
                    map_id,
                    [10, 11, 12].map(|column| place_of(map.int(map_id, column))),
                )
            })
            .collect();

        let maps = tt
            .ids()
            .filter_map(|id| {
                let map_id = tt.int(id, 6).filter(|&id| id > 0)? as u32;
                Some((id, map_id))
            })
            .collect();

        for name in territories.values_mut() {
            *name = fix_zone_number(name);
        }

        Ok(Self {
            actions,
            statuses,
            territories,
            worlds,
            maps,
            map_names,
        })
    }

    pub fn action(&self, id: u32) -> String {
        if id == 0 {
            return "unknown".into();
        }

        if id & 0x2000000 != 0 {
            return format!("item_{:x}", id.wrapping_sub(0x2000000));
        }

        if id & 0xD000000 != 0 {
            return format!("mount_{:x}", id.wrapping_sub(0xD000000));
        }

        self.actions
            .get(&id)
            .cloned()
            .unwrap_or_else(|| format!("unknown_{id:x}"))
    }

    pub fn status(&self, id: u32) -> String {
        if id == 0 {
            return "Unknown".into();
        }

        self.statuses
            .get(&id)
            .cloned()
            .unwrap_or_else(|| format!("Unknown_{id:02X}"))
    }

    pub fn is_ignored_status(&self, id: u32) -> bool {
        [
            353, 354, 355, 356, 357, 360, 361, 362, 363, 364, 365, 366, 367, 368, 413, 414, 902,
            2932,
        ]
        .contains(&id)
    }

    pub fn territory(&self, id: u32) -> String {
        match self.territories.get(&id) {
            Some(name) if !name.trim().is_empty() => name.clone(),
            _ => format!("Unknown Territory ({id:02X})"),
        }
    }

    pub fn map(&self, id: u32) -> [String; 3] {
        self.map_names.get(&id).cloned().unwrap_or_default()
    }

    pub fn world(&self, id: u32) -> String {
        if id == 0 {
            return String::new();
        }

        self.worlds
            .get(&id)
            .cloned()
            .unwrap_or_else(|| format!("Unknown_{id:02X}"))
    }
}
