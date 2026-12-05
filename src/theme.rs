use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};
use std::sync::{Arc, OnceLock};

use gpui::{Font, FontFeatures, FontWeight, Image, ImageFormat, Rgba, font, rgb};

use crate::meter::{Role, job_role};

pub fn load_fonts(cx: &mut gpui::App) {
    if let Err(error) =
        cx.text_system()
            .add_fonts(vec![std::borrow::Cow::Borrowed(include_bytes!(
                "../assets/fonts/Quicksand.ttf"
            ))])
    {
        eprintln!("loading Quicksand failed: {error}");
    }
}

#[derive(Clone, Copy)]
pub struct Palette {
    pub bg: u32,
    pub panel: u32,
    pub panel_hover: u32,
    pub secondary: u32,
    pub line: u32,
    pub text: u32,
    pub text_2: u32,
    pub text_3: u32,
    pub primary: u32,
    pub primary_text: u32,
    pub accent: u32,
    pub on_primary: u32,
    pub heal: u32,
    pub bad: u32,
    pub enemy: u32,
    pub tank: u32,
    pub healer: u32,
    pub dps: u32,
    pub bar_alpha: u8,
}

pub const LIGHT: Palette = Palette {
    bg: 0xfbfbfe,
    panel: 0xf3f2fc,
    panel_hover: 0xeae8fe,
    secondary: 0xdedcff,
    line: 0xe2e0f0,
    text: 0x050315,
    text_2: 0x494760,
    text_3: 0x85839a,
    primary: 0x2f27ce,
    primary_text: 0x2f27ce,
    accent: 0x433bff,
    on_primary: 0xfbfbfe,
    heal: 0x1f8a4c,
    bad: 0xc93a2c,
    enemy: 0xd9731a,
    tank: 0x3557a8,
    healer: 0x3f7a2f,
    dps: 0x963434,
    bar_alpha: 0x59,
};

pub const DARK: Palette = Palette {
    bg: 0x0b0a16,
    panel: 0x11101f,
    panel_hover: 0x1a182f,
    secondary: 0x221f55,
    line: 0x23213a,
    text: 0xebe9fc,
    text_2: 0xa6a3c2,
    text_3: 0x6b6886,
    primary: 0x3a31d8,
    primary_text: 0x8f89ff,
    accent: 0x433bff,
    on_primary: 0xfbfbfe,
    heal: 0x6fd08a,
    bad: 0xf07a6c,
    enemy: 0xf0943a,
    tank: 0x3557a8,
    healer: 0x3f7a2f,
    dps: 0x963434,
    bar_alpha: 0x8c,
};

struct Choice {
    dark: AtomicBool,
    accent: AtomicUsize,
    version: AtomicU32,
    dark_file: &'static str,
    accent_file: &'static str,
}

impl Choice {
    const fn new(dark_file: &'static str, accent_file: &'static str) -> Self {
        Self {
            dark: AtomicBool::new(false),
            accent: AtomicUsize::new(0),
            version: AtomicU32::new(0),
            dark_file,
            accent_file,
        }
    }

    fn palette(&self) -> &'static Palette {
        &palettes()[self.accent()][self.is_dark() as usize]
    }

    fn is_dark(&self) -> bool {
        self.dark.load(Ordering::Relaxed)
    }

    fn accent(&self) -> usize {
        self.accent.load(Ordering::Relaxed)
    }

    fn version(&self) -> u32 {
        self.version.load(Ordering::Relaxed)
    }

    fn load(&self, default_dark: bool, default_accent: usize) {
        let dark = match std::fs::read_to_string(setting_path(self.dark_file))
            .as_deref()
            .map(str::trim)
        {
            Ok("dark") => true,
            Ok("light") => false,
            _ => default_dark,
        };

        self.dark.store(dark, Ordering::Relaxed);

        let accent = std::fs::read_to_string(setting_path(self.accent_file))
            .ok()
            .and_then(|text| {
                ACCENTS
                    .iter()
                    .position(|(name, _)| name.eq_ignore_ascii_case(text.trim()))
            })
            .unwrap_or(default_accent);

        self.accent.store(accent, Ordering::Relaxed);
    }

    fn set_dark(&self, dark: bool) {
        self.dark.store(dark, Ordering::Relaxed);
        self.version.fetch_add(1, Ordering::Relaxed);
        save(self.dark_file, if dark { "dark" } else { "light" });
    }

    fn set_accent(&self, index: usize) {
        let index = index.min(ACCENTS.len() - 1);
        self.accent.store(index, Ordering::Relaxed);
        self.version.fetch_add(1, Ordering::Relaxed);
        save(self.accent_file, &ACCENTS[index].0.to_lowercase());
    }
}

static APP: Choice = Choice::new("theme", "accent");
static OVERLAY: Choice = Choice::new("overlay-theme", "overlay-accent");

pub const ACCENTS: [(&str, f32); 7] = [
    ("Indigo", 0.),
    ("Violet", 305.),
    ("Pink", 350.),
    ("Red", 25.),
    ("Green", 150.),
    ("Teal", 195.),
    ("Blue", 250.),
];

fn palettes() -> &'static [[Palette; 2]] {
    static PALETTES: OnceLock<Vec<[Palette; 2]>> = OnceLock::new();

    PALETTES.get_or_init(|| {
        let base = Oklch::from_rgb(LIGHT.primary).hue;

        ACCENTS
            .iter()
            .enumerate()
            .map(|(index, &(_, hue))| {
                if index == 0 {
                    [LIGHT, DARK]
                } else {
                    [rotate(&LIGHT, hue - base), rotate(&DARK, hue - base)]
                }
            })
            .collect()
    })
}

fn rotate(palette: &Palette, degrees: f32) -> Palette {
    let turn = |color: u32| Oklch::from_rgb(color).turned(degrees).to_rgb();

    Palette {
        bg: turn(palette.bg),
        panel: turn(palette.panel),
        panel_hover: turn(palette.panel_hover),
        secondary: turn(palette.secondary),
        line: turn(palette.line),
        text: turn(palette.text),
        text_2: turn(palette.text_2),
        text_3: turn(palette.text_3),
        primary: turn(palette.primary),
        primary_text: turn(palette.primary_text),
        accent: turn(palette.accent),
        on_primary: turn(palette.on_primary),
        ..*palette
    }
}

pub fn palette() -> &'static Palette {
    APP.palette()
}

pub fn overlay() -> &'static Palette {
    OVERLAY.palette()
}

pub fn accent_swatch(index: usize, dark: bool) -> u32 {
    palettes()[index][dark as usize].primary
}

pub fn is_dark() -> bool {
    APP.is_dark()
}

pub fn accent() -> usize {
    APP.accent()
}

pub fn version() -> u32 {
    APP.version()
}

pub fn overlay_is_dark() -> bool {
    OVERLAY.is_dark()
}

pub fn overlay_accent() -> usize {
    OVERLAY.accent()
}

pub fn overlay_version() -> u32 {
    OVERLAY.version()
}

fn setting_path(name: &str) -> PathBuf {
    std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_default()
        .join("uct")
        .join(name)
}

fn save(name: &str, contents: &str) {
    let path = setting_path(name);

    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }

    let _ = std::fs::write(path, contents);
}

pub fn load(system_dark: bool) {
    APP.load(system_dark, 0);
    OVERLAY.load(APP.is_dark(), APP.accent());
}

pub fn set_dark(dark: bool) {
    APP.set_dark(dark);
}

pub fn set_accent(index: usize) {
    APP.set_accent(index);
}

pub fn set_overlay_dark(dark: bool) {
    OVERLAY.set_dark(dark);
}

pub fn set_overlay_accent(index: usize) {
    OVERLAY.set_accent(index);
}

struct Oklch {
    lightness: f32,
    chroma: f32,
    hue: f32,
}

impl Oklch {
    fn from_rgb(color: u32) -> Self {
        let channel = |shift: u32| {
            let value = ((color >> shift) & 0xff) as f32 / 255.;

            if value <= 0.04045 {
                value / 12.92
            } else {
                ((value + 0.055) / 1.055).powf(2.4)
            }
        };

        let (r, g, b) = (channel(16), channel(8), channel(0));
        let l = (0.41222147 * r + 0.53633255 * g + 0.05144599 * b).cbrt();
        let m = (0.2119035 * r + 0.6806995 * g + 0.10739696 * b).cbrt();
        let s = (0.08830246 * r + 0.28171885 * g + 0.6299787 * b).cbrt();
        let lightness = 0.21045426 * l + 0.7936178 * m - 0.004072047 * s;
        let a = 1.9779985 * l - 2.4285922 * m + 0.4505937 * s;
        let b = 0.025904037 * l + 0.78277177 * m - 0.80867577 * s;

        Self {
            lightness,
            chroma: a.hypot(b),
            hue: b.atan2(a).to_degrees().rem_euclid(360.),
        }
    }

    fn turned(self, degrees: f32) -> Self {
        Self {
            hue: (self.hue + degrees).rem_euclid(360.),
            ..self
        }
    }

    fn linear(&self, chroma: f32) -> [f32; 3] {
        let (sin, cos) = self.hue.to_radians().sin_cos();
        let (a, b) = (chroma * cos, chroma * sin);

        let l = (self.lightness + 0.39633778 * a + 0.21580376 * b).powi(3);
        let m = (self.lightness - 0.105561346 * a - 0.06385417 * b).powi(3);
        let s = (self.lightness - 0.08948418 * a - 1.2914855 * b).powi(3);

        [
            4.0767417 * l - 3.3077116 * m + 0.23096994 * s,
            -1.268438 * l + 2.6097574 * m - 0.34131938 * s,
            -0.0041960863 * l - 0.7034186 * m + 1.7076147 * s,
        ]
    }

    fn to_rgb(&self) -> u32 {
        let fits = |rgb: [f32; 3]| rgb.iter().all(|value| (-0.0005..=1.0005).contains(value));
        let mut chroma = self.chroma;

        if !fits(self.linear(chroma)) {
            let (mut lo, mut hi) = (0., self.chroma);

            for _ in 0..24 {
                let mid = (lo + hi) / 2.;

                if fits(self.linear(mid)) {
                    lo = mid;
                } else {
                    hi = mid;
                }
            }

            chroma = lo;
        }

        self.linear(chroma).iter().fold(0, |out, &value| {
            let clamped = value.clamp(0., 1.);
            let encoded = if clamped <= 0.0031308 {
                clamped * 12.92
            } else {
                1.055 * clamped.powf(1. / 2.4) - 0.055
            };

            (out << 8) | (encoded * 255.).round() as u32
        })
    }
}

impl Palette {
    pub fn role(&self, job: u8) -> u32 {
        match job_role(job) {
            Role::Tank => self.tank,
            Role::Healer => self.healer,
            Role::Dps => self.dps,
        }
    }
}

pub fn role(job: u8) -> u32 {
    palette().role(job)
}

pub fn alpha(color: u32, opacity: u8) -> Rgba {
    gpui::rgba((color << 8) | opacity as u32)
}

pub fn to_rgba(color: u32) -> Rgba {
    rgb(color)
}

pub fn numbers(weight: FontWeight) -> Font {
    let mut base_font = font("Quicksand");
    base_font.features = FontFeatures(Arc::new(vec![("tnum".into(), 1)]));
    base_font.weight = weight;
    base_font
}

macro_rules! job_icons {
    ($($n:literal),*) => {
        [$(include_bytes!(concat!("../assets/jobs/621", $n, ".webp")).as_slice()),*]
    };
}

macro_rules! sign_icons {
    ($($n:literal),*) => {
        [$(include_bytes!(concat!("../assets/signs/0612", $n, ".png")).as_slice()),*]
    };
}

pub fn sign_icon(sign: u8) -> Option<Arc<Image>> {
    static ICONS: OnceLock<Vec<Arc<Image>>> = OnceLock::new();

    let icons = ICONS.get_or_init(|| {
        sign_icons!(
            "01", "02", "03", "04", "05", "11", "12", "13", "21", "22", "31", "32", "33", "34",
            "06", "07", "08"
        )
        .iter()
        .map(|bytes| Arc::new(Image::from_bytes(ImageFormat::Png, bytes.to_vec())))
        .collect()
    });

    icons.get(sign as usize).cloned()
}

pub fn app_icon_text() -> Arc<Image> {
    static ICON: OnceLock<Arc<Image>> = OnceLock::new();

    ICON.get_or_init(|| {
        let bytes = include_bytes!("../assets/misc/titlebar_text.png");
        Arc::new(Image::from_bytes(ImageFormat::Png, bytes.to_vec()))
    })
    .clone()
}

pub fn job_icon(job: u8) -> Option<Arc<Image>> {
    static ICONS: OnceLock<Vec<Arc<Image>>> = OnceLock::new();

    let icons = ICONS.get_or_init(|| {
        job_icons!(
            "01", "02", "03", "04", "05", "06", "07", "08", "09", "10", "11", "12", "13", "14",
            "15", "16", "17", "18", "19", "20", "21", "22", "23", "24", "25", "26", "27", "28",
            "29", "30", "31", "32", "33", "34", "35", "36", "37", "38", "39", "40", "41", "42"
        )
        .iter()
        .map(|bytes| Arc::new(Image::from_bytes(ImageFormat::Webp, bytes.to_vec())))
        .collect()
    });

    icons.get((job as usize).checked_sub(1)?).cloned()
}

pub fn short(value: f64) -> String {
    if value >= 1000000.0 {
        format!("{:.2}M", value / 1000000.0)
    } else if value >= 10000.0 {
        format!("{:.1}k", value / 1000.0)
    } else {
        format!("{value:.0}")
    }
}

pub fn grouped(value: f64) -> String {
    let digits = format!("{:.0}", value.max(0.0));
    let mut out = String::new();

    for (index, ch) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index) % 3 == 0 {
            out.push(',');
        }
        out.push(ch);
    }

    out
}

pub fn clock(secs: u64) -> String {
    format!("{}:{:02}", secs / 60, secs % 60)
}
