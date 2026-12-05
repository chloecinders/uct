use gpui::{
    Div, FontWeight, IntoElement, ParentElement, Styled, div, img, prelude::*, px, relative,
};

use crate::theme::{self, Palette, alpha, numbers, to_rgba};

pub struct BarRow {
    pub job: u8,
    pub name: String,
    pub is_you: bool,
    pub damage: f32,
    pub healing: Option<(f32, String)>,
    pub values: Vec<(String, f32)>,
}

pub struct Size {
    pub height: f32,
    pub heal_bar: f32,
    pub icon: f32,
    pub text: f32,
    pub pad: f32,
    pub heal_column: f32,
}

pub const OVERLAY: Size = Size {
    height: 22.,
    heal_bar: 3.,
    icon: 18.,
    text: 12.,
    pad: 6.,
    heal_column: 0.,
};

pub const WINDOW: Size = Size {
    height: 32.,
    heal_bar: 4.,
    icon: 24.,
    text: 13.,
    pad: 10.,
    heal_column: 100.,
};

pub fn bar_row(row: BarRow, size: &Size, palette: &Palette) -> Div {
    let color = palette.role(row.job);
    let bar_height = size.height - size.heal_bar;

    let mut values = row
        .values
        .into_iter()
        .enumerate()
        .map(|(index, (text, width))| {
            div()
                .flex_none()
                .w(px(width))
                .text_right()
                .font(numbers(if index == 0 {
                    FontWeight::SEMIBOLD
                } else {
                    FontWeight::NORMAL
                }))
                .text_color(to_rgba(if index == 0 {
                    palette.text
                } else {
                    palette.text_2
                }))
                .child(text)
        });

    let first = values.next();

    div()
        .relative()
        .flex_none()
        .h(px(size.height))
        .child(
            div()
                .absolute()
                .top_0()
                .left_0()
                .h(px(bar_height))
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
                    .h(px(size.heal_bar))
                    .w(relative(fraction.clamp(0.0, 1.0)))
                    .bg(to_rgba(palette.heal)),
            )
        })
        .child(
            div()
                .relative()
                .flex()
                .items_center()
                .gap(px(size.pad))
                .pl(px(size.pad - 2.))
                .pr(px(size.pad))
                .h(px(bar_height))
                .text_size(px(size.text))
                .child(match theme::job_icon(row.job) {
                    Some(icon) => img(icon).flex_none().size(px(size.icon)).into_any_element(),
                    None => div().flex_none().size(px(size.icon)).into_any_element(),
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
                .when(row.healing.is_some() || size.heal_column > 0., |element| {
                    element.child(
                        div()
                            .flex_none()
                            .when(size.heal_column > 0., |element| {
                                element.w(px(size.heal_column)).text_right()
                            })
                            .font(numbers(FontWeight::NORMAL))
                            .text_color(to_rgba(palette.heal))
                            .child(row.healing.map(|(_, text)| text).unwrap_or_default()),
                    )
                })
                .children(first)
                .children(values),
        )
}
