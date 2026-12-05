mod actions;
mod arena;
mod paint;

use std::cell::Cell;
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Instant;

use gpui::{
    AnyElement, Bounds, Context, DragMoveEvent, FontWeight, IntoElement, MouseButton,
    MouseDownEvent, PathBuilder, Pixels, Render, Rgba, ScrollStrategy, SharedString,
    UniformListScrollHandle, Window, canvas, div, img, point, prelude::*, px, uniform_list,
};

use crate::act::aoe::Shape;
use crate::positions::{Mark, Replay, Side};
use crate::scroll::{self, SmoothScroll};
use crate::theme::{self, alpha, numbers, to_rgba};
use crate::time_text::offset;
use crate::widgets::{Tooltip, icon_button};

use paint::*;

pub struct ReplayView {
    replay: Arc<Replay>,
    ms: f32,
    playing: bool,
    speed: f32,
    last_frame: Option<Instant>,
    centre: (f32, f32),
    half: f32,
    stays: Vec<Stay>,
    scrubber: Rc<Cell<Bounds<Pixels>>>,
    zoom: u32,
    pan: (f32, f32),
    pan_start: Option<(gpui::Point<Pixels>, (f32, f32))>,
    arena_scale: Cell<f32>,
    action_runs: Vec<(usize, usize)>,
    actions_scroll: UniformListScrollHandle,
    actions_bar: SmoothScroll,
    followed: Option<usize>,
}

impl ReplayView {
    pub fn new(replay: Arc<Replay>) -> Self {
        let (centre, half) = view(&replay);
        let stays = stays(&replay);
        let mut action_runs: Vec<(usize, usize)> = Vec::new();

        for (index, action) in replay.actions.iter().enumerate() {
            match action_runs.last_mut() {
                Some((first, count))
                    if replay.actions[*first].ability == action.ability
                        && replay.actions[*first].caster == action.caster =>
                {
                    *count += 1
                }
                _ => action_runs.push((index, 1)),
            }
        }

        let actions_scroll = UniformListScrollHandle::new();
        let mut actions_bar = SmoothScroll::default();
        actions_bar.handle = actions_scroll.0.borrow().base_handle.clone();

        Self {
            replay,
            ms: 0.,
            playing: false,
            speed: 1.,
            last_frame: None,
            centre,
            half,
            stays,
            action_runs,
            scrubber: Rc::default(),
            zoom: 1,
            pan: (0., 0.),
            pan_start: None,
            arena_scale: Cell::new(1.),
            actions_scroll,
            actions_bar,
            followed: None,
        }
    }

    pub fn replay(&self) -> &Arc<Replay> {
        &self.replay
    }

    fn duration(&self) -> f32 {
        self.replay.duration_ms.max(1) as f32
    }

    fn toggle(&mut self, cx: &mut Context<Self>) {
        self.playing = !self.playing;

        if self.playing && self.ms >= self.duration() {
            self.ms = 0.;
        }

        self.last_frame = None;
        cx.notify();
    }

    fn seek_to(&mut self, x: Pixels, cx: &mut Context<Self>) {
        let bounds = self.scrubber.get();
        let width = f32::from(bounds.size.width);

        if width <= 0. {
            return;
        }

        let frac = (f32::from(x - bounds.origin.x) / width).clamp(0., 1.);
        self.ms = frac * self.duration();
        self.last_frame = None;

        cx.notify();
    }

    fn set_zoom(&mut self, zoom: u32, cx: &mut Context<Self>) {
        self.zoom = zoom;

        if zoom == 1 {
            self.pan = (0., 0.);
        }

        cx.notify();
    }

    fn party_middle(&self) -> Option<(f32, f32)> {
        let (mut sx, mut sy, mut count) = (0., 0., 0);
        let mut time = self.ms - 2000. / 2.;

        while time <= self.ms + 2000. / 2. {
            let at = time.clamp(0., self.duration());

            for actor in &self.replay.actors {
                if actor.side != Side::Party || actor.dead_at(at) {
                    continue;
                }

                if let Some(sample) = actor.at(at) {
                    sx += sample.x;
                    sy += sample.y;
                    count += 1;
                }
            }
            time += 250.;
        }
        (count > 0).then(|| (sx / count as f32, sy / count as f32))
    }

    fn advance(&mut self, window: &mut Window) {
        if !self.playing {
            return;
        }

        let now = Instant::now();

        if let Some(last) = self.last_frame {
            self.ms += (now - last).as_secs_f32() * 1000. * self.speed;
        }

        self.last_frame = Some(now);

        if self.ms >= self.duration() {
            self.ms = self.duration();
            self.playing = false;
            self.last_frame = None;
        } else {
            window.request_animation_frame();
        }
    }

    fn controls(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = theme::palette();

        let play = if self.playing {
            icon_button("replay-play", '\u{E769}', "Pause", false)
        } else {
            icon_button("replay-play", '\u{E768}', "Play", false)
        }
        .on_click(cx.listener(|view, _, _, cx| view.toggle(cx)));

        let time = format!(
            "{} / {}",
            offset((self.ms / 1000.) as i64),
            offset((self.duration() / 1000.) as i64)
        );

        let speeds = [1., 2., 4., 8.].iter().map(|&speed| {
            let selected = speed == self.speed;

            div()
                .id(SharedString::from(format!("replay-speed-{speed}")))
                .px_2()
                .h(px(28.))
                .flex()
                .items_center()
                .cursor_pointer()
                .font(numbers(FontWeight::NORMAL))
                .text_color(to_rgba(if selected {
                    palette.text
                } else {
                    palette.text_3
                }))
                .when(selected, |element| element.bg(to_rgba(palette.secondary)))
                .when(!selected, |element| {
                    element.hover(|style| style.bg(to_rgba(theme::palette().panel_hover)))
                })
                .child(format!("{speed}x"))
                .on_click(cx.listener(move |view, _, _, cx| {
                    view.speed = speed;
                    cx.notify();
                }))
        });

        div()
            .flex()
            .items_center()
            .gap_2()
            .pb_2()
            .child(play)
            .child(
                div()
                    .w(px(96.))
                    .font(numbers(FontWeight::NORMAL))
                    .text_color(to_rgba(palette.text_2))
                    .child(time),
            )
            .child(div().flex().children(speeds))
            .child(div().flex_1())
            .child(
                icon_button("replay-zoom-out", '\u{E71F}', "Zoom out", false)
                    .when(self.zoom == 1, |element| element.opacity(0.4))
                    .on_click(
                        cx.listener(|view, _, _, cx| view.set_zoom((view.zoom / 2).max(1), cx)),
                    ),
            )
            .child(
                div()
                    .w(px(28.))
                    .text_center()
                    .font(numbers(FontWeight::NORMAL))
                    .text_color(to_rgba(palette.text_2))
                    .child(format!("{}x", self.zoom)),
            )
            .child(
                icon_button("replay-zoom-in", '\u{E8A3}', "Zoom in", false)
                    .when(self.zoom == 16, |element| element.opacity(0.4))
                    .on_click(
                        cx.listener(|view, _, _, cx| view.set_zoom((view.zoom * 2).min(16), cx)),
                    ),
            )
    }

    fn camera(&self) -> ((f32, f32), f32) {
        let (window_start, window_end) = (self.ms - 3000. / 2., self.ms + 3000. / 2.);
        let (mut x, mut y, mut half, mut covered) = (0., 0., 0., 0.);

        for stay in &self.stays {
            let weight = (stay.to.min(window_end) - stay.from.max(window_start)).max(0.) / 3000.;
            x += stay.centre.0 * weight;
            y += stay.centre.1 * weight;
            half += stay.half * weight;
            covered += weight;
        }

        let rest = (1. - covered).max(0.);

        (
            (x + self.centre.0 * rest, y + self.centre.1 * rest),
            half + self.half * rest,
        )
    }

    fn zoomed_camera(&self) -> ((f32, f32), f32) {
        let (centre, half) = self.camera();

        if self.zoom == 1 {
            return (centre, half);
        }

        let (mx, my) = self.party_middle().unwrap_or(centre);
        let zoomed = (half / self.zoom as f32).max(6.).min(half);

        ((mx + self.pan.0, my + self.pan.1), zoomed)
    }
}

impl Render for ReplayView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.advance(window);

        let viewport = window.viewport_size();
        let side = (f32::from(viewport.width) - 270. - 48. - 240. - 12.)
            .min((f32::from(viewport.height) - 160.).max(320.))
            .clamp(240., 760.);
        let list_height = side + 4. + 14. + 16.;

        div().flex().flex_col().child(self.controls(cx)).child(
            div()
                .flex()
                .gap(px(12.))
                .child(self.action_list(list_height, cx))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .child(self.arena(side, cx))
                        .child(self.scrubber(side, cx)),
                ),
        )
    }
}

struct ScrubDrag;
struct ArenaDrag;

struct NoPreview;

impl Render for NoPreview {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        gpui::Empty
    }
}
