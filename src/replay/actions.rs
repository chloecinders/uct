use super::*;

impl ReplayView {
    pub fn action_list(&mut self, height: f32, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = theme::palette();
        let current = self.current_action();

        if current != self.followed {
            self.followed = current;

            if let Some(index) = current {
                self.actions_scroll
                    .scroll_to_item(index, ScrollStrategy::Center);
            }
        }

        let count = self.action_runs.len();
        let list = div()
            .relative()
            .flex_none()
            .w(px(240.))
            .h(px(height))
            .flex()
            .flex_col()
            .bg(to_rgba(palette.panel))
            .border_1()
            .border_color(to_rgba(palette.line))
            .text_size(px(12.));

        if count == 0 {
            return list.child(
                div()
                    .p_3()
                    .text_color(to_rgba(palette.text_3))
                    .child("No boss actions."),
            );
        }

        list.child(
            uniform_list(
                "replay-actions",
                count,
                cx.processor(|view, range, _, cx| view.action_rows(range, cx)),
            )
            .flex_1()
            .track_scroll(self.actions_scroll.clone()),
        )
        .children(scroll::scrollbar(
            "replay-actions-bar",
            &self.actions_bar,
            |view: &mut Self| &mut view.actions_bar,
            cx,
        ))
    }

    fn current_action(&self) -> Option<usize> {
        let actions = &self.replay.actions;
        self.action_runs
            .partition_point(|&(first, _)| actions[first].ms as f32 <= self.ms)
            .checked_sub(1)
    }

    fn action_rows(&mut self, range: Range<usize>, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let palette = theme::palette();
        let current = self.current_action();
        let actions = &self.replay.actions;
        let one_caster = actions
            .iter()
            .all(|action| action.caster == actions[0].caster);

        range
            .map(|index| {
                let (first, repeats) = self.action_runs[index];
                let action = &actions[first];
                let selected = Some(index) == current;
                let ms = action.ms as f32;

                div()
                    .id(("replay-action", index))
                    .flex()
                    .items_center()
                    .gap_2()
                    .pl(px(10.))
                    .pr_2()
                    .py(px(3.))
                    .border_l_2()
                    .cursor_pointer()
                    .when(selected, |element| {
                        element
                            .bg(to_rgba(palette.secondary))
                            .border_color(to_rgba(palette.primary_text))
                    })
                    .when(!selected, |element| {
                        element
                            .border_color(alpha(palette.primary_text, 0))
                            .hover(|style| style.bg(to_rgba(theme::palette().panel_hover)))
                    })
                    .child(
                        div()
                            .flex_none()
                            .w(px(34.))
                            .font(numbers(FontWeight::NORMAL))
                            .text_color(to_rgba(palette.text_3))
                            .child(offset((ms / 1000.) as i64)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .flex()
                                    .gap_1()
                                    .child(
                                        div()
                                            .min_w(px(0.))
                                            .truncate()
                                            .text_color(to_rgba(if selected {
                                                palette.text
                                            } else {
                                                palette.text_2
                                            }))
                                            .child(action.ability.clone()),
                                    )
                                    .when(repeats > 1, |element| {
                                        element.child(
                                            div()
                                                .flex_none()
                                                .font(numbers(FontWeight::NORMAL))
                                                .text_color(to_rgba(palette.text_3))
                                                .child(format!("×{repeats}")),
                                        )
                                    }),
                            )
                            .when(!one_caster, |element| {
                                element.child(
                                    div()
                                        .truncate()
                                        .text_size(px(11.))
                                        .text_color(to_rgba(palette.text_3))
                                        .child(action.caster.clone()),
                                )
                            }),
                    )
                    .when(action.cast_ms > 0, |element| {
                        element.child(
                            div()
                                .flex_none()
                                .font(numbers(FontWeight::NORMAL))
                                .text_size(px(11.))
                                .text_color(to_rgba(palette.text_3))
                                .child(format!("{:.1}s", action.cast_ms as f32 / 1000.)),
                        )
                    })
                    .on_click(cx.listener(move |view, _, _, cx| {
                        view.ms = ms;
                        view.last_frame = None;
                        cx.notify();
                    }))
                    .into_any_element()
            })
            .collect()
    }

    pub fn scrubber(&self, side: f32, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = theme::palette();
        let duration = self.duration();
        let x_of = move |ms: f32| (ms / duration).clamp(0., 1.) * side;
        let step = [1, 2, 5, 10]
            .into_iter()
            .find(|minute| x_of(*minute as f32 * 60000.) >= 36.)
            .unwrap_or(30);

        let minutes: Vec<i64> = (1..)
            .map(|count| count * step)
            .take_while(|minute| (*minute as f32 * 60000.) < duration)
            .collect();

        let ticks = minutes.iter().map(|&minute| {
            div()
                .absolute()
                .top_0()
                .left(px(x_of(minute as f32 * 60000.)))
                .w(px(1.))
                .h_full()
                .bg(to_rgba(palette.text_3))
        });

        let labels = minutes.iter().map(|&minute| {
            div()
                .absolute()
                .top(px(2.))
                .left(px(x_of(minute as f32 * 60000.) - 20.))
                .w(px(40.))
                .text_center()
                .text_size(px(10.))
                .font(numbers(FontWeight::NORMAL))
                .text_color(to_rgba(palette.text_3))
                .child(format!("{minute}:00"))
        });

        let bounds = self.scrubber.clone();
        let deaths = self
            .replay
            .actors
            .iter()
            .filter(|actor| actor.side == Side::Party)
            .flat_map(|actor| actor.dead.iter().map(|death| death.0))
            .map(|died| {
                div()
                    .absolute()
                    .top_0()
                    .left(px(x_of(died as f32) - 1.))
                    .w(px(2.))
                    .h_full()
                    .bg(to_rgba(palette.bad))
            });

        let bar = div()
            .id("replay-scrubber")
            .relative()
            .mt_1()
            .w(px(side))
            .h(px(14.))
            .bg(to_rgba(palette.panel))
            .cursor_pointer()
            .child(
                canvas(move |measured, _, _| bounds.set(measured), |_, _, _, _| {})
                    .absolute()
                    .size_full(),
            )
            .child(
                div()
                    .absolute()
                    .left_0()
                    .top_0()
                    .h_full()
                    .w(px(x_of(self.ms)))
                    .bg(alpha(palette.primary_text, 0x50)),
            )
            .children(ticks)
            .children(deaths)
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left(px(x_of(self.ms) - 1.))
                    .w(px(2.))
                    .h_full()
                    .bg(to_rgba(palette.primary_text)),
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|view, event: &MouseDownEvent, _, cx| {
                    view.seek_to(event.position.x, cx)
                }),
            )
            .on_drag(ScrubDrag, |_, _, _, cx| cx.new(|_| NoPreview))
            .on_drag_move(
                cx.listener(|view, event: &DragMoveEvent<ScrubDrag>, _, cx| {
                    view.seek_to(event.event.position.x, cx)
                }),
            );

        div()
            .flex()
            .flex_col()
            .child(bar)
            .child(div().relative().w(px(side)).h(px(16.)).children(labels))
    }
}
