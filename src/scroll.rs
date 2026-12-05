use std::time::Instant;

use gpui::{
    AnyElement, Context, DragMoveEvent, MouseButton, MouseDownEvent, Pixels, Render, ScrollHandle,
    ScrollWheelEvent, Window, div, point, prelude::*, px,
};

use crate::theme::{self, to_rgba};

#[derive(Default)]
pub struct SmoothScroll {
    pub handle: ScrollHandle,
    target: Option<f32>,
    last_frame: Option<Instant>,
    grab: f32,
}

impl SmoothScroll {
    pub fn wheel(&mut self, event: &ScrollWheelEvent, window: &Window) -> bool {
        let dy = f32::from(event.delta.pixel_delta(window.line_height()).y);
        let max = f32::from(self.handle.max_offset().height);
        let from = self.target.unwrap_or(f32::from(self.handle.offset().y));

        let target = (from + dy).clamp(-max, 0.);
        if target == from {
            return false;
        }

        self.target = Some(target);
        true
    }

    pub fn step(&mut self, window: &mut Window) {
        let Some(target) = self.target else {
            return;
        };

        let now = Instant::now();
        let dt = self
            .last_frame
            .map_or(1. / 60., |last_time| (now - last_time).as_secs_f32())
            .min(0.25);

        self.last_frame = Some(now);

        let max = f32::from(self.handle.max_offset().height);
        let target = target.clamp(-max, 0.);
        let offset = self.handle.offset();
        let y = f32::from(offset.y);
        let next = y + (target - y) * (1. - (-20. * dt).exp());

        if (target - next).abs() < 0.5 {
            self.handle.set_offset(point(offset.x, px(target)));
            self.stop();
        } else {
            self.handle.set_offset(point(offset.x, px(next)));
            window.request_animation_frame();
        }
    }

    fn stop(&mut self) {
        self.target = None;
        self.last_frame = None;
    }

    fn geometry(&self) -> Option<(f32, f32, f32, f32)> {
        let view_h = f32::from(self.handle.bounds().size.height);
        let max = f32::from(self.handle.max_offset().height);

        if view_h <= 0. || max < 1. {
            return None;
        }

        let thumb_h = (view_h / (view_h + max) * view_h).clamp(24f32.min(view_h), view_h);
        let top = (-f32::from(self.handle.offset().y) / max).clamp(0., 1.) * (view_h - thumb_h);
        Some((view_h, max, thumb_h, top))
    }

    fn seek(&mut self, y: Pixels) {
        let Some((view_h, max, thumb_h, _)) = self.geometry() else {
            return;
        };

        self.stop();
        let room = view_h - thumb_h;
        let top = (f32::from(y - self.handle.bounds().origin.y) - self.grab).clamp(0., room);
        let frac = if room > 0. { top / room } else { 0. };
        let x = self.handle.offset().x;
        self.handle.set_offset(point(x, px(-frac * max)));
    }
}

pub struct ScrollbarDrag(&'static str);

pub struct NoDragPreview;

impl Render for NoDragPreview {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        gpui::Empty
    }
}

pub fn scrollbar<V: 'static>(
    id: &'static str,
    scroll: &SmoothScroll,
    get: fn(&mut V) -> &mut SmoothScroll,
    cx: &mut Context<V>,
) -> Option<AnyElement> {
    let (_, _, thumb_h, top) = scroll.geometry()?;

    Some(
        div()
            .id(id)
            .absolute()
            .top_0()
            .right_0()
            .w(px(8.))
            .h_full()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |view, event: &MouseDownEvent, _, cx| {
                    let scroll = get(view);
                    let Some((_, _, thumb_h, top)) = scroll.geometry() else {
                        return;
                    };

                    let local = f32::from(event.position.y - scroll.handle.bounds().origin.y);

                    if local >= top && local <= top + thumb_h {
                        scroll.grab = local - top;
                    } else {
                        scroll.grab = thumb_h / 2.;
                        scroll.seek(event.position.y);
                    }

                    cx.stop_propagation();
                    cx.notify();
                }),
            )
            .on_drag(ScrollbarDrag(id), |_, _, _, cx| cx.new(|_| NoDragPreview))
            .on_drag_move(
                cx.listener(move |view, event: &DragMoveEvent<ScrollbarDrag>, _, cx| {
                    if event.drag(cx).0 == id {
                        get(view).seek(event.event.position.y);
                        cx.notify();
                    }
                }),
            )
            .child(
                div()
                    .absolute()
                    .left_0()
                    .top(px(top))
                    .w_full()
                    .h(px(thumb_h))
                    .bg(to_rgba(theme::palette().text_3)),
            )
            .into_any_element(),
    )
}
