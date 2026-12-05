use gpui::{AnyElement, Context, FontWeight, IntoElement, div, img, prelude::*, px};

use crate::meter::{Snapshot, Summary};
use crate::settings;
use crate::theme::{self, alpha, clock, numbers, to_rgba};
use crate::time_text::{day_label, today};
use crate::widgets::spinner;

use super::{ControlView, Selection};

impl ControlView {
    pub fn encounter_list(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let current = self
            .current
            .as_ref()
            .filter(|_| self.current_listed())
            .map(Snapshot::summary);
        let mut items: Vec<(Selection, &Summary)> = Vec::new();

        if let Some(current) = &current {
            items.push((Selection::Latest, current));
        }

        for (index, past) in self.history.iter().enumerate().rev() {
            if settings::listed(&past.summary) {
                items.push((Selection::Past(index), &past.summary));
            }
        }

        let shown = match self.selected {
            Selection::Latest if current.is_none() => self.last_listed().map(Selection::Past),
            sel => Some(sel),
        };

        let today = today();

        let mut groups: Vec<Vec<(Selection, &Summary)>> = Vec::new();

        for item in items {
            match groups.last_mut() {
                Some(group) if same_run(group[0].1, item.1) => group.push(item),
                _ => groups.push(vec![item]),
            }
        }

        let mut children: Vec<AnyElement> = Vec::new();

        if self.processing {
            children.push(
                div()
                    .px_4()
                    .pt_4()
                    .pb_1()
                    .flex()
                    .items_center()
                    .gap_2()
                    .text_size(px(12.))
                    .text_color(to_rgba(theme::palette().text_3))
                    .child(spinner())
                    .child("processing recorded logs")
                    .into_any_element(),
            );
        }

        let mut last_date = "";
        let mut row_number = 0usize;

        for group in groups {
            let first = group[0].1;
            let date = first.started.get(..10).unwrap_or("");

            if date != last_date {
                last_date = date;
                children.push(
                    div()
                        .px_4()
                        .pt_4()
                        .pb_1()
                        .text_size(px(11.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(to_rgba(theme::palette().text_3))
                        .child(day_label(date, today))
                        .into_any_element(),
                );
            }

            if group.len() == 1 {
                let (sel, snap) = group[0];
                children.push(self.pull_row(row_number, sel, snap, None, shown == Some(sel), cx));
                row_number += 1;
                continue;
            }

            let oldest = group[group.len() - 1].1;
            let key = oldest.started.clone();
            let open = self.expanded.contains(&key);
            let holds_selection = group.iter().any(|(sel, _)| shown == Some(*sel));
            let marked = holds_selection && !open;
            let span = format!(
                "{}\u{2013}{}  \u{b7}  {} pulls",
                oldest.started.get(11..16).unwrap_or(""),
                first.started.get(11..16).unwrap_or(""),
                group.len()
            );

            children.push(
                div()
                    .id(("encounter-group", row_number))
                    .flex()
                    .items_center()
                    .gap_3()
                    .pl(px(14.))
                    .pr_4()
                    .py_2()
                    .border_l_2()
                    .cursor_pointer()
                    .when(marked, |element| {
                        element
                            .bg(to_rgba(theme::palette().secondary))
                            .border_color(to_rgba(theme::palette().primary_text))
                    })
                    .when(!marked, |element| {
                        element
                            .border_color(alpha(theme::palette().primary_text, 0))
                            .hover(|style| style.bg(to_rgba(theme::palette().panel_hover)))
                    })
                    .children(
                        first
                            .job
                            .and_then(theme::job_icon)
                            .map(|icon| img(icon).flex_none().size(px(26.))),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .truncate()
                                    .text_color(to_rgba(if holds_selection {
                                        theme::palette().text
                                    } else {
                                        theme::palette().text_2
                                    }))
                                    .child(zone_name(&first.zone)),
                            )
                            .child(
                                div()
                                    .font(numbers(FontWeight::NORMAL))
                                    .text_size(px(11.))
                                    .text_color(to_rgba(theme::palette().text_3))
                                    .child(span),
                            ),
                    )
                    .child(
                        div()
                            .flex_none()
                            .font_family("Segoe Fluent Icons")
                            .text_size(px(10.))
                            .text_color(to_rgba(theme::palette().text_3))
                            .child(if open { "\u{E70D}" } else { "\u{E76C}" }),
                    )
                    .on_click(cx.listener(move |view, _, _, cx| {
                        if !view.expanded.remove(&key) {
                            view.expanded.insert(key.clone());
                        }
                        cx.notify();
                    }))
                    .into_any_element(),
            );

            row_number += 1;

            if open {
                let count = group.len();

                for (index, (sel, snap)) in group.into_iter().enumerate() {
                    let title = pull_title(snap, count - index);

                    children.push(self.pull_row(
                        row_number,
                        sel,
                        snap,
                        Some(title),
                        shown == Some(sel),
                        cx,
                    ));

                    row_number += 1;
                }
            }
        }

        div()
            .id("encounters")
            .w(px(270.))
            .flex_none()
            .h_full()
            .flex()
            .flex_col()
            .pb_3()
            .bg(to_rgba(theme::palette().panel))
            .border_r_1()
            .border_color(to_rgba(theme::palette().line))
            .overflow_y_hidden()
            .track_scroll(&self.list_scroll.handle)
            .on_scroll_wheel(cx.listener(|view, event, window, cx| {
                if view.list_scroll.wheel(event, window) {
                    cx.notify();
                }
            }))
            .when(children.is_empty(), |element| {
                element.child(
                    div()
                        .p_4()
                        .text_size(px(12.))
                        .text_color(to_rgba(theme::palette().text_3))
                        .child(if self.history.is_empty() && self.current.is_none() {
                            "No encounters recorded yet."
                        } else {
                            "All encounters are hidden by your settings."
                        }),
                )
            })
            .children(children)
    }

    fn pull_row(
        &self,
        depth: usize,
        sel: Selection,
        snap: &Summary,
        pull: Option<String>,
        selected: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let time = snap.started.get(11..16).unwrap_or("").to_string();
        let nested = pull.is_some();
        let title = pull.unwrap_or_else(|| zone_name(&snap.zone));
        let mut detail = format!("{time}  \u{b7}  {}", clock(snap.duration_secs));

        if let Some(boss) = snap.boss.as_ref().filter(|_| nested) {
            detail.push_str("  \u{b7}  ");
            detail.push_str(&boss.name);
        }

        div()
            .id(("encounter", depth))
            .flex()
            .items_center()
            .gap_3()
            .pl(px(if nested { 54. } else { 14. }))
            .pr_4()
            .py(px(if nested { 5. } else { 8. }))
            .border_l_2()
            .cursor_pointer()
            .when(selected, |element| {
                element
                    .bg(to_rgba(theme::palette().secondary))
                    .border_color(to_rgba(theme::palette().primary_text))
            })
            .when(!selected, |element| {
                element
                    .border_color(alpha(theme::palette().primary_text, 0))
                    .hover(|style| style.bg(to_rgba(theme::palette().panel_hover)))
            })
            .when(!nested, |element| {
                element.children(
                    snap.job
                        .and_then(theme::job_icon)
                        .map(|icon| img(icon).flex_none().size(px(26.))),
                )
            })
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .truncate()
                            .text_color(to_rgba(if selected {
                                theme::palette().text
                            } else {
                                theme::palette().text_2
                            }))
                            .child(title),
                    )
                    .child(
                        div()
                            .font(numbers(FontWeight::NORMAL))
                            .text_size(px(11.))
                            .text_color(to_rgba(theme::palette().text_3))
                            .truncate()
                            .child(detail),
                    ),
            )
            .on_click(cx.listener(move |view, _, _, cx| {
                view.selected = sel;
                view.show_fflogs = false;
                view.show_settings = false;
                cx.notify();
            }))
            .into_any_element()
    }
}

fn pull_title(snap: &Summary, number: usize) -> String {
    let Some(boss) = &snap.boss else {
        return format!("Pull {number}");
    };

    let hp = if snap.cleared {
        "Cleared".to_string()
    } else {
        format!("{:.1}%", boss.hp_percent)
    };

    if boss.phase > 1 {
        format!("P{}  \u{b7}  {hp}", boss.phase)
    } else {
        hp
    }
}

fn same_run(left: &Summary, right: &Summary) -> bool {
    left.zone == right.zone
        && !left.party.is_empty()
        && left.party == right.party
        && left.started.get(..10) == right.started.get(..10)
}

pub fn zone_name(zone: &str) -> String {
    if zone.is_empty() {
        "Unknown zone".to_string()
    } else {
        zone.to_string()
    }
}
