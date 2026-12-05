use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;

use gpui::{
    BorderStyle, Bounds, Context, Corners, Div, DragMoveEvent, Edges, FontWeight, Image,
    IntoElement, MouseButton, MouseDownEvent, MouseMoveEvent, Pixels, SharedString, Window,
    anchored, deferred, div, img, point, prelude::*, px, size,
};

use crate::cooldowns;
use crate::meter::{CooldownRow, CooldownUse, Snapshot};
use crate::scroll::NoDragPreview;
use crate::theme::{self, alpha, numbers, to_rgba};
use crate::time_text::offset;
use crate::widgets::{Tooltip, icon_button};

use super::ControlView;

#[derive(Clone, Copy)]
pub enum Group {
    Damage,
    Healing,
}

struct TimelineDrag(usize);
struct ScrollbarDrag(usize);

fn timeline_name() -> Div {
    div()
        .flex_none()
        .h(px(30.))
        .pb(px(2.))
        .flex()
        .items_center()
        .gap_2()
        .pr_2()
}

impl ControlView {
    pub fn cooldown_timeline(
        &self,
        snap: &Snapshot,
        group: Group,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let palette = theme::palette();
        let group_index = group as usize;
        let zoom = self.zoom[group_index];
        let (title, empty, tint, id) = match group {
            Group::Damage => (
                "Damage Cooldowns",
                "No damage cooldowns were used.",
                palette.primary_text,
                "Damage",
            ),
            Group::Healing => (
                "Healing Cooldowns",
                "No healing cooldowns were used.",
                palette.heal,
                "Healing",
            ),
        };
        let players: Vec<(&CooldownRow, Vec<(&CooldownUse, &cooldowns::Cooldown)>)> = snap
            .cooldowns
            .iter()
            .map(|row| {
                let uses = row
                    .uses
                    .iter()
                    .filter_map(|action_use| {
                        let cd = cooldowns::lookup(&action_use.ability)?;
                        let shown = match group {
                            Group::Damage => cd.damage,
                            Group::Healing => cd.healing,
                        };
                        shown.then_some((action_use, cd))
                    })
                    .collect::<Vec<_>>();
                (row, uses)
            })
            .filter(|(_, uses)| !uses.is_empty())
            .collect();
        let heading = div()
            .flex()
            .items_center()
            .gap_2()
            .pt_8()
            .pb_3()
            .child(
                div()
                    .text_size(px(16.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(title),
            )
            .child(div().flex_1())
            .child(
                icon_button(
                    SharedString::from(format!("{id}-zoom-out")),
                    '\u{E71F}',
                    "Zoom out",
                    false,
                )
                .when(zoom == 1, |element| element.opacity(0.4))
                .on_click(cx.listener(move |view, _, _, cx| {
                    let old = view.zoom[group_index];
                    view.zoom[group_index] = (old / 2).max(1);
                    view.keep_centre(group_index, old);
                    cx.notify();
                })),
            )
            .child(
                div()
                    .w(px(28.))
                    .text_center()
                    .font(numbers(FontWeight::NORMAL))
                    .text_color(to_rgba(palette.text_2))
                    .child(format!("{zoom}x")),
            )
            .child(
                icon_button(
                    SharedString::from(format!("{id}-zoom-in")),
                    '\u{E8A3}',
                    "Zoom in",
                    false,
                )
                .when(zoom == 8, |element| element.opacity(0.4))
                .on_click(cx.listener(move |view, _, _, cx| {
                    let old = view.zoom[group_index];
                    view.zoom[group_index] = (old * 2).min(8);
                    view.keep_centre(group_index, old);
                    cx.notify();
                })),
            );

        let section = div().px_6().flex().flex_col().child(heading);

        if players.is_empty() && snap.deaths.is_empty() {
            return section.child(div().text_color(to_rgba(palette.text_3)).child(empty));
        }

        let start = players
            .iter()
            .flat_map(|(_, uses)| uses.iter().map(|(action_use, _)| action_use.secs))
            .chain(snap.deaths.iter().map(|death| death.secs))
            .min()
            .unwrap_or(0)
            .min(0);

        let end = (snap.duration_secs as i64).max(start + 1);
        let span = (end - start) as f32;
        let fit = (f32::from(window.viewport_size().width) - 270. - 48. - 180.).max(240.) - 24.;
        let scale = fit / span * zoom as f32;
        let width = span * scale + 24.;
        let x_of = move |secs: i64| (secs - start) as f32 * scale;
        let row_top = |index: usize| 20. + index as f32 * 30.;
        let rows = players.len() + 1;
        let height = row_top(rows);

        let mut names = div()
            .flex_none()
            .w(px(180.))
            .flex()
            .flex_col()
            .child(div().flex_none().h(px(20.)))
            .child(
                timeline_name()
                    .text_color(to_rgba(palette.text_2))
                    .child(div().flex_none().size(px(24.)))
                    .child("Raid"),
            );

        for (row, _) in &players {
            names = names.child(
                timeline_name()
                    .children(
                        theme::job_icon(row.job).map(|icon| img(icon).flex_none().size(px(24.))),
                    )
                    .child(
                        div()
                            .min_w(px(0.))
                            .truncate()
                            .text_color(to_rgba(if row.is_self {
                                palette.primary_text
                            } else {
                                palette.text
                            }))
                            .child(row.name.clone()),
                    ),
            );
        }

        let local = |x: f32, y: f32, rect_width: f32, rect_height: f32| {
            Bounds::new(point(px(x), px(y)), size(px(rect_width), px(rect_height)))
        };

        let row_backs: Vec<Bounds<Pixels>> = (0..rows)
            .map(|index| local(0., row_top(index), width, 30. - 2.))
            .collect();

        let mut lines: Vec<Bounds<Pixels>> = Vec::new();
        let mut bars: Vec<Bounds<Pixels>> = Vec::new();
        let mut icons: Vec<(Bounds<Pixels>, Arc<Image>)> = Vec::new();
        let mut tips: Vec<(Bounds<Pixels>, SharedString)> = Vec::new();

        for (index, (_, uses)) in players.iter().enumerate() {
            let top = row_top(index + 1) + 2.;

            for (action_use, cd) in uses {
                let left = x_of(action_use.secs);
                bars.push(local(left, top, (cd.secs as f32 * scale).max(24.), 24.));
                let icon = local(left, top, 24., 24.);
                icons.push((icon, cd.icon()));

                tips.push((
                    icon,
                    format!("{} at {}", cd.name, offset(action_use.secs)).into(),
                ));
            }
        }

        let step = [10, 15, 30, 60, 120, 300, 600]
            .into_iter()
            .find(|seconds| *seconds as f32 * scale >= 60.)
            .unwrap_or(600);

        let mut labels = Vec::new();
        let mut tick = start.div_euclid(step) * step;

        while tick <= end {
            if tick >= start {
                lines.push(local(x_of(tick), 0., 1., height));

                labels.push(
                    div()
                        .absolute()
                        .top(px(2.))
                        .left(px(x_of(tick) + 4.))
                        .text_size(px(11.))
                        .font(numbers(FontWeight::NORMAL))
                        .text_color(to_rgba(palette.text_3))
                        .child(offset(tick)),
                );
            }

            tick += step;
        }

        let deaths = snap.deaths.iter().enumerate().map(|(index, death)| {
            let tip: SharedString = if death.ability.is_empty() {
                format!("{} died at {}", death.name, offset(death.secs)).into()
            } else {
                format!(
                    "{} died at {} to {}",
                    death.name,
                    offset(death.secs),
                    death.ability
                )
                .into()
            };

            div()
                .id((SharedString::from(format!("{id}-death")), index))
                .absolute()
                .left(px(x_of(death.secs)))
                .top(px(row_top(0) + 2.))
                .size(px(24. + 2.))
                .border_1()
                .border_color(to_rgba(palette.bad))
                .tooltip(move |_, cx| cx.new(|_| Tooltip(tip.clone())).into())
                .children(theme::job_icon(death.job).map(|icon| img(icon).size_full()))
        });

        let canvas_bounds = Rc::new(Cell::new(Bounds::default()));
        let set_bounds = canvas_bounds.clone();
        let (panel, line) = (to_rgba(palette.panel), to_rgba(palette.line));
        let (bar_fill, bar_edge) = (alpha(tint, 0x40), alpha(tint, 0xa0));

        let painted = gpui::canvas(
            move |bounds, window, cx| {
                set_bounds.set(bounds);
                icons
                    .into_iter()
                    .map(|(at, icon)| (at, icon.use_render_image(window, cx)))
                    .collect::<Vec<_>>()
            },
            move |bounds, icons, window, _| {
                let at =
                    |rect: &Bounds<Pixels>| Bounds::new(bounds.origin + rect.origin, rect.size);

                for rect in &row_backs {
                    window.paint_quad(gpui::fill(at(rect), panel));
                }

                for rect in &lines {
                    window.paint_quad(gpui::fill(at(rect), line));
                }

                for rect in &bars {
                    window.paint_quad(gpui::quad(
                        at(rect),
                        px(0.),
                        bar_fill,
                        Edges {
                            right: px(1.),
                            ..Default::default()
                        },
                        bar_edge,
                        BorderStyle::Solid,
                    ));
                }

                for (rect, image) in icons {
                    if let Some(image) = image {
                        window
                            .paint_image(at(&rect), Corners::default(), image, 0, false)
                            .ok();
                    }
                }
            },
        )
        .absolute()
        .size_full();
        let canvas = div()
            .relative()
            .w(px(width))
            .h(px(height))
            .child(painted)
            .children(labels)
            .children(deaths);

        let tips = Rc::new(tips);
        let tooltip = self.timeline_hover[group_index]
            .and_then(|(index, at)| tips.get(index).map(|(_, tip)| (tip.clone(), at)))
            .map(|(tip, at)| {
                deferred(
                    anchored()
                        .position(at + point(px(12.), px(16.)))
                        .snap_to_window()
                        .child(Tooltip(tip).render_tooltip()),
                )
            });

        let handle = &self.timeline_scroll[group_index];
        let mut scroller = div()
            .id(SharedString::from(format!("{id}-timeline")))
            .flex_1()
            .min_w(px(0.))
            .overflow_x_scroll()
            .track_scroll(handle)
            .when(zoom > 1, |element| element.cursor_grab())
            .on_mouse_move(cx.listener(move |view, event: &MouseMoveEvent, _, cx| {
                let origin = canvas_bounds.get().origin;
                let hit = tips.iter().rposition(|(rect, _)| {
                    Bounds::new(origin + rect.origin, rect.size).contains(&event.position)
                });

                let now = hit.map(|index| (index, event.position));

                if now.map(|hovered| hovered.0)
                    != view.timeline_hover[group_index].map(|hovered| hovered.0)
                {
                    view.timeline_hover[group_index] = now;
                    cx.notify();
                }
            }))
            .on_hover(cx.listener(move |view, hovered: &bool, _, cx| {
                if !hovered && view.timeline_hover[group_index].is_some() {
                    view.timeline_hover[group_index] = None;
                    cx.notify();
                }
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |view, event: &MouseDownEvent, _, _| {
                    let offset = view.timeline_scroll[group_index].offset().x;
                    view.pan = Some((group_index, event.position.x, offset));
                }),
            )
            .on_drag(TimelineDrag(group_index), |_, _, _, cx| {
                cx.new(|_| NoDragPreview)
            })
            .on_drag_move(
                cx.listener(move |view, event: &DragMoveEvent<TimelineDrag>, _, cx| {
                    if event.drag(cx).0 != group_index {
                        return;
                    }

                    let Some((pg, x0, off0)) = view.pan else {
                        return;
                    };

                    if pg != group_index {
                        return;
                    }

                    let handle = &view.timeline_scroll[group_index];
                    handle.set_offset(point(
                        off0 + (event.event.position.x - x0),
                        handle.offset().y,
                    ));

                    cx.notify();
                }),
            )
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|view, _, _, _| view.pan = None),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|view, _, _, _| view.pan = None),
            )
            .child(canvas);

        scroller.style().restrict_scroll_to_axis = Some(true);

        let view_w = f32::from(handle.bounds().size.width);

        let scrollbar = (view_w > 0. && width > view_w + 1.).then(|| {
            let off = -f32::from(handle.offset().x);
            let thumb_w = (view_w / width * view_w).max(24.);
            let thumb_x = (off / (width - view_w)).clamp(0., 1.) * (view_w - thumb_w);

            let seek = move |view: &mut ControlView, x: Pixels, cx: &mut Context<ControlView>| {
                let handle = &view.timeline_scroll[group_index];
                let bounds = handle.bounds();
                let frac =
                    (f32::from(x - bounds.origin.x) / f32::from(bounds.size.width)).clamp(0., 1.);

                let target = (frac * width - f32::from(bounds.size.width) / 2.)
                    .clamp(0., (width - f32::from(bounds.size.width)).max(0.));

                handle.set_offset(point(px(-target), handle.offset().y));
                cx.notify();
            };

            div().flex().child(div().flex_none().w(px(180.))).child(
                div()
                    .id(SharedString::from(format!("{id}-scrollbar")))
                    .flex_1()
                    .min_w(px(0.))
                    .h(px(12.))
                    .mt_1()
                    .relative()
                    .bg(to_rgba(palette.panel))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |view, event: &MouseDownEvent, _, cx| {
                            view.pan = None;
                            seek(view, event.position.x, cx);
                        }),
                    )
                    .on_drag(ScrollbarDrag(group_index), |_, _, _, cx| {
                        cx.new(|_| NoDragPreview)
                    })
                    .on_drag_move(cx.listener(
                        move |view, event: &DragMoveEvent<ScrollbarDrag>, _, cx| {
                            if event.drag(cx).0 == group_index {
                                seek(view, event.event.position.x, cx);
                            }
                        },
                    ))
                    .child(
                        div()
                            .absolute()
                            .top_0()
                            .left(px(thumb_x))
                            .w(px(thumb_w))
                            .h_full()
                            .bg(to_rgba(palette.text_3)),
                    ),
            )
        });

        section
            .child(div().flex().child(names).child(scroller))
            .children(scrollbar)
            .children(tooltip)
    }

    fn keep_centre(&mut self, group_index: usize, old_zoom: u32) {
        let handle = &self.timeline_scroll[group_index];
        let view_w = f32::from(handle.bounds().size.width);
        let centre = -f32::from(handle.offset().x) + view_w / 2.;
        let factor = self.zoom[group_index] as f32 / old_zoom as f32;
        let target = (centre * factor - view_w / 2.).max(0.);
        handle.set_offset(point(px(-target), handle.offset().y));
    }
}
