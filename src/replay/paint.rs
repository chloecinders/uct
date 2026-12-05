use super::*;

pub struct Facing {
    pub x: f32,
    pub y: f32,
    pub radius: f32,
    pub heading: f32,
    pub color: u32,
}

pub fn paint_facings(origin: gpui::Point<Pixels>, facings: &[Facing], window: &mut Window) {
    let at = |cx: f32, cy: f32, angle: f32, radius: f32| {
        origin + point(px(cx + angle.sin() * radius), px(cy + angle.cos() * radius))
    };

    for facing in facings {
        let step = 1.4 * 2. / 24 as f32;
        let width = |off: f32| 3.5 * (1. - (off.abs() / 1.4)).max(0.).powf(0.7);

        for index in 0..24 {
            let start_angle = -1.4 + index as f32 * step;
            let end_angle = start_angle + step;
            let (wa, wb) = (width(start_angle), width(end_angle));
            let mid = (start_angle + end_angle) / 2.;
            let opacity = 1. - mid.abs() / 1.4;
            let mut path = PathBuilder::fill();

            path.add_polygon(
                &[
                    at(
                        facing.x,
                        facing.y,
                        facing.heading + start_angle,
                        facing.radius - wa / 2.,
                    ),
                    at(
                        facing.x,
                        facing.y,
                        facing.heading + start_angle,
                        facing.radius + wa / 2.,
                    ),
                    at(
                        facing.x,
                        facing.y,
                        facing.heading + end_angle,
                        facing.radius + wb / 2.,
                    ),
                    at(
                        facing.x,
                        facing.y,
                        facing.heading + end_angle,
                        facing.radius - wb / 2.,
                    ),
                ],
                true,
            );

            if let Ok(path) = path.build() {
                window.paint_path(path, rgba(facing.color, opacity * 0.9));
            }
        }

        let side = facing.heading + std::f32::consts::FRAC_PI_2;
        let base = facing.radius + 3.5 / 2.;
        let (bx, by) = (
            facing.x + facing.heading.sin() * base,
            facing.y + facing.heading.cos() * base,
        );

        let mut path = PathBuilder::fill();

        path.add_polygon(
            &[
                at(
                    facing.x,
                    facing.y,
                    facing.heading,
                    facing.radius + 3.5 / 2. + 7.,
                ),
                at(bx, by, side, 5.),
                at(bx, by, side, -5.),
            ],
            true,
        );

        if let Ok(path) = path.build() {
            window.paint_path(path, rgba(facing.color, 1.));
        }
    }
}

pub struct Beam {
    pub x: f32,
    pub y: f32,
    pub radius: f32,
    pub angle: f32,
    pub color: u32,
}

pub fn paint_beams(origin: gpui::Point<Pixels>, beams: &[Beam], window: &mut Window) {
    for beam in beams {
        let (dx, dy) = dir(beam.angle);
        let (nx, ny) = (dy, -dx);

        let at = |along: f32, across: f32| {
            origin
                + point(
                    px(beam.x + dx * along + nx * across),
                    px(beam.y + dy * along + ny * across),
                )
        };

        let (start, end) = (beam.radius, beam.radius + 46.);
        let head = end - 8. * 1.4;
        let half = 8. / 2.;
        let mut path = PathBuilder::fill();

        path.add_polygon(
            &[
                at(start, -half),
                at(head, -half),
                at(head, half),
                at(start, half),
            ],
            true,
        );

        if let Ok(path) = path.build() {
            window.paint_path(path, rgba(beam.color, 0.55));
        }

        let mut path = PathBuilder::fill();

        path.add_polygon(
            &[at(head, -half * 2.), at(end, 0.), at(head, half * 2.)],
            true,
        );

        if let Ok(path) = path.build() {
            window.paint_path(path, rgba(beam.color, 0.95));
        }
    }
}

pub struct Telegraph {
    pub x: f32,
    pub y: f32,
    pub heading: f32,
    pub shape: Shape,
    pub opacity: f32,
}

pub fn view(replay: &Replay) -> ((f32, f32), f32) {
    fit(&points(replay, 0., replay.duration_ms as f32, false))
}

pub fn points(replay: &Replay, from: f32, to: f32, party_only: bool) -> Vec<(f32, f32)> {
    let mut points = Vec::new();
    let mut ms = from;

    while ms <= to {
        for actor in &replay.actors {
            if (party_only && actor.side != Side::Party) || actor.dead_at(ms) {
                continue;
            }

            if let Some(sample) = actor.at(ms) {
                points.push((sample.x, sample.y));
            }
        }

        ms += 500.;
    }
    points
}

pub struct Stay {
    pub from: f32,
    pub to: f32,
    pub centre: (f32, f32),
    pub half: f32,
}

pub fn stays(replay: &Replay) -> Vec<Stay> {
    let end = replay.duration_ms as f32;
    let mut middles = Vec::new();
    let mut ms = 0.;

    while ms <= end {
        let (mut sx, mut sy, mut count) = (0., 0., 0);

        for actor in &replay.actors {
            if actor.side != Side::Party || actor.dead_at(ms) {
                continue;
            }

            if let Some(sample) = actor.at(ms) {
                sx += sample.x;
                sy += sample.y;
                count += 1;
            }
        }

        middles.push((count > 0).then(|| (sx / count as f32, sy / count as f32)));
        ms += 500.;
    }

    let mut out = Vec::new();
    let mut index = 0;

    while index < middles.len() {
        let Some(first) = middles[index] else {
            index += 1;
            continue;
        };

        let (mut lo, mut hi) = (first, first);
        let mut run_end = index;

        while run_end + 1 < middles.len() {
            if let Some(middle) = middles[run_end + 1] {
                let nlo = (lo.0.min(middle.0), lo.1.min(middle.1));
                let nhi = (hi.0.max(middle.0), hi.1.max(middle.1));

                if nhi.0 - nlo.0 > 50. || nhi.1 - nlo.1 > 50. {
                    break;
                }

                (lo, hi) = (nlo, nhi);
            }

            run_end += 1;
        }

        let (from, to) = (index as f32 * 500., run_end as f32 * 500.);

        if to - from < 120000. {
            index += 1;
            continue;
        }

        let (centre, half) = fit(&points(replay, from, to, true));

        out.push(Stay {
            from: if index == 0 { f32::NEG_INFINITY } else { from },
            to: if run_end + 1 == middles.len() {
                f32::INFINITY
            } else {
                to
            },
            centre,
            half,
        });

        index = run_end + 1;
    }
    out
}

pub fn fit(points: &[(f32, f32)]) -> ((f32, f32), f32) {
    if points.is_empty() {
        return ((100., 100.), 20.);
    }

    let median = |mut values: Vec<f32>| {
        values.sort_by(f32::total_cmp);
        values[values.len() / 2]
    };

    let snap = |value: f32| {
        let round = (value / 50.).round() * 50.;

        if (value - round).abs() <= 10. {
            round
        } else {
            value
        }
    };

    let centre = (
        snap(median(
            points.iter().map(|point_pair| point_pair.0).collect(),
        )),
        snap(median(
            points.iter().map(|point_pair| point_pair.1).collect(),
        )),
    );

    let mut reach: Vec<f32> = points
        .iter()
        .map(|point_pair| {
            (point_pair.0 - centre.0)
                .abs()
                .max((point_pair.1 - centre.1).abs())
        })
        .collect();

    reach.sort_by(f32::total_cmp);
    let index = ((reach.len() as f32 * 0.97) as usize).min(reach.len() - 1);
    let arena = (reach[index] / 5.).ceil() * 5.;
    (centre, (arena + 2.).max(10.))
}

pub fn dir(heading: f32) -> (f32, f32) {
    (heading.sin(), heading.cos())
}

pub fn circle(x: f32, y: f32, radius: f32) -> Vec<(f32, f32)> {
    (0..64)
        .map(|index| {
            let (dx, dy) = dir(index as f32 / 64. * std::f32::consts::TAU);
            (x + dx * radius, y + dy * radius)
        })
        .collect()
}

pub fn outline(telegraph: &Telegraph) -> Vec<(f32, f32)> {
    let (ux, uy) = dir(telegraph.heading);
    let (vx, vy) = (uy, -ux);

    let local = |forward: f32, sideways: f32| {
        (
            telegraph.x + ux * forward + vx * sideways,
            telegraph.y + uy * forward + vy * sideways,
        )
    };

    match telegraph.shape {
        Shape::Circle { radius } => circle(telegraph.x, telegraph.y, radius),
        Shape::Cone { radius, angle } if angle >= std::f32::consts::TAU - 0.01 => {
            circle(telegraph.x, telegraph.y, radius)
        }
        Shape::Cone { radius, angle } => {
            let steps = ((angle * 12.).ceil() as usize).max(4);
            let mut pts = vec![(telegraph.x, telegraph.y)];

            for index in 0..=steps {
                let angle = telegraph.heading - angle / 2. + angle * index as f32 / steps as f32;
                let (dx, dy) = dir(angle);
                pts.push((telegraph.x + dx * radius, telegraph.y + dy * radius));
            }

            pts
        }
        Shape::Line { length, width } => {
            let half_width = width / 2.;
            vec![
                local(0., half_width),
                local(length, half_width),
                local(length, -half_width),
                local(0., -half_width),
            ]
        }
        Shape::Cross { length, width } => {
            let half_width = width / 2.;
            [
                (length, half_width),
                (half_width, half_width),
                (half_width, length),
                (-half_width, length),
                (-half_width, half_width),
                (-length, half_width),
                (-length, -half_width),
                (-half_width, -half_width),
                (-half_width, -length),
                (half_width, -length),
                (half_width, -half_width),
                (length, -half_width),
            ]
            .into_iter()
            .map(|(forward, sideways)| local(forward, sideways))
            .collect()
        }
        _ => Vec::new(),
    }
}

fn polygon(origin: gpui::Point<Pixels>, pts: &[(f32, f32)]) -> Vec<gpui::Point<Pixels>> {
    pts.iter()
        .map(|&(x, y)| origin + point(px(x), px(y)))
        .collect()
}

pub fn paint_telegraphs(
    origin: gpui::Point<Pixels>,
    telegraphs: &[Telegraph],
    window: &mut Window,
) {
    let color = theme::palette().bad;

    let fill = |pts: &[(f32, f32)], opacity: f32, window: &mut Window| {
        let mut path = PathBuilder::fill();
        path.add_polygon(&polygon(origin, pts), true);

        if let Ok(path) = path.build() {
            window.paint_path(path, rgba(color, opacity));
        }
    };

    let edge = |pts: &[(f32, f32)], opacity: f32, window: &mut Window| {
        let mut path = PathBuilder::stroke(px(1.5));
        path.add_polygon(&polygon(origin, pts), true);

        if let Ok(path) = path.build() {
            window.paint_path(path, rgba(color, opacity));
        }
    };

    for telegraph in telegraphs {
        let edge_opacity = (telegraph.opacity * 2.5).min(0.9);

        if let Shape::Donut { inner, outer } = telegraph.shape {
            let (inner_points, outer_points) = (
                circle(telegraph.x, telegraph.y, inner),
                circle(telegraph.x, telegraph.y, outer),
            );

            for index in 0..inner_points.len() {
                let next_index = (index + 1) % inner_points.len();

                fill(
                    &[
                        inner_points[index],
                        outer_points[index],
                        outer_points[next_index],
                        inner_points[next_index],
                    ],
                    telegraph.opacity,
                    window,
                );
            }

            edge(&inner_points, edge_opacity, window);
            edge(&outer_points, edge_opacity, window);
            continue;
        }

        let pts = outline(telegraph);

        if pts.len() >= 3 {
            fill(&pts, telegraph.opacity, window);
            edge(&pts, edge_opacity, window);
        }
    }
}

pub fn scaled(shape: Shape, scale: f32) -> Shape {
    match shape {
        Shape::Circle { radius } => Shape::Circle {
            radius: radius * scale,
        },
        Shape::Donut { inner, outer } => Shape::Donut {
            inner: inner * scale,
            outer: outer * scale,
        },
        Shape::Cone { radius, angle } => Shape::Cone {
            radius: radius * scale,
            angle,
        },
        Shape::Line { length, width } => Shape::Line {
            length: length * scale,
            width: width * scale,
        },
        Shape::Charge { width } => Shape::Charge {
            width: width * scale,
        },
        Shape::Cross { length, width } => Shape::Cross {
            length: length * scale,
            width: width * scale,
        },
    }
}

pub fn rgba(color: u32, opacity: f32) -> Rgba {
    alpha(color, (opacity.clamp(0., 1.) * 255.) as u8)
}
