use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use gpui::{
    AnyElement, Context, FontWeight, IntoElement, MouseButton, Render, Size, Window, div, img,
    prelude::*, px, relative, size,
};
use uct_shared::{HookStatus, Layout, Mapping};
use windows::Win32::System::SystemInformation::GetTickCount64;

use crate::bars::{self, BarRow, bar_row};
use crate::meter::{Meter, Row, Snapshot};
use crate::settings;
use crate::theme::{self, alpha, numbers, short, to_rgba};

pub struct MeterView {
    meter: Arc<Mutex<Meter>>,
    mapping: Arc<Mapping>,
    snapshot: Snapshot,
    locked: bool,
    theme: u32,
    style: Layout,
}

impl MeterView {
    pub fn new(
        meter: Arc<Mutex<Meter>>,
        mapping: Arc<Mapping>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(250))
                    .await;
                if this
                    .update_in(cx, |view, window, cx| view.tick(window, cx))
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();

        mapping.header().locked.store(0, Ordering::Release);
        mapping.header().hidden.store(0, Ordering::Release);

        let mut view = Self {
            meter,
            mapping,
            snapshot: Snapshot::default(),
            locked: false,
            theme: theme::overlay_version(),
            style: Layout::Panel,
        };

        view.sync_layout(window);
        view
    }

    fn sync_layout(&mut self, window: &mut Window) {
        let header = self.mapping.header();
        let style = settings::overlay_style();
        self.style = style;

        header.layout.store(style as u32, Ordering::Release);
        let scale = window.scale_factor();

        let (wanted, drag_height): (Size<f32>, f32) = if style != Layout::Panel {
            let bb_width = match header.bb_width.load(Ordering::Acquire) {
                0 => 1920,
                width => width,
            };

            (size(bb_width as f32 / scale, 28.), 0.)
        } else {
            let extra = self.snapshot.rows.len().clamp(8, 24) - 8;
            let height = 250. + extra as f32 * bars::OVERLAY.height;
            (size(300., height), 24. * scale)
        };

        header
            .drag_height
            .store(drag_height as u32, Ordering::Release);
        let current = window.viewport_size();

        if (f32::from(current.width) - wanted.width).abs() >= 1.
            || (f32::from(current.height) - wanted.height).abs() >= 1.
        {
            window.resize(size(px(wanted.width), px(wanted.height)));
        }
    }

    fn tick(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mapping = self.mapping.clone();
        let header = mapping.header();

        header
            .heartbeat_ms
            .store(unsafe { GetTickCount64() }, Ordering::Release);
        settings::save_position(header);

        let snapshot = self.meter.lock().unwrap().snapshot();

        if snapshot != self.snapshot {
            self.snapshot = snapshot;
            cx.notify();
        }

        let style = self.style;
        self.sync_layout(window);

        if self.style != style {
            cx.notify();
        }

        if HookStatus::from_u32(header.hook_status.load(Ordering::Acquire)) == HookStatus::Hooked {
            cx.notify();
        }

        let locked = header.locked.load(Ordering::Acquire) != 0;

        if locked != self.locked {
            self.locked = locked;
            cx.notify();
        }

        if theme::overlay_version() != self.theme {
            self.theme = theme::overlay_version();
            cx.notify();
        }
    }

    fn set_locked(&mut self, locked: bool, cx: &mut Context<Self>) {
        self.locked = locked;
        self.mapping
            .header()
            .locked
            .store(locked as u32, Ordering::Release);

        cx.notify();
    }
}

impl Render for MeterView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let body = if self.style != Layout::Panel {
            self.bar(f32::from(window.viewport_size().width))
        } else {
            self.panel()
        };

        body.on_mouse_down(
            MouseButton::Right,
            cx.listener(|view, _, _, cx| view.set_locked(true, cx)),
        )
    }
}

impl MeterView {
    fn outline(&self) -> gpui::Rgba {
        if self.locked {
            alpha(theme::overlay().line, 0xff)
        } else {
            alpha(theme::overlay().primary_text, 0xff)
        }
    }

    fn title_and_timer(&self) -> (String, String) {
        let snap = &self.snapshot;
        let title = if snap.zone.is_empty() {
            "uct".to_string()
        } else {
            snap.zone.clone()
        };

        let timer = format!("{}:{:02}", snap.duration_secs / 60, snap.duration_secs % 60);
        (title, timer)
    }

    fn status(&self) -> String {
        self.snapshot.status.trim_start_matches(", ").to_string()
    }

    fn panel(&self) -> gpui::Div {
        let snap = &self.snapshot;
        let lines = &snap.rows;
        let total: u64 = lines.iter().map(|row| row.damage).sum();
        let effective = |name: &str, job: u8| {
            snap.heal_rows
                .iter()
                .find(|heal_row| heal_row.name == name && heal_row.job == job)
                .map(|heal_row| heal_row.effective)
        };

        let top = lines.first().map(|row| row.damage).unwrap_or(1).max(1) as f32;
        let top_heal = snap
            .heal_rows
            .iter()
            .map(|heal_row| heal_row.effective)
            .max()
            .unwrap_or(1)
            .max(1) as f32;

        let (title, timer) = self.title_and_timer();

        let header = div()
            .flex()
            .items_center()
            .gap_2()
            .px(px(10.))
            .h(px(24.))
            .flex_none()
            .bg(alpha(theme::overlay().secondary, 0xc0))
            .border_b_1()
            .border_color(alpha(theme::overlay().line, 0xff))
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .truncate()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(to_rgba(theme::overlay().text))
                    .child(title),
            )
            .child(
                div()
                    .font(numbers(FontWeight::NORMAL))
                    .text_color(to_rgba(if snap.active {
                        theme::overlay().text
                    } else {
                        theme::overlay().text_3
                    }))
                    .child(timer),
            )
            .when(total > 0, |element| {
                element.child(
                    div()
                        .font(numbers(FontWeight::SEMIBOLD))
                        .text_color(to_rgba(theme::overlay().primary_text))
                        .child(short(total as f64)),
                )
            });

        let rows = visible(lines, 24).map(|row| {
            let healed = effective(&row.name, row.job);

            bar_row(
                BarRow {
                    job: row.job,
                    name: row.name.clone(),
                    is_you: row.is_you,
                    damage: row.damage as f32 / top,
                    healing: healed.map(|healed_amount| {
                        (healed_amount as f32 / top_heal, short(healed_amount as f64))
                    }),
                    values: vec![(short(row.damage as f64), 46.)],
                },
                &bars::OVERLAY,
                theme::overlay(),
            )
        });

        let empty = lines.is_empty();
        let status = self.status();

        div()
            .size_full()
            .flex()
            .flex_col()
            .overflow_hidden()
            .bg(alpha(theme::overlay().bg, 0xe0))
            .font_family("Quicksand")
            .text_size(px(12.))
            .text_color(to_rgba(theme::overlay().text))
            .border_1()
            .border_color(self.outline())
            .child(header)
            .children(rows)
            .when(empty, |element| {
                element.child(
                    div()
                        .px(px(10.))
                        .py_2()
                        .text_size(px(11.))
                        .text_color(to_rgba(theme::overlay().text_3))
                        .child(if status.is_empty() {
                            "Waiting for combat...".to_string()
                        } else {
                            status.clone()
                        }),
                )
            })
            .when(self.locked && !empty && !status.is_empty(), |element| {
                element.child(
                    div()
                        .px(px(10.))
                        .pt_1()
                        .text_size(px(10.))
                        .text_color(to_rgba(theme::overlay().text_3))
                        .child(status.clone()),
                )
            })
    }

    fn bar(&self, width: f32) -> gpui::Div {
        let snap = &self.snapshot;
        let palette = theme::overlay();
        let total: u64 = snap.rows.iter().map(|row| row.damage).sum();
        let top = snap.rows.first().map(|row| row.damage).unwrap_or(1).max(1) as f32;
        let top_heal = snap
            .heal_rows
            .iter()
            .map(|heal_row| heal_row.effective)
            .max()
            .unwrap_or(1)
            .max(1) as f32;

        let (title, timer) = self.title_and_timer();
        let cell_width = ((width - 190.) / 8 as f32).max(0.);

        let info = div()
            .flex_none()
            .w(px(190.))
            .h_full()
            .flex()
            .items_center()
            .gap_2()
            .px(px(10.))
            .bg(alpha(palette.secondary, 0xc0))
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .truncate()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(title),
            )
            .child(
                div()
                    .font(numbers(FontWeight::NORMAL))
                    .text_color(to_rgba(if snap.active {
                        palette.text
                    } else {
                        palette.text_3
                    }))
                    .child(timer),
            )
            .when(total > 0, |element| {
                element.child(
                    div()
                        .font(numbers(FontWeight::SEMIBOLD))
                        .text_color(to_rgba(palette.primary_text))
                        .child(short(total as f64)),
                )
            });

        let cells = visible(&snap.rows, 8).map(|row| {
            let healed = snap
                .heal_rows
                .iter()
                .find(|heal_row| heal_row.name == row.name && heal_row.job == row.job)
                .map(|heal_row| heal_row.effective);
            bar_cell(
                BarRow {
                    job: row.job,
                    name: row.name.clone(),
                    is_you: row.is_you,
                    damage: row.damage as f32 / top,
                    healing: healed.map(|healed_amount| {
                        (healed_amount as f32 / top_heal, short(healed_amount as f64))
                    }),
                    values: vec![(short(row.damage as f64), 0.)],
                },
                cell_width,
            )
        });

        let status = self.status();
        div()
            .size_full()
            .flex()
            .overflow_hidden()
            .bg(alpha(palette.bg, 0xe0))
            .font_family("Quicksand")
            .text_size(px(12.))
            .text_color(to_rgba(palette.text))
            .child(info)
            .children(cells)
            .when(snap.rows.is_empty(), |element| {
                element.child(
                    div()
                        .flex_1()
                        .min_w(px(0.))
                        .h_full()
                        .flex()
                        .items_center()
                        .px(px(10.))
                        .truncate()
                        .text_size(px(11.))
                        .text_color(to_rgba(palette.text_3))
                        .child(if status.is_empty() {
                            "Waiting for combat...".to_string()
                        } else {
                            status
                        }),
                )
            })
    }
}

fn visible(rows: &[Row], limit: usize) -> impl Iterator<Item = &Row> {
    let you = rows.iter().skip(limit).find(|row| row.is_you);
    let top = if you.is_some() { limit - 1 } else { limit };
    rows.iter().take(top).chain(you)
}

fn bar_cell(row: BarRow, width: f32) -> AnyElement {
    let palette = theme::overlay();
    let color = palette.role(row.job);
    let heal_bar = bars::OVERLAY.heal_bar;
    let icon = bars::OVERLAY.icon;

    div()
        .relative()
        .flex_none()
        .w(px(width))
        .h_full()
        .border_l_1()
        .border_color(to_rgba(palette.line))
        .child(
            div()
                .absolute()
                .top_0()
                .left_0()
                .bottom(px(heal_bar))
                .w(relative(row.damage.clamp(0.0, 1.0)))
                .bg(alpha(color, palette.bar_alpha))
                .border_l_2()
                .border_color(to_rgba(color)),
        )
        .when_some(row.healing.as_ref(), |element, (fraction, _)| {
            element.child(
                div()
                    .absolute()
                    .bottom_0()
                    .left_0()
                    .h(px(heal_bar))
                    .w(relative(fraction.clamp(0.0, 1.0)))
                    .bg(to_rgba(palette.heal)),
            )
        })
        .child(
            div()
                .relative()
                .size_full()
                .flex()
                .items_center()
                .gap(px(6.))
                .pl(px(6.))
                .pr(px(8.))
                .child(match theme::job_icon(row.job) {
                    Some(icon_image) => img(icon_image)
                        .flex_none()
                        .size(px(icon))
                        .into_any_element(),
                    None => div().flex_none().size(px(icon)).into_any_element(),
                })
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.))
                        .truncate()
                        .text_color(to_rgba(if row.is_you {
                            palette.primary_text
                        } else {
                            palette.text
                        }))
                        .child(row.name),
                )
                .when_some(row.healing.map(|(_, text)| text), |element, text| {
                    element.child(
                        div()
                            .flex_none()
                            .font(numbers(FontWeight::NORMAL))
                            .text_color(to_rgba(palette.heal))
                            .child(text),
                    )
                })
                .children(row.values.into_iter().next().map(|(text, _)| {
                    div()
                        .flex_none()
                        .font(numbers(FontWeight::SEMIBOLD))
                        .child(text)
                })),
        )
        .into_any_element()
}
