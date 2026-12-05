use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, Ordering};

use uct_shared::{Header, Layout};

use gpui::{Context, FontWeight, IntoElement, SharedString, div, prelude::*, px};

use crate::control::ControlView;
use crate::install;
use crate::theme::{self, alpha, to_rgba};
use crate::update;
use crate::widgets::text_button;

static AUTO_INJECT: AtomicBool = AtomicBool::new(false);
static OVERLAY_STYLE: AtomicU32 = AtomicU32::new(Layout::Panel as u32);
static HIDE_PARTIAL: AtomicBool = AtomicBool::new(true);
static HIDE_OPEN_WORLD: AtomicBool = AtomicBool::new(true);

fn settings_path(name: &str) -> PathBuf {
    std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_default()
        .join("uct")
        .join(name)
}

fn save(path: PathBuf, contents: &str) {
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }

    let _ = std::fs::write(path, contents);
}

fn overlay_style_path() -> PathBuf {
    settings_path("overlay_style")
}

fn load_flag(name: &str, default: bool) -> bool {
    std::fs::read_to_string(settings_path(name)).map_or(default, |text| text.trim() == "on")
}

fn save_flag(name: &str, on: bool) {
    save(settings_path(name), if on { "on" } else { "off" });
}

pub fn load() {
    AUTO_INJECT.store(load_flag("auto_inject", false), Ordering::Relaxed);
    HIDE_PARTIAL.store(load_flag("hide_partial", true), Ordering::Relaxed);
    HIDE_OPEN_WORLD.store(load_flag("hide_open_world", true), Ordering::Relaxed);

    let saved = std::fs::read_to_string(overlay_style_path()).unwrap_or_default();
    let style = STYLE_NAMES
        .iter()
        .position(|name| *name == saved.trim())
        .unwrap_or(0);

    OVERLAY_STYLE.store(style as u32, Ordering::Relaxed);
}

pub fn overlay_style() -> Layout {
    Layout::from_u32(OVERLAY_STYLE.load(Ordering::Relaxed))
}

const STYLE_NAMES: [&str; 3] = ["panel", "top bar", "bottom bar"];

pub fn set_overlay_style(index: usize) {
    let index = index.min(STYLE_NAMES.len() - 1);
    OVERLAY_STYLE.store(index as u32, Ordering::Relaxed);
    save(overlay_style_path(), STYLE_NAMES[index]);
}

pub fn auto_inject() -> bool {
    AUTO_INJECT.load(Ordering::Relaxed)
}

pub fn set_auto_inject(on: bool) {
    AUTO_INJECT.store(on, Ordering::Relaxed);
    save_flag("auto_inject", on);
}

pub fn hide_partial() -> bool {
    HIDE_PARTIAL.load(Ordering::Relaxed)
}

pub fn set_hide_partial(on: bool) {
    HIDE_PARTIAL.store(on, Ordering::Relaxed);
    save_flag("hide_partial", on);
}

pub fn hide_open_world() -> bool {
    HIDE_OPEN_WORLD.load(Ordering::Relaxed)
}

pub fn set_hide_open_world(on: bool) {
    HIDE_OPEN_WORLD.store(on, Ordering::Relaxed);
    save_flag("hide_open_world", on);
}

static SAVED_X: AtomicI32 = AtomicI32::new(0);
static SAVED_Y: AtomicI32 = AtomicI32::new(0);

fn position_path() -> PathBuf {
    settings_path("overlay_position")
}

pub fn load_position(header: &Header) {
    let saved = std::fs::read_to_string(position_path())
        .ok()
        .and_then(|text| {
            let (x, y) = text.trim().split_once(',')?;
            Some((x.trim().parse().ok()?, y.trim().parse().ok()?))
        });

    let (x, y) = saved.unwrap_or((80, 200));
    SAVED_X.store(x, Ordering::Relaxed);
    SAVED_Y.store(y, Ordering::Relaxed);
    header.pos_x.store(x, Ordering::Release);
    header.pos_y.store(y, Ordering::Release);
}

pub fn save_position(header: &Header) {
    let x = header.pos_x.load(Ordering::Acquire);
    let y = header.pos_y.load(Ordering::Acquire);

    if x == SAVED_X.load(Ordering::Relaxed) && y == SAVED_Y.load(Ordering::Relaxed) {
        return;
    }

    SAVED_X.store(x, Ordering::Relaxed);
    SAVED_Y.store(y, Ordering::Relaxed);
    save(position_path(), &format!("{x},{y}"));
}

pub fn reset_position(header: &Header) {
    header.pos_x.store(80, Ordering::Release);
    header.pos_y.store(200, Ordering::Release);
    save_position(header);
}

pub fn panel(
    install: Option<install::Status>,
    install_error: Option<String>,
    locked: bool,
    hidden: bool,
    reloading: Option<bool>,
    cx: &mut Context<ControlView>,
) -> impl IntoElement {
    let palette = theme::palette();

    let hook_row = reloading.map(|reloading| {
        let button = text_button(
            "reload-hook",
            if reloading { "Reloading" } else { "Reload" },
            false,
        );

        div()
            .flex()
            .items_center()
            .gap_3()
            .child(
                div()
                    .w(px(100.))
                    .flex_none()
                    .text_color(to_rgba(palette.text_3))
                    .child("Hook"),
            )
            .child(if reloading {
                button.opacity(0.4).cursor_default()
            } else {
                button.on_click(cx.listener(|view, _, _, cx| view.reload(cx)))
            })
    });
    div()
        .id("settings")
        .flex_none()
        .px_6()
        .pt_5()
        .pb_6()
        .flex()
        .flex_col()
        .gap_4()
        .child(
            div()
                .text_size(px(22.))
                .font_weight(FontWeight::SEMIBOLD)
                .child("Settings"),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .gap_3()
                .child(choice_row(
                    "Theme",
                    "theme",
                    &["Light", "Dark"],
                    theme::is_dark() as usize,
                    None,
                    cx,
                    |index| theme::set_dark(index == 1),
                ))
                .child(choice_row(
                    "Colour",
                    "accent",
                    &theme::ACCENTS.map(|(name, _)| name),
                    theme::accent(),
                    Some(theme::is_dark()),
                    cx,
                    theme::set_accent,
                ))
                .child(choice_row(
                    "Overlay theme",
                    "overlay-theme",
                    &["Light", "Dark"],
                    theme::overlay_is_dark() as usize,
                    None,
                    cx,
                    |index| theme::set_overlay_dark(index == 1),
                ))
                .child(choice_row(
                    "Overlay colour",
                    "overlay-accent",
                    &theme::ACCENTS.map(|(name, _)| name),
                    theme::overlay_accent(),
                    Some(theme::overlay_is_dark()),
                    cx,
                    theme::set_overlay_accent,
                ))
                .child(choice_row(
                    "Overlay style",
                    "overlay-style",
                    &["Panel", "Top bar", "Bottom bar"],
                    overlay_style() as usize,
                    None,
                    cx,
                    set_overlay_style,
                ))
                .child(choice_row(
                    "Auto inject",
                    "auto-inject",
                    &["Off", "On"],
                    auto_inject() as usize,
                    None,
                    cx,
                    |index| set_auto_inject(index == 1),
                ))
                .child(
                    div()
                        .pl(px(100. + 12.))
                        .text_color(to_rgba(palette.text_3))
                        .child(
                            "Injects uct into the game whenever the game starts while uct is open.",
                        ),
                )
                .child(choice_row(
                    "Partial pulls",
                    "hide-partial",
                    &["Show", "Hide"],
                    hide_partial() as usize,
                    None,
                    cx,
                    |index| set_hide_partial(index == 1),
                ))
                .child(note("Tries to hide accidental pulls."))
                .child(choice_row(
                    "Open world",
                    "hide-open-world",
                    &["Show", "Hide"],
                    hide_open_world() as usize,
                    None,
                    cx,
                    |index| set_hide_open_world(index == 1),
                ))
                .child(note("Hides logs from the open world and field operations."))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_3()
                        .child(
                            div()
                                .w(px(100.))
                                .flex_none()
                                .text_color(to_rgba(palette.text_3))
                                .child("Overlay position"),
                        )
                        .child(text_button("reset-position", "Reset", false).on_click(
                            cx.listener(|view, _, _, cx| view.reset_overlay_position(cx)),
                        ))
                        .child(
                            text_button("lock", if locked { "Unlock" } else { "Lock" }, false)
                                .on_click(cx.listener(|view, _, _, cx| view.toggle_lock(cx))),
                        )
                        .child(
                            text_button("hide", if hidden { "Show" } else { "Hide" }, false)
                                .on_click(cx.listener(|view, _, _, cx| view.toggle_hidden(cx))),
                        ),
                )
                .children(hook_row)
                .children(install.map(|status| recording_row(status, install_error, cx)))
                .child(update_row(cx)),
        )
}

fn update_row(cx: &mut Context<ControlView>) -> impl IntoElement {
    let palette = theme::palette();
    let status = update::status();
    let version = update::version();

    let note = match &status {
        update::Status::NoFeed => {
            format!("Version {version}. Unable to update, no update feed.")
        }
        update::Status::NotInstalled => {
            format!("Version {version}. Unable to update, local build.")
        }
        update::Status::Idle => {
            format!("Version {version}.")
        }
        update::Status::Checking => format!("Version {version}. Checking for updates."),
        update::Status::Downloading(new) => format!("Version {version}. Downloading {new}."),
        update::Status::UpToDate => format!("Version {version}. No updates found"),
        update::Status::Failed(error) => {
            format!("Version {version}. Checking for updates failed: {error}")
        }
        update::Status::Ready(new) => {
            format!("New version {new} downloaded. Restart uct to complete the update.")
        }
    };
    let button = match &status {
        update::Status::NoFeed | update::Status::NotInstalled => None,
        update::Status::Ready(_) => Some(
            text_button("update", "Restart to update", true)
                .on_click(cx.listener(|view, _, _, cx| view.restart_for_update(cx))),
        ),
        update::Status::Checking | update::Status::Downloading(_) => Some(
            text_button("update", "Check now", false)
                .opacity(0.4)
                .cursor_default(),
        ),
        _ => Some(
            text_button("update", "Check now", false).on_click(cx.listener(|_, _, _, cx| {
                update::check_now();
                cx.notify();
            })),
        ),
    };
    div()
        .flex()
        .flex_col()
        .gap_2()
        .pt_2()
        .child(
            div()
                .flex()
                .items_center()
                .gap_3()
                .child(
                    div()
                        .w(px(100.))
                        .flex_none()
                        .text_color(to_rgba(palette.text_3))
                        .child("Updates"),
                )
                .children(button),
        )
        .child(
            div()
                .pl(px(100. + 12.))
                .max_w(px(100. + 12. + 520.))
                .text_color(to_rgba(palette.text_3))
                .child(note),
        )
}

fn recording_row(
    status: install::Status,
    error: Option<String>,
    cx: &mut Context<ControlView>,
) -> impl IntoElement {
    let palette = theme::palette();
    let (button, note) = match &status {
        install::Status::NoGame => (
            None,
            "Game folder not found. Please start the game once while uct is open.".to_string(),
        ),
        install::Status::NotInstalled(_) => (
            Some(("Install", true)),
            "Loads uct's hook when the game starts, so fights are recorded even while uct is closed. Logs recorded this way can only be uploaded through uct.".to_string(),
        ),
        install::Status::Installed { dir, current } => (
            Some(("Remove", false)),
            if *current {
                format!("Installed in {}.", dir.display())
            } else {
                format!(
                    "Installed in {}. outdated, please keep uct open for a moment after closing the game next time!",
                    dir.display()
                )
            },
        ),
        install::Status::Foreign(_) => (
            None,
            "A different application is interfering with installing the hook."
                .to_string(),
        ),
    };
    div()
        .flex()
        .flex_col()
        .gap_2()
        .pt_2()
        .child(
            div()
                .flex()
                .items_center()
                .gap_3()
                .child(
                    div()
                        .w(px(100.))
                        .flex_none()
                        .text_color(to_rgba(palette.text_3))
                        .child("In-game recording"),
                )
                .children(button.map(|(label, install)| {
                    text_button("recording", label, install).on_click(
                        cx.listener(move |view, _, _, cx| view.set_installed(install, cx)),
                    )
                })),
        )
        .child(
            div()
                .pl(px(100. + 12.))
                .max_w(px(100. + 12. + 520.))
                .text_color(to_rgba(palette.text_3))
                .child(note),
        )
        .children(error.map(|error| {
            div()
                .pl(px(100. + 12.))
                .max_w(px(100. + 12. + 520.))
                .text_color(to_rgba(palette.bad))
                .child(error)
        }))
}

fn note(text: &'static str) -> impl IntoElement {
    div()
        .pl(px(100. + 12.))
        .max_w(px(100. + 12. + 520.))
        .text_color(to_rgba(theme::palette().text_3))
        .child(text)
}

fn field_operation(zone: &str) -> bool {
    let zone = zone.to_lowercase();
    let zone = zone.strip_prefix("the ").unwrap_or(&zone);
    [
        "eureka ",
        "bozjan southern front",
        "zadnor",
        "occult crescent",
    ]
    .iter()
    .any(|name| zone.starts_with(name))
}

pub fn listed(summary: &crate::meter::Summary) -> bool {
    !(hide_partial() && summary.incomplete)
        && !(hide_open_world() && (!summary.duty || field_operation(&summary.zone)))
}

fn choice_row(
    label: &'static str,
    id: &'static str,
    choices: &[&'static str],
    selected: usize,
    swatches: Option<bool>,
    cx: &mut Context<ControlView>,
    set: fn(usize),
) -> impl IntoElement {
    let palette = theme::palette();
    let mut buttons = div().flex().flex_wrap().gap_1();

    for (index, choice) in choices.iter().enumerate() {
        let on = index == selected;

        buttons = buttons.child(
            div()
                .id((SharedString::from(id), index))
                .px_3()
                .h(px(28.))
                .flex()
                .items_center()
                .gap_2()
                .rounded(px(2.))
                .cursor_pointer()
                .border_1()
                .border_color(to_rgba(if on { palette.primary } else { palette.line }))
                .bg(if on {
                    alpha(palette.primary, 0x30)
                } else {
                    to_rgba(palette.panel)
                })
                .text_color(to_rgba(if on {
                    palette.primary_text
                } else {
                    palette.text_2
                }))
                .hover(|style| style.bg(to_rgba(theme::palette().panel_hover)))
                .when_some(swatches, |element, dark| {
                    element.child(
                        div()
                            .size(px(10.))
                            .rounded(px(2.))
                            .bg(to_rgba(theme::accent_swatch(index, dark))),
                    )
                })
                .child(*choice)
                .on_click(cx.listener(move |view, _, _, cx| {
                    set(index);
                    view.settings_changed(cx);
                })),
        );
    }
    div()
        .flex()
        .items_center()
        .gap_3()
        .child(
            div()
                .w(px(100.))
                .flex_none()
                .text_color(to_rgba(palette.text_3))
                .child(label),
        )
        .child(buttons)
}
