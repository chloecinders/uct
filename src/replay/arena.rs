use super::*;

impl ReplayView {
    pub fn arena(&self, side: f32, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = theme::palette();
        let (centre, half) = self.zoomed_camera();
        let scale = side / (half * 2.);

        self.arena_scale.set(scale);
        let (cx0, cy0) = (centre.0 - half, centre.1 - half);
        let to_screen = move |x: f32, y: f32| ((x - cx0) * scale, (y - cy0) * scale);

        let mut arena = div()
            .id("replay-arena")
            .when(self.zoom > 1, |element| element.cursor_grab())
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|view, event: &MouseDownEvent, _, _| {
                    view.pan_start = (view.zoom > 1).then_some((event.position, view.pan));
                }),
            )
            .on_drag(ArenaDrag, |_, _, _, cx| cx.new(|_| NoPreview))
            .on_drag_move(
                cx.listener(|view, event: &DragMoveEvent<ArenaDrag>, _, cx| {
                    let Some((start, pan)) = view.pan_start else {
                        return;
                    };
                    let scale = view.arena_scale.get().max(0.001);
                    let delta = event.event.position - start;
                    view.pan = (
                        pan.0 - f32::from(delta.x) / scale,
                        pan.1 - f32::from(delta.y) / scale,
                    );
                    cx.notify();
                }),
            )
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|view, _, _, _| view.pan_start = None),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|view, _, _, _| view.pan_start = None),
            )
            .relative()
            .flex_none()
            .size(px(side))
            .overflow_hidden()
            .bg(to_rgba(palette.panel))
            .border_1()
            .border_color(to_rgba(palette.line));

        let step = 5.;
        let mut value = (cx0 / step).ceil() * step;

        while value <= cx0 + half * 2. {
            let (x, _) = to_screen(value, 0.);

            arena = arena.child(
                div()
                    .absolute()
                    .top_0()
                    .left(px(x))
                    .w(px(1.))
                    .h_full()
                    .bg(to_rgba(palette.line)),
            );

            value += step;
        }

        let mut value = (cy0 / step).ceil() * step;

        while value <= cy0 + half * 2. {
            let (_, y) = to_screen(0., value);

            arena = arena.child(
                div()
                    .absolute()
                    .left_0()
                    .top(px(y))
                    .h(px(1.))
                    .w_full()
                    .bg(to_rgba(palette.line)),
            );

            value += step;
        }

        let ms = self.ms;
        let telegraphs = self.telegraphs(scale, to_screen);
        let mut markers: Vec<AnyElement> = Vec::new();
        let mut facings: Vec<Facing> = Vec::new();
        let mut signs: Vec<AnyElement> = Vec::new();
        let mut beams: Vec<Beam> = Vec::new();

        let order = self
            .replay
            .actors
            .iter()
            .enumerate()
            .filter(|(_, actor)| actor.side == Side::Enemy)
            .chain(
                self.replay
                    .actors
                    .iter()
                    .enumerate()
                    .filter(|(_, actor)| actor.side == Side::Party),
            );

        for (index, actor) in order {
            let Some(sample) = actor.at(ms) else { continue };
            let (x, y) = to_screen(sample.x, sample.y);
            let dead = actor.dead_at(ms);
            let flash = actor.hits[..actor
                .hits
                .partition_point(|&hit_time| hit_time as f32 <= ms)]
                .last()
                .map(|&hit_time| 1. - (ms - hit_time as f32) / 600.)
                .filter(|strength| *strength > 0. && !dead);

            let size = match actor.side {
                Side::Party => 24.,
                Side::Enemy => (actor.radius * 2. * scale).max(16.),
            };

            let tint = match actor.side {
                Side::Party => theme::role(actor.job),
                Side::Enemy => palette.enemy,
            };

            if actor.side == Side::Party && !dead {
                let mut time = ms - 250.;

                while time > ms - 2000. {
                    if let Some(old) = actor.at(time) {
                        let (tx, ty) = to_screen(old.x, old.y);
                        let fade = 1. - (ms - time) / 2000.;

                        markers.push(
                            div()
                                .absolute()
                                .left(px(tx - 2.))
                                .top(px(ty - 2.))
                                .size(px(4.))
                                .bg(alpha(tint, (fade * 200.) as u8))
                                .into_any_element(),
                        );
                    }

                    time -= 250.;
                }
            }

            for mark in actor.marks_at(ms).filter(|_| !dead) {
                let turn = match mark {
                    Mark::BeamLeft => std::f32::consts::FRAC_PI_2,
                    Mark::BeamRight => -std::f32::consts::FRAC_PI_2,
                };

                beams.push(Beam {
                    x,
                    y,
                    radius: size * std::f32::consts::FRAC_1_SQRT_2 + 2.,
                    angle: sample.heading + turn,
                    color: palette.bad,
                });
            }

            if !dead {
                facings.push(Facing {
                    x,
                    y,
                    radius: match actor.side {
                        Side::Party => size * std::f32::consts::FRAC_1_SQRT_2,
                        Side::Enemy => size / 2.,
                    } + 4.,
                    heading: sample.heading,
                    color: tint,
                });
            }

            let tip: SharedString = if dead {
                format!("{} (dead)", actor.name).into()
            } else {
                actor.name.clone().into()
            };

            let marker = div()
                .id(("replay-actor", index))
                .absolute()
                .left(px(x - size / 2.))
                .top(px(y - size / 2.))
                .size(px(size))
                .tooltip(move |_, cx| cx.new(|_| Tooltip(tip.clone())).into())
                .when(dead, |element| element.opacity(0.4));

            let marker = match actor.side {
                Side::Party => marker
                    .border_1()
                    .border_color(if dead {
                        to_rgba(palette.bad)
                    } else if actor.is_you {
                        to_rgba(palette.primary_text)
                    } else {
                        alpha(tint, 0)
                    })
                    .children(theme::job_icon(actor.job).map(|icon| img(icon).size_full()))
                    .children(flash.map(|strength| {
                        div()
                            .absolute()
                            .inset_0()
                            .bg(rgba(palette.bad, strength * 0.7))
                    })),
                Side::Enemy => marker
                    .rounded_full()
                    .border_2()
                    .border_color(to_rgba(palette.enemy))
                    .bg(alpha(palette.enemy, 0x30)),
            };

            markers.push(marker.into_any_element());

            if let Some(icon) = actor.sign_at(ms).and_then(theme::sign_icon) {
                signs.push(
                    img(icon)
                        .absolute()
                        .left(px(x - 26. / 2.))
                        .top(px(y - size / 2. - 26. + 2.))
                        .size(px(26.))
                        .when(dead, |element| element.opacity(0.4))
                        .into_any_element(),
                );
            }

            if actor.side == Side::Enemy {
                markers.push(
                    div()
                        .absolute()
                        .left(px(x - 80.))
                        .top(px(y + size / 2. + 2.))
                        .w(px(160.))
                        .text_center()
                        .text_size(px(11.))
                        .text_color(to_rgba(palette.text_2))
                        .truncate()
                        .child(actor.name.clone())
                        .into_any_element(),
                );
            }
        }

        let mut casting: Vec<(String, f32)> = Vec::new();

        for cast in &self.replay.casts {
            if ms >= cast.start_ms as f32 && ms < cast.end_ms as f32 {
                let line = format!("{}: {}", cast.caster, cast.ability);

                if !casting.iter().any(|(line_index, _)| *line_index == line) {
                    let frac = (ms - cast.start_ms as f32) / (cast.end_ms - cast.start_ms) as f32;
                    casting.push((line, frac));
                }
            }
        }

        let casts = (!casting.is_empty()).then(|| {
            div()
                .absolute()
                .top(px(6.))
                .left(px(6.))
                .flex()
                .flex_col()
                .gap_1()
                .children(casting.into_iter().take(4).map(|(line, frac)| {
                    div()
                        .relative()
                        .w(px(240.))
                        .px_2()
                        .py(px(2.))
                        .bg(alpha(palette.bg, 0xd0))
                        .text_size(px(11.))
                        .child(
                            div()
                                .absolute()
                                .left_0()
                                .bottom_0()
                                .h(px(2.))
                                .w(px(240. * frac))
                                .bg(to_rgba(palette.bad)),
                        )
                        .child(div().truncate().child(line))
                }))
        });

        arena
            .child(
                canvas(
                    |_, _, _| {},
                    move |bounds, _, window, _| {
                        paint_telegraphs(bounds.origin, &telegraphs, window);
                        paint_beams(bounds.origin, &beams, window);
                        paint_facings(bounds.origin, &facings, window);
                    },
                )
                .absolute()
                .size_full(),
            )
            .children(markers)
            .children(signs)
            .children(casts)
    }

    pub fn telegraphs(
        &self,
        scale: f32,
        to_screen: impl Fn(f32, f32) -> (f32, f32),
    ) -> Vec<Telegraph> {
        let ms = self.ms;
        let mut out = Vec::new();

        for aoe in &self.replay.aoes {
            let (start, end) = (aoe.start_ms as f32, aoe.end_ms as f32);

            if ms < start || ms >= end + 600. {
                continue;
            }

            let opacity = if ms < end {
                0.12 + (0.3 - 0.12) * (ms - start) / (end - start)
            } else {
                0.5 * (1. - (ms - end) / 600.)
            };

            let (mut x, mut y) = to_screen(aoe.x, aoe.y);
            let mut heading = aoe.heading;
            let mut shape = scaled(aoe.shape, scale);

            let target = aoe
                .target
                .and_then(|actor_index| self.replay.actors[actor_index].at(ms.min(end)))
                .map(|sample| to_screen(sample.x, sample.y));

            match (shape, target) {
                (Shape::Circle { .. } | Shape::Donut { .. }, Some(target_position)) => {
                    (x, y) = target_position
                }
                (_, Some((tx, ty))) => {
                    let (dx, dy) = (tx - x, ty - y);

                    if dx != 0. || dy != 0. {
                        heading = dx.atan2(dy);
                    }

                    if let Shape::Charge { width } = shape {
                        shape = Shape::Line {
                            length: dx.hypot(dy),
                            width,
                        };
                    }
                }
                (Shape::Charge { .. }, None) => continue,
                _ => {}
            }

            out.push(Telegraph {
                x,
                y,
                heading,
                shape,
                opacity,
            });
        }

        out
    }
}
