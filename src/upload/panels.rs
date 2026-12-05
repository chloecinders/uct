use super::*;
use crate::widgets::text_button;

impl UploadView {
    pub fn login_form(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = theme::palette();

        div()
            .flex()
            .flex_col()
            .gap_3()
            .max_w(px(360.))
            .child(
                div()
                    .text_color(to_rgba(palette.text_2))
                    .child("Please log in with your FF Logs account."),
            )
            .child(self.email.clone())
            .child(self.password.clone())
            .child(
                text_button(
                    "log-in",
                    if self.logging_in {
                        "Logging in"
                    } else {
                        "Log in"
                    },
                    true,
                )
                .when(self.logging_in, |element| element.opacity(0.5))
                .on_click(cx.listener(|view, _, _, cx| view.log_in(cx))),
            )
    }

    pub fn account_row(&self, account: &Account, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = theme::palette();
        let email = self.email.read(cx).text().to_string();
        let name = if account.name.is_empty() {
            email
        } else {
            account.name.clone()
        };

        div()
            .flex()
            .items_center()
            .gap_3()
            .child(
                div()
                    .text_color(to_rgba(palette.text_2))
                    .child(format!("Logged in as {name}")),
            )
            .child(
                text_button("log-out", "Log out", false)
                    .when(self.job.is_some(), |element| element.opacity(0.4))
                    .on_click(cx.listener(|view, _, _, cx| {
                        if view.job.is_none() {
                            view.log_out(cx);
                        }
                    })),
            )
    }

    pub fn settings(&self, account: &Account, cx: &mut Context<Self>) -> impl IntoElement {
        let guilds = &account.guilds;

        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(choice_row(
                "Region",
                "region",
                &account.regions,
                self.region,
                cx,
                |view, index| view.region = index,
            ))
            .child(choice_row(
                "Visibility",
                "visibility",
                &account.visibilities,
                self.visibility,
                cx,
                |view, index| view.visibility = index,
            ))
            .when(guilds.len() > 1, |element| {
                element.child(choice_row(
                    "Upload to",
                    "guild",
                    guilds,
                    self.guild,
                    cx,
                    |view, index| view.guild = index,
                ))
            })
    }

    pub fn file_list(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = theme::palette();
        let today = today();
        let mut blocks = div().flex().flex_col().gap_2();

        if self.files.is_empty() {
            blocks = blocks.child(
                div()
                    .text_color(to_rgba(palette.text_3))
                    .child("uct hasn't written any logs yet."),
            );
        }

        let mut key = 0usize;

        for (index, file) in self.files.iter().enumerate() {
            let date = file.fights.first().map_or_else(
                || {
                    let (year, month, day) = uct_shared::time::civil_from_days(file.day);
                    format!("{year:04}-{month:02}-{day:02}")
                },
                |fight| fight.started.get(..10).unwrap_or_default().to_string(),
            );

            let heading = div()
                .flex()
                .items_center()
                .min_h(px(40.))
                .child(
                    div()
                        .flex_1()
                        .text_size(px(14.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(day_label(&date, today)),
                )
                .child(self.action(index, &file.path, Vec::new(), "Upload day", cx));

            let mut fights = div().flex().flex_col().gap_1();

            if file.fights.is_empty() {
                fights = fights.child(
                    div()
                        .pb_2()
                        .text_color(to_rgba(palette.text_3))
                        .child("No fights"),
                );
            }

            for fight in &file.fights {
                let time = fight.started.get(11..16).unwrap_or_default().to_string();

                let detail = if fight.pulls == 1 {
                    format!("{time}  \u{b7}  {}", clock(fight.longest_secs))
                } else {
                    format!("{time}  \u{b7}  {} pulls", fight.pulls)
                };

                let has_files = !fight.files.is_empty();
                let ticked =
                    has_files && fight.files.iter().all(|path| self.selected.contains(path));

                let row = div()
                    .id(("fight", key))
                    .flex()
                    .items_center()
                    .gap_3()
                    .min_h(px(28.))
                    .child(if has_files {
                        check_box(ticked)
                    } else {
                        div().flex_none().w(px(14.))
                    });

                key += 1;

                let row = if has_files {
                    let paths = fight.files.clone();

                    row.cursor_pointer()
                        .hover(|style| style.bg(to_rgba(theme::palette().panel_hover)))
                        .on_click(cx.listener(move |view, _, _, cx| {
                            if ticked {
                                for path in &paths {
                                    view.selected.remove(path);
                                }
                            } else {
                                view.selected.extend(paths.iter().cloned());
                            }
                            cx.notify();
                        }))
                } else {
                    row
                };

                fights = fights.child(
                    row.child(div().min_w(px(0.)).truncate().child(fight.zone.clone()))
                        .child(
                            div()
                                .flex_none()
                                .font(numbers(FontWeight::NORMAL))
                                .text_color(to_rgba(palette.text_3))
                                .child(detail),
                        )
                        .when(fight.cleared, |element| {
                            element.child(
                                div()
                                    .flex_none()
                                    .text_color(to_rgba(palette.heal))
                                    .child("Cleared"),
                            )
                        }),
                );
            }

            blocks = blocks.child(
                div()
                    .flex()
                    .flex_col()
                    .px_4()
                    .pb_2()
                    .bg(to_rgba(palette.panel))
                    .child(heading)
                    .child(fights),
            );
        }

        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .pt_4()
                    .flex()
                    .items_center()
                    .gap_3()
                    .min_h(px(28.))
                    .child(
                        div()
                            .flex_1()
                            .text_size(px(16.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("Logs"),
                    )
                    .children(self.selection_bar(cx)),
            )
            .child(blocks)
    }

    fn selection_bar(&self, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let count = self.selected.len();

        if count == 0 {
            return None;
        }

        let palette = theme::palette();
        let (file, parts) = if count == 1 {
            (
                self.selected.first().cloned().unwrap_or_default(),
                Vec::new(),
            )
        } else {
            (
                selection_path(&self.selected),
                self.selected.iter().cloned().collect(),
            )
        };

        let duties = self
            .files
            .iter()
            .flat_map(|file| &file.fights)
            .filter(|fight| {
                fight
                    .files
                    .first()
                    .is_some_and(|path| self.selected.contains(path))
            })
            .count();

        let label = if duties == 1 {
            "1 duty selected".to_string()
        } else {
            format!("{duties} duties selected")
        };

        Some(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(div().text_color(to_rgba(palette.text_3)).child(label))
                .child(
                    text_button("clear-selection", "Clear", false).on_click(cx.listener(
                        |view, _, _, cx| {
                            view.selected.clear();
                            cx.notify();
                        },
                    )),
                )
                .child(self.action(usize::MAX, &file, parts, "Upload selected", cx)),
        )
    }

    pub fn action(
        &self,
        index: usize,
        file: &PathBuf,
        parts: Vec<PathBuf>,
        label: &'static str,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let palette = theme::palette();
        let report = self
            .reports
            .iter()
            .rev()
            .find(|(path, _)| path == file)
            .map(|(_, code)| code.clone());

        if let Some(job) = self.job.as_ref().filter(|job| &job.file == file) {
            let progress = *job.progress.lock().unwrap();
            let cancelled = job.cancel.load(Ordering::Relaxed);

            return div()
                .flex()
                .items_center()
                .gap_2()
                .child(
                    div()
                        .w(px(120.))
                        .h(px(6.))
                        .bg(to_rgba(palette.secondary))
                        .child(
                            div()
                                .h_full()
                                .w(px(120. * progress.read))
                                .bg(to_rgba(palette.primary)),
                        ),
                )
                .child(
                    div()
                        .w(px(44.))
                        .text_right()
                        .font(numbers(FontWeight::NORMAL))
                        .text_color(to_rgba(palette.text_2))
                        .child(format!("{:.0}%", progress.read * 100.)),
                )
                .child(
                    text_button(
                        ("cancel", index),
                        if cancelled { "Stopping" } else { "Cancel" },
                        false,
                    )
                    .on_click(cx.listener(|view, _, _, cx| {
                        if let Some(job) = &view.job {
                            job.cancel.store(true, Ordering::Relaxed);
                        }
                        cx.notify();
                    })),
                )
                .into_any_element();
        }
        let path = file.clone();
        let busy = self.job.is_some();

        div()
            .flex()
            .items_center()
            .gap_2()
            .children(report.map(|code| {
                let url = format!("https://www.fflogs.com/reports/{code}");
                text_button(("report", index), "Open report", false)
                    .on_click(move |_, _, cx| cx.open_url(&url))
            }))
            .child(
                text_button(("upload", index), label, true)
                    .when(busy, |element| element.opacity(0.4))
                    .on_click(cx.listener(move |view, _, _, cx| {
                        view.start_upload(path.clone(), parts.clone(), cx)
                    })),
            )
            .into_any_element()
    }
}

fn check_box(ticked: bool) -> Div {
    let palette = theme::palette();

    div()
        .flex_none()
        .size(px(14.))
        .rounded(px(2.))
        .border_1()
        .border_color(to_rgba(if ticked {
            palette.primary
        } else {
            palette.text_3
        }))
        .when(ticked, |element| {
            element.flex().items_center().justify_center().child(
                div()
                    .size(px(8.))
                    .rounded(px(1.))
                    .bg(to_rgba(palette.primary)),
            )
        })
}

pub fn choice_row(
    label: &'static str,
    id: &'static str,
    choices: &[Choice],
    selected: usize,
    cx: &mut Context<UploadView>,
    set: fn(&mut UploadView, usize),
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
                .child(choice.label.clone())
                .on_click(cx.listener(move |view, _, _, cx| {
                    set(view, index);
                    cx.notify();
                })),
        );
    }

    div()
        .flex()
        .items_center()
        .gap_3()
        .child(
            div()
                .w(px(80.))
                .flex_none()
                .text_color(to_rgba(palette.text_3))
                .child(label),
        )
        .child(buttons)
}
