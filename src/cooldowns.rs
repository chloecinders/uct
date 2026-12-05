use std::sync::{Arc, OnceLock};

use gpui::{Image, ImageFormat};

pub struct Cooldown {
    pub name: &'static str,
    pub damage: bool,
    pub healing: bool,
    pub secs: u32,
    icon: &'static [u8],
}

macro_rules! cooldowns {
    ($($name:literal, $group:ident, $secs:literal, $icon:literal;)*) => {
        &[$({
            let (damage, healing) = cooldowns!(@group $group);
            Cooldown {
                name: $name,
                damage,
                healing,
                secs: $secs,
                icon: include_bytes!(concat!("../assets/actions/", $icon, ".png")),
            }
        }),*]
    };
    (@group damage) => { (true, false) };
    (@group healing) => { (false, true) };
    (@group both) => { (true, true) };
}

const TABLE: &[Cooldown] = cooldowns! {
    "Fight or Flight", damage, 20, "fight_or_flight";
    "Requiescat", damage, 30, "requiescat";
    "Imperator", damage, 30, "imperator";
    "Circle of Scorn", damage, 15, "circle_of_scorn";
    "Spirits Within", damage, 0, "spirits_within";
    "Expiacion", damage, 0, "expiacion";
    "Sentinel", healing, 15, "sentinel";
    "Guardian", healing, 15, "guardian";
    "Sheltron", healing, 8, "sheltron";
    "Holy Sheltron", healing, 8, "holy_sheltron";
    "Bulwark", healing, 10, "bulwark";
    "Hallowed Ground", healing, 10, "hallowed_ground";
    "Divine Veil", healing, 30, "divine_veil";
    "Intervention", healing, 8, "intervention";
    "Passage of Arms", healing, 18, "passage_of_arms";
    "Berserk", damage, 15, "berserk";
    "Inner Release", damage, 15, "inner_release";
    "Infuriate", damage, 0, "infuriate";
    "Upheaval", damage, 0, "upheaval";
    "Orogeny", damage, 0, "orogeny";
    "Thrill of Battle", healing, 10, "thrill_of_battle";
    "Vengeance", healing, 15, "vengeance";
    "Damnation", healing, 15, "damnation";
    "Raw Intuition", healing, 6, "raw_intuition";
    "Bloodwhetting", healing, 8, "bloodwhetting";
    "Shake It Off", healing, 30, "shake_it_off";
    "Nascent Flash", healing, 8, "nascent_flash";
    "Holmgang", healing, 10, "holmgang";
    "Living Shadow", damage, 20, "living_shadow";
    "Blood Weapon", damage, 15, "blood_weapon";
    "Delirium", damage, 15, "delirium";
    "Salted Earth", damage, 15, "salted_earth";
    "Shadowbringer", damage, 0, "shadowbringer";
    "Carve and Spit", damage, 0, "carve_and_spit";
    "Abyssal Drain", damage, 0, "abyssal_drain";
    "Dark Mind", healing, 10, "dark_mind";
    "The Blackest Night", healing, 7, "the_blackest_night";
    "Shadow Wall", healing, 15, "shadow_wall";
    "Shadowed Vigil", healing, 15, "shadowed_vigil";
    "Dark Missionary", healing, 15, "dark_missionary";
    "Oblation", healing, 10, "oblation";
    "Living Dead", healing, 10, "living_dead";
    "Bloodfest", damage, 0, "bloodfest";
    "No Mercy", damage, 20, "no_mercy";
    "Blasting Zone", damage, 0, "blasting_zone";
    "Double Down", damage, 0, "double_down";
    "Bow Shock", damage, 15, "bow_shock";
    "Heart of Stone", healing, 7, "heart_of_stone";
    "Heart of Corundum", healing, 8, "heart_of_corundum";
    "Camouflage", healing, 20, "camouflage";
    "Great Nebula", healing, 15, "great_nebula";
    "Heart of Light", healing, 15, "heart_of_light";
    "Aurora", healing, 18, "aurora";
    "Superbolide", healing, 10, "superbolide";
    "Reprisal", healing, 15, "reprisal";
    "Rampart", healing, 20, "rampart";
    "Arm's Length", healing, 6, "arm_s_length";
    "Presence of Mind", damage, 15, "presence_of_mind";
    "Assize", both, 0, "assize";
    "Benediction", healing, 0, "benediction";
    "Asylum", healing, 24, "asylum";
    "Divine Benison", healing, 15, "divine_benison";
    "Plenary Indulgence", healing, 10, "plenary_indulgence";
    "Temperance", healing, 20, "temperance";
    "Aquaveil", healing, 8, "aquaveil";
    "Liturgy of the Bell", healing, 20, "liturgy_of_the_bell";
    "Raise", healing, 0, "raise";
    "Chain Stratagem", damage, 20, "chain_stratagem";
    "Aetherflow", damage, 0, "aetherflow";
    "Whispering Dawn", healing, 21, "whispering_dawn";
    "Fey Illumination", healing, 20, "fey_illumination";
    "Sacred Soil", healing, 15, "sacred_soil";
    "Indomitability", healing, 0, "indomitability";
    "Deployment Tactics", healing, 0, "deployment_tactics";
    "Dissipation", healing, 30, "dissipation";
    "Excogitation", healing, 45, "excogitation";
    "Aetherpact", healing, 0, "aetherpact";
    "Fey Blessing", healing, 0, "fey_blessing";
    "Summon Seraph", healing, 22, "summon_seraph";
    "Protraction", healing, 10, "protraction";
    "Recitation", healing, 15, "recitation";
    "Seraphism", healing, 20, "seraphism";
    "Resurrection", healing, 0, "resurrection";
    "Divination", damage, 20, "divination";
    "Earthly Star", both, 20, "earthly_star";
    "Astral Draw", damage, 0, "astral_draw";
    "Macrocosmos", both, 15, "macrocosmos";
    "Synastry", healing, 20, "synastry";
    "Collective Unconscious", healing, 10, "collective_unconscious";
    "Celestial Opposition", healing, 15, "celestial_opposition";
    "Celestial Intersection", healing, 30, "celestial_intersection";
    "Horoscope", healing, 30, "horoscope";
    "Neutral Sect", healing, 20, "neutral_sect";
    "Exaltation", healing, 8, "exaltation";
    "Ascend", healing, 0, "ascend";
    "Phlegma", damage, 0, "phlegma";
    "Phlegma II", damage, 0, "phlegma_ii";
    "Phlegma III", damage, 0, "phlegma_iii";
    "Psyche", damage, 0, "psyche";
    "Soteria", healing, 15, "soteria";
    "Kerachole", healing, 15, "kerachole";
    "Ixochole", healing, 0, "ixochole";
    "Zoe", healing, 30, "zoe";
    "Holos", healing, 20, "holos";
    "Panhaima", healing, 15, "panhaima";
    "Krasis", healing, 10, "krasis";
    "Pneuma", healing, 0, "pneuma";
    "Philosophia", healing, 20, "philosophia";
    "Haima", healing, 15, "haima";
    "Taurochole", healing, 10, "taurochole";
    "Egeiro", healing, 0, "egeiro";
    "Brotherhood", damage, 20, "brotherhood";
    "Riddle of Fire", damage, 20, "riddle_of_fire";
    "Riddle of Wind", damage, 15, "riddle_of_wind";
    "Perfect Balance", damage, 20, "perfect_balance";
    "Elixir Field", damage, 0, "elixir_field";
    "Flint Strike", damage, 0, "flint_strike";
    "Tornado Kick", damage, 0, "tornado_kick";
    "Celestial Revolution", damage, 0, "celestial_revolution";
    "Rising Phoenix", damage, 0, "rising_phoenix";
    "Phantom Rush", damage, 0, "phantom_rush";
    "Elixir Burst", damage, 0, "elixir_burst";
    "Riddle of Earth", healing, 10, "riddle_of_earth";
    "Mantra", healing, 15, "mantra";
    "Battle Litany", damage, 20, "battle_litany";
    "Lance Charge", damage, 20, "lance_charge";
    "Geirskogul", damage, 0, "geirskogul";
    "Dragonfire Dive", damage, 0, "dragonfire_dive";
    "Life Surge", damage, 5, "life_surge";
    "Mug", damage, 20, "mug";
    "Dokumori", damage, 20, "dokumori";
    "Assassinate", damage, 0, "assassinate";
    "Dream Within a Dream", damage, 0, "dream_within_a_dream";
    "Trick Attack", damage, 15, "trick_attack";
    "Kunai's Bane", damage, 15, "kunai_s_bane";
    "Meisui", damage, 0, "meisui";
    "Kassatsu", damage, 15, "kassatsu";
    "Ten Chi Jin", damage, 6, "ten_chi_jin";
    "Bunshin", damage, 30, "bunshin";
    "Meikyo Shisui", damage, 20, "meikyo_shisui";
    "Ikishoten", damage, 0, "ikishoten";
    "Hissatsu: Guren", damage, 0, "hissatsu_guren";
    "Hissatsu: Senei", damage, 0, "hissatsu_senei";
    "Zanshin", damage, 0, "zanshin";
    "Tengentsu", healing, 4, "tengentsu";
    "Soul Slice", damage, 0, "soul_slice";
    "Soul Scythe", damage, 0, "soul_scythe";
    "Arcane Circle", damage, 20, "arcane_circle";
    "Enshroud", damage, 30, "enshroud";
    "Harvest Moon", damage, 0, "harvest_moon";
    "Gluttony", damage, 0, "gluttony";
    "Arcane Crest", healing, 5, "arcane_crest";
    "Serpent's Ire", damage, 0, "serpent_s_ire";
    "Reawaken", damage, 30, "reawaken";
    "Vicewinder", damage, 0, "vicewinder";
    "Vicepit", damage, 0, "vicepit";
    "Feint", healing, 15, "feint";
    "Bloodbath", healing, 20, "bloodbath";
    "Second Wind", healing, 0, "second_wind";
    "Battle Voice", damage, 20, "battle_voice";
    "Raging Strikes", damage, 20, "raging_strikes";
    "Barrage", damage, 10, "barrage";
    "The Wanderer's Minuet", damage, 45, "the_wanderer_s_minuet";
    "Mage's Ballad", damage, 45, "mage_s_ballad";
    "Army's Paeon", damage, 45, "army_s_paeon";
    "Radiant Finale", damage, 20, "radiant_finale";
    "Empyreal Arrow", damage, 0, "empyreal_arrow";
    "Sidewinder", damage, 0, "sidewinder";
    "Troubadour", healing, 15, "troubadour";
    "Nature's Minne", healing, 15, "nature_s_minne";
    "Reassemble", damage, 5, "reassemble";
    "Hypercharge", damage, 10, "hypercharge";
    "Barrel Stabilizer", damage, 0, "barrel_stabilizer";
    "Rook Autoturret", damage, 0, "rook_autoturret";
    "Automaton Queen", damage, 0, "automaton_queen";
    "Drill", damage, 0, "drill";
    "Bioblaster", damage, 15, "bioblaster";
    "Air Anchor", damage, 0, "air_anchor";
    "Chain Saw", damage, 0, "chain_saw";
    "Wildfire", damage, 10, "wildfire";
    "Tactician", healing, 15, "tactician";
    "Dismantle", healing, 10, "dismantle";
    "Devilment", damage, 20, "devilment";
    "Standard Step", damage, 0, "standard_step";
    "Technical Step", damage, 0, "technical_step";
    "Flourish", damage, 0, "flourish";
    "Improvisation", healing, 15, "improvisation";
    "Shield Samba", healing, 15, "shield_samba";
    "Manafont", damage, 0, "manafont";
    "Ley Lines", damage, 20, "ley_lines";
    "Amplifier", damage, 0, "amplifier";
    "Manaward", healing, 20, "manaward";
    "Aethercharge", damage, 15, "aethercharge";
    "Dreadwyrm Trance", damage, 15, "dreadwyrm_trance";
    "Summon Bahamut", damage, 15, "summon_bahamut";
    "Summon Phoenix", damage, 15, "summon_phoenix";
    "Summon Solar Bahamut", damage, 15, "summon_solar_bahamut";
    "Searing Light", damage, 20, "searing_light";
    "Energy Drain", damage, 0, "energy_drain";
    "Energy Siphon", damage, 0, "energy_siphon";
    "Lux Solaris", healing, 0, "lux_solaris";
    "Radiant Aegis", healing, 30, "radiant_aegis";
    "Embolden", damage, 20, "embolden";
    "Manafication", damage, 0, "manafication";
    "Fleche", damage, 0, "fleche";
    "Contre Sixte", damage, 0, "contre_sixte";
    "Acceleration", damage, 20, "acceleration";
    "Magick Barrier", healing, 10, "magick_barrier";
    "Verraise", healing, 0, "verraise";
    "Starry Muse", damage, 20, "starry_muse";
    "Striking Muse", damage, 0, "striking_muse";
    "Pom Muse", damage, 0, "pom_muse";
    "Winged Muse", damage, 0, "winged_muse";
    "Clawed Muse", damage, 0, "clawed_muse";
    "Fanged Muse", damage, 0, "fanged_muse";
    "Mog of the Ages", damage, 0, "mog_of_the_ages";
    "Retribution of the Madeen", damage, 0, "retribution_of_the_madeen";
    "Tempera Coat", healing, 10, "tempera_coat";
    "Addle", healing, 15, "addle";
};

pub fn lookup(name: &str) -> Option<&'static Cooldown> {
    TABLE.iter().find(|cooldown| cooldown.name == name)
}

pub fn on_cooldown(name: &str) -> bool {
    lookup(name).is_some_and(|cooldown| cooldown.damage)
        && ![
            "Phantom Rush",
            "Elixir Field",
            "Flint Strike",
            "Tornado Kick",
            "Celestial Revolution",
            "Rising Phoenix",
            "Elixir Burst",
            "Zanshin",
            "Harvest Moon",
            "Assassinate",
            "Meisui",
            "Hypercharge",
            "Rook Autoturret",
            "Automaton Queen",
            "Enshroud",
            "Reawaken",
            "Mog of the Ages",
            "Retribution of the Madeen",
            "Macrocosmos",
        ]
        .contains(&name)
}

pub fn trait_charges(name: &str) -> u32 {
    [
        ("Reassemble", 2),
        ("Drill", 2),
        ("Bioblaster", 2),
        ("Life Surge", 2),
        ("Perfect Balance", 2),
        ("Meikyo Shisui", 2),
        ("Acceleration", 2),
        ("Soul Slice", 2),
        ("Soul Scythe", 2),
    ]
    .iter()
    .find(|(cooldown_name, _)| *cooldown_name == name)
    .map_or(0, |&(_, charges)| charges)
}

impl Cooldown {
    pub fn icon(&self) -> Arc<Image> {
        static ICONS: OnceLock<Vec<Arc<Image>>> = OnceLock::new();

        let icons = ICONS.get_or_init(|| {
            TABLE
                .iter()
                .map(|cooldown| {
                    Arc::new(Image::from_bytes(ImageFormat::Png, cooldown.icon.to_vec()))
                })
                .collect()
        });

        let index = TABLE
            .iter()
            .position(|cooldown| std::ptr::eq(cooldown, self))
            .unwrap_or(0);

        icons[index].clone()
    }
}
