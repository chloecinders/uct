use std::f32::consts::TAU;

use gpui::{
    AnyElement, Context, Div, FontWeight, IntoElement, Pixels, Point, Render, SharedString,
    Stateful, Window, WindowControlArea, div, img, point, prelude::*, px,
};

use crate::bars;
use crate::theme::{self, numbers, to_rgba};

pub fn cell(width: f32, text: impl Into<SharedString>) -> Div {
    let per_line = if width > 0. {
        div().flex_none().w(px(width))
    } else {
        div().flex_1().min_w(px(0.))
    };
    per_line.truncate().child(text.into())
}

pub fn number_cell(width: f32, text: impl Into<SharedString>) -> Div {
    cell(width, text)
        .text_right()
        .font(numbers(FontWeight::NORMAL))
}

pub fn table_row(job: u8, name: &str, is_you: bool) -> Div {
    let size = &bars::WINDOW;
    let palette = theme::palette();

    div()
        .flex_none()
        .min_h(px(size.height))
        .py_1()
        .flex()
        .items_center()
        .gap(px(size.pad))
        .px(px(size.pad))
        .bg(to_rgba(palette.panel))
        .child(
            div()
                .flex_none()
                .w(px(180.))
                .flex()
                .items_center()
                .gap(px(size.pad))
                .child(match theme::job_icon(job) {
                    Some(icon) => img(icon).flex_none().size(px(size.icon)).into_any_element(),
                    None => div().flex_none().size(px(size.icon)).into_any_element(),
                })
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.))
                        .truncate()
                        .text_color(to_rgba(if is_you {
                            palette.primary_text
                        } else {
                            palette.text
                        }))
                        .child(name.to_string()),
                ),
        )
}

pub fn section(
    title: &'static str,
    count: usize,
    empty: &'static str,
    columns: &[(&'static str, f32)],
    rows: Vec<AnyElement>,
) -> impl IntoElement {
    let palette = theme::palette();
    let size = &bars::WINDOW;

    let heading = div()
        .flex()
        .items_baseline()
        .gap_2()
        .pt_8()
        .pb_3()
        .child(
            div()
                .text_size(px(16.))
                .font_weight(FontWeight::SEMIBOLD)
                .child(title),
        )
        .when(count > 0, |element| {
            element.child(
                div()
                    .font(numbers(FontWeight::NORMAL))
                    .text_color(to_rgba(palette.text_3))
                    .child(count.to_string()),
            )
        });

    let body = if rows.is_empty() {
        div()
            .text_color(to_rgba(palette.text_3))
            .child(empty)
            .into_any_element()
    } else {
        div()
            .flex()
            .flex_col()
            .gap(px(2.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(size.pad))
                    .px(px(size.pad))
                    .pb_2()
                    .text_size(px(11.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(to_rgba(palette.text_3))
                    .child(cell(180., "Player"))
                    .children(columns.iter().map(|(label, width)| {
                        cell(*width, *label).when(
                            ["Uses", "Idle Time", "Longest Gap", "Uptime"].contains(label),
                            |element| element.text_right(),
                        )
                    })),
            )
            .children(rows)
            .into_any_element()
    };

    div().px_6().flex().flex_col().child(heading).child(body)
}

pub fn figure(label: &'static str, value: String) -> impl IntoElement {
    div()
        .flex()
        .flex_col()
        .items_end()
        .child(
            div()
                .text_size(px(11.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(to_rgba(theme::palette().text_3))
                .child(label),
        )
        .child(
            div()
                .font(numbers(FontWeight::SEMIBOLD))
                .text_size(px(22.))
                .text_color(to_rgba(theme::palette().primary_text))
                .child(value),
        )
}

pub fn icon_button(
    id: impl Into<gpui::ElementId>,
    glyph: char,
    tip: &'static str,
    primary: bool,
) -> Stateful<Div> {
    let palette = theme::palette();
    let button = div()
        .id(id)
        .flex()
        .items_center()
        .justify_center()
        .w(px(32.))
        .h(px(28.))
        .rounded(px(2.))
        .font_family("Segoe Fluent Icons")
        .text_size(px(14.))
        .cursor_pointer()
        .tooltip(move |_, cx| cx.new(|_| Tooltip(tip.into())).into())
        .child(glyph.to_string());

    if primary {
        button
            .bg(to_rgba(palette.primary))
            .text_color(to_rgba(palette.on_primary))
            .hover(|style| style.bg(to_rgba(theme::palette().accent)))
    } else {
        button.text_color(to_rgba(palette.text_2)).hover(|style| {
            style
                .bg(to_rgba(theme::palette().panel_hover))
                .text_color(to_rgba(theme::palette().text))
        })
    }
}

pub struct Tooltip(pub SharedString);

impl Tooltip {
    pub fn render_tooltip(self) -> Div {
        let palette = theme::palette();

        div()
            .px_2()
            .py_1()
            .bg(to_rgba(palette.panel))
            .border_1()
            .border_color(to_rgba(palette.line))
            .font_family("Quicksand")
            .text_size(px(12.))
            .text_color(to_rgba(palette.text))
            .child(self.0)
    }
}

impl Render for Tooltip {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        Tooltip(self.0.clone()).render_tooltip()
    }
}

pub fn caption_button(
    id: &'static str,
    area: WindowControlArea,
    glyph: char,
    hover: u32,
) -> impl IntoElement {
    div()
        .id(id)
        .flex_none()
        .w(px(46.))
        .h_full()
        .flex()
        .items_center()
        .justify_center()
        .font_family("Segoe Fluent Icons")
        .text_size(px(10.))
        .text_color(to_rgba(theme::palette().text_2))
        .hover(move |style| {
            let glyph = if hover == 0xc42b1c {
                0xffffff
            } else {
                theme::palette().text
            };

            style.bg(to_rgba(hover)).text_color(to_rgba(glyph))
        })
        .occlude()
        .window_control_area(area)
        .child(glyph.to_string())
}

pub fn spinner() -> impl IntoElement {
    let turn = uct_shared::time::now_ms().rem_euclid(900) as f32 / 900. * TAU;

    gpui::canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            let radius = f32::from(bounds.size.width.min(bounds.size.height)) / 2. - 1.;
            let x = f32::from(bounds.origin.x) + f32::from(bounds.size.width) / 2.;
            let y = f32::from(bounds.origin.y) + f32::from(bounds.size.height) / 2.;

            let points: Vec<Point<Pixels>> = (0..=24)
                .map(|index| {
                    let angle = turn + index as f32 / 24. * TAU * 0.75;
                    point(px(x + radius * angle.cos()), px(y + radius * angle.sin()))
                })
                .collect();

            let mut path = gpui::PathBuilder::stroke(px(1.5));
            path.add_polygon(&points, false);

            if let Ok(path) = path.build() {
                window.paint_path(path, to_rgba(theme::palette().text_3));
            }
        },
    )
    .flex_none()
    .size(px(14.))
}

pub fn text_button(
    id: impl Into<gpui::ElementId>,
    label: &'static str,
    primary: bool,
) -> Stateful<Div> {
    let palette = theme::palette();
    let button = div()
        .id(id)
        .flex_none()
        .px_3()
        .h(px(28.))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(2.))
        .cursor_pointer()
        .child(label);

    if primary {
        button
            .bg(to_rgba(palette.primary))
            .text_color(to_rgba(palette.on_primary))
            .hover(|style| style.bg(to_rgba(theme::palette().accent)))
    } else {
        button
            .border_1()
            .border_color(to_rgba(palette.line))
            .text_color(to_rgba(palette.text_2))
            .hover(|style| {
                style
                    .bg(to_rgba(theme::palette().panel_hover))
                    .text_color(to_rgba(theme::palette().text))
            })
    }
}
