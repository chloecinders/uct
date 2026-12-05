use gpui::{Context, IntoElement, Window, WindowControlArea, div, img, prelude::*, px};

use crate::install;
use crate::theme::{self, to_rgba};
use crate::widgets::{caption_button, icon_button};

use super::ControlView;

impl ControlView {
    pub fn header(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let attached = self.attached();
        let reloading = self.reload.is_some();

        let inject = if attached && !reloading {
            icon_button("inject", '\u{E71A}', "Unload from the game", false)
                .on_click(cx.listener(|view, _, _, cx| view.unload(cx)))
        } else {
            let enabled = self.game_pid.is_some() && !self.injecting && !reloading;

            let tip = if reloading {
                "Reloading the hook"
            } else if self.injecting {
                "Injecting"
            } else if self.game_pid.is_none() {
                "Game not running"
            } else {
                "Inject"
            };

            let button = icon_button("inject", '\u{E768}', tip, true);

            if enabled {
                button.on_click(cx.listener(|view, _, _, cx| view.inject(cx)))
            } else {
                button.opacity(0.4)
            }
        };

        let settings_button = icon_button("settings", '\u{E713}', "Settings", false)
            .when(self.show_settings, |element| {
                element
                    .bg(to_rgba(theme::palette().panel_hover))
                    .text_color(to_rgba(theme::palette().text))
            })
            .on_click(cx.listener(|view, _, _, cx| {
                view.show_settings = !view.show_settings;
                view.show_fflogs = false;
                if view.show_settings {
                    view.install = Some(install::status());
                }
                cx.notify();
            }));

        let fflogs_button = icon_button("fflogs", '\u{E898}', "Upload to FF Logs", false)
            .when(self.show_fflogs, |element| {
                element
                    .bg(to_rgba(theme::palette().panel_hover))
                    .text_color(to_rgba(theme::palette().text))
            })
            .on_click(cx.listener(|view, _, _, cx| {
                view.show_fflogs = !view.show_fflogs;
                view.show_settings = false;
                if let Some(panel) = &view.fflogs {
                    panel.update(cx, |settings_panel, _| settings_panel.refresh_files());
                }
                cx.notify();
            }));

        let update_button = self.update_ready.is_some().then(|| {
            icon_button("update", '\u{E777}', "Restart to install the update", false)
                .text_color(to_rgba(theme::palette().primary))
                .on_click(cx.listener(|view, _, _, cx| view.restart_for_update(cx)))
                .occlude()
        });

        div()
            .id("titlebar")
            .flex_none()
            .h(px(40.))
            .flex()
            .items_center()
            .bg(to_rgba(theme::palette().panel))
            .border_b_1()
            .border_color(to_rgba(theme::palette().line))
            .window_control_area(WindowControlArea::Drag)
            .child(
                div()
                    .flex_none()
                    .ml_3()
                    .mr_3()
                    .size(px(18.))
                    .rounded(px(2.))
                    .bg(to_rgba(theme::palette().primary))
                    .child(img(theme::app_icon_text()).size_full()),
            )
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .truncate()
                    .text_size(px(12.))
                    .text_color(to_rgba(theme::palette().bad))
                    .children(
                        self.message
                            .as_ref()
                            .filter(|(_, ok)| !ok)
                            .map(|(message, _)| message.clone()),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .pr_3()
                    .children(update_button)
                    .child(fflogs_button.occlude())
                    .child(inject.occlude())
                    .child(settings_button.occlude()),
            )
            .child(caption_button(
                "min",
                WindowControlArea::Min,
                '\u{E921}',
                theme::palette().panel_hover,
            ))
            .child(caption_button(
                "max",
                WindowControlArea::Max,
                if window.is_maximized() {
                    '\u{E923}'
                } else {
                    '\u{E922}'
                },
                theme::palette().panel_hover,
            ))
            .child(caption_button(
                "close",
                WindowControlArea::Close,
                '\u{E8BB}',
                0xc42b1c,
            ))
    }
}
