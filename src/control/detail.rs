use gpui::{Context, FontWeight, IntoElement, Window, div, img, prelude::*, px};

use crate::bars::{self, BarRow, bar_row};
use crate::cooldowns;
use crate::theme::{self, clock, grouped, numbers, short, to_rgba};
use crate::time_text::{day_label, offset, seconds, today};
use crate::widgets::{cell, figure, number_cell, section, table_row};

use super::ControlView;
use super::list::zone_name;
use super::timeline::Group;

const COLUMNS: [(&str, f32); 4] = [
    ("Healing", 100.),
    ("Damage", 100.),
    ("DPS", 76.),
    ("%", 60.),
];

const DEATH_COLUMNS: [(&str, f32); 3] = [("Time", 52.), ("Killed By", 0.), ("Source", 180.)];
const ABC_COLUMNS: [(&str, f32); 4] = [
    ("", 0.),
    ("Idle Time", 90.),
    ("Longest Gap", 100.),
    ("Uptime", 80.),
];
const HELD_COLUMNS: [(&str, f32); 4] = [
    ("Ability", 0.),
    ("Uses", 60.),
    ("Held", 80.),
    ("Missed Uses", 100.),
];
const DOT_COLUMNS: [(&str, f32); 2] = [("DoT", 0.), ("Uptime", 80.)];

impl ControlView {
    pub fn detail(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let pane = div()
            .id("detail")
            .flex_1()
            .min_w(px(0.))
            .h_full()
            .flex()
            .flex_col()
            .overflow_y_hidden()
            .track_scroll(&self.detail_scroll.handle)
            .on_scroll_wheel(cx.listener(|view, event, window, cx| {
                if view.detail_scroll.wheel(event, window) {
                    cx.notify();
                }
            }));

        let Some(snap) = self.shown() else {
            return pane.children(self.shown_past().map(|past| {
                div()
                    .px_6()
                    .pt_6()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .truncate()
                            .text_size(px(24.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(zone_name(&past.summary.zone)),
                    )
                    .child(div().text_color(to_rgba(theme::palette().text_3)).child(
                        if self.loading.is_some() {
                            "Loading the encounter from its log."
                        } else {
                            "The encounter couldn't be read from its log."
                        },
                    ))
            }));
        };

        let total: u64 = snap.rows.iter().map(|row| row.damage).sum();
        let date = snap.started.get(..10).unwrap_or("");
        let time = snap.started.get(11..16).unwrap_or("");

        let mut meta = vec![
            format!("{} {time}", day_label(date, today())),
            clock(snap.duration_secs),
        ];

        if snap.cleared {
            meta.push("Cleared".into());
        }

        let title = div()
            .px_6()
            .pt_6()
            .pb_4()
            .flex()
            .items_end()
            .gap_6()
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .truncate()
                            .text_size(px(24.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(zone_name(&snap.zone)),
                    )
                    .child(
                        div()
                            .text_color(to_rgba(theme::palette().text_2))
                            .child(meta.join("  ·  ")),
                    ),
            )
            .child(figure("Damage", short(total as f64)))
            .child(figure("DPS", grouped(snap.total_dps)));

        let top = snap.rows.first().map_or(1, |row| row.damage).max(1) as f32;
        let top_heal = snap.heal_rows.first().map_or(1, |row| row.effective).max(1) as f32;

        let rows = snap.rows.iter().map(|row| {
            let healed = snap
                .heal_rows
                .iter()
                .find(|heal_row| heal_row.name == row.name && heal_row.job == row.job)
                .map(|heal_row| heal_row.effective);

            bar_row(
                BarRow {
                    job: row.job,
                    name: row.name.clone(),
                    is_you: row.is_you,
                    damage: row.damage as f32 / top,
                    healing: healed.map(|healed_amount| {
                        (
                            healed_amount as f32 / top_heal,
                            grouped(healed_amount as f64),
                        )
                    }),
                    values: vec![
                        (grouped(row.damage as f64), COLUMNS[1].1),
                        (grouped(row.dps), COLUMNS[2].1),
                        (
                            format!("{:.1}%", row.damage as f64 * 100.0 / total.max(1) as f64),
                            COLUMNS[3].1,
                        ),
                    ],
                },
                &bars::WINDOW,
                theme::palette(),
            )
        });

        let header =
            div()
                .flex()
                .items_center()
                .gap(px(bars::WINDOW.pad))
                .px(px(bars::WINDOW.pad))
                .pb_2()
                .text_size(px(11.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(to_rgba(theme::palette().text_3))
                .child(div().flex_1().child("Player"))
                .children(COLUMNS.iter().map(|(label, width)| {
                    div().flex_none().w(px(*width)).text_right().child(*label)
                }));

        let deaths = snap.deaths.iter().map(|death| {
            let killed_by = match (death.ability.is_empty(), death.amount) {
                (true, _) => String::new(),
                (false, 0) => death.ability.clone(),
                (false, amount) => format!("{} ({})", death.ability, grouped(amount as f64)),
            };

            table_row(death.job, &death.name, death.is_you)
                .child(
                    cell(DEATH_COLUMNS[0].1, offset(death.secs)).font(numbers(FontWeight::NORMAL)),
                )
                .child(cell(DEATH_COLUMNS[1].1, killed_by))
                .child(
                    cell(DEATH_COLUMNS[2].1, death.source.clone())
                        .text_color(to_rgba(theme::palette().text_2)),
                )
        });

        let abc = snap.abc.iter().map(|row| {
            table_row(row.job, &row.name, row.is_self)
                .child(cell(ABC_COLUMNS[0].1, ""))
                .child(number_cell(ABC_COLUMNS[1].1, seconds(row.idle_secs)))
                .child(number_cell(ABC_COLUMNS[2].1, seconds(row.longest_secs)))
                .child(number_cell(
                    ABC_COLUMNS[3].1,
                    format!("{:.1}%", row.uptime * 100.),
                ))
        });

        let dots = snap.dots.iter().map(|row| {
            table_row(row.job, &row.name, row.is_self)
                .child(cell(DOT_COLUMNS[0].1, row.dot.clone()))
                .child(number_cell(
                    DOT_COLUMNS[1].1,
                    format!("{:.1}%", row.uptime * 100.),
                ))
        });

        let held = snap.held.iter().map(|row| {
            let icon = cooldowns::lookup(&row.ability).map(|cd| cd.icon());

            table_row(row.job, &row.name, row.is_self)
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.))
                        .flex()
                        .items_center()
                        .gap(px(bars::WINDOW.pad))
                        .children(icon.map(|icon_image| {
                            img(icon_image).flex_none().size(px(bars::WINDOW.icon))
                        }))
                        .child(div().min_w(px(0.)).truncate().child(row.ability.clone())),
                )
                .child(number_cell(HELD_COLUMNS[1].1, row.uses.to_string()))
                .child(number_cell(HELD_COLUMNS[2].1, seconds(row.held_secs)))
                .child(number_cell(HELD_COLUMNS[3].1, row.missed.to_string()))
        });

        pane.child(title)
            .child(
                div()
                    .px_6()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(header)
                    .children(rows),
            )
            .child(section(
                "Deaths",
                snap.deaths.len(),
                "No deaths.",
                &DEATH_COLUMNS,
                deaths.map(IntoElement::into_any_element).collect(),
            ))
            .child(section(
                "Always Be Casting",
                0,
                "No weaponskills or spells were used.",
                &ABC_COLUMNS,
                abc.map(IntoElement::into_any_element).collect(),
            ))
            .child(section(
                "DoT Uptime",
                0,
                "No damage over time effects were applied.",
                &DOT_COLUMNS,
                dots.map(IntoElement::into_any_element).collect(),
            ))
            .child(section(
                "Abilities on Cooldown",
                0,
                "No damage cooldowns were used.",
                &HELD_COLUMNS,
                held.map(IntoElement::into_any_element).collect(),
            ))
            .children(self.replay.clone().map(|replay| {
                div()
                    .px_6()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .pt_8()
                            .pb_3()
                            .text_size(px(16.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("Positions"),
                    )
                    .child(replay)
            }))
            .child(self.cooldown_timeline(snap, Group::Damage, window, cx))
            .child(self.cooldown_timeline(snap, Group::Healing, window, cx))
            .child(div().flex_none().h_6())
    }
}
