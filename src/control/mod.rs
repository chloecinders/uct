mod detail;
mod header;
mod hook;
mod list;
mod timeline;

use std::collections::HashSet;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use gpui::{
    Context, Entity, IntoElement, Pixels, Point, Render, ScrollHandle, SharedString, Window, div,
    prelude::*, px,
};
use uct_shared::Mapping;

use crate::app_icon;
use crate::inject;
use crate::install;
use crate::meter::{Detail, Meter, Past, Snapshot};
use crate::replay::ReplayView;
use crate::scroll::{self, SmoothScroll};
use crate::settings;
use crate::theme::{self, to_rgba};
use crate::update;
use crate::upload::UploadView;

pub struct ControlView {
    mapping: Arc<Mapping>,
    meter: Arc<Mutex<Meter>>,
    target: String,
    game_pid: Option<u32>,
    injecting: bool,
    error: Option<String>,
    history: Vec<Past>,
    history_version: Option<u64>,
    processing: bool,
    opened: Option<(i64, Arc<Snapshot>)>,
    loading: Option<i64>,
    current: Option<Snapshot>,
    selected: Selection,
    expanded: HashSet<String>,
    zoom: [u32; 2],
    timeline_scroll: [ScrollHandle; 2],
    pan: Option<(usize, Pixels, Pixels)>,
    timeline_hover: [Option<(usize, Point<Pixels>)>; 2],
    list_scroll: SmoothScroll,
    detail_scroll: SmoothScroll,
    settings_scroll: SmoothScroll,
    show_fflogs: bool,
    fflogs: Option<Entity<UploadView>>,
    show_settings: bool,
    auto_injected: Option<u32>,
    install: Option<install::Status>,
    install_error: Option<String>,
    game_was_running: Option<bool>,
    install_update_due: Option<Instant>,
    install_update_failed: bool,
    toast: Option<(SharedString, Instant)>,
    replay: Option<Entity<ReplayView>>,
    reload: Option<Reload>,
    update_ready: Option<String>,
}

struct Reload {
    started: Instant,
    inject: bool,
}

#[derive(Clone, Copy, PartialEq)]
enum Selection {
    Latest,
    Past(usize),
}

impl ControlView {
    pub fn new(
        mapping: Arc<Mapping>,
        meter: Arc<Mutex<Meter>>,
        target: String,
        cx: &mut Context<Self>,
    ) -> Self {
        cx.spawn(async move |this, cx| {
            loop {
                if this.update(cx, |view, cx| view.tick(cx)).is_err() {
                    break;
                }
                cx.background_executor()
                    .timer(Duration::from_millis(500))
                    .await;
            }
        })
        .detach();

        Self {
            mapping,
            meter,
            target,
            game_pid: None,
            injecting: false,
            error: None,
            history: Vec::new(),
            history_version: None,
            processing: false,
            opened: None,
            loading: None,
            current: None,
            selected: Selection::Latest,
            expanded: HashSet::new(),
            zoom: [1, 1],
            timeline_scroll: Default::default(),
            pan: None,
            timeline_hover: [None; 2],
            list_scroll: SmoothScroll::default(),
            detail_scroll: SmoothScroll::default(),
            settings_scroll: SmoothScroll::default(),
            show_fflogs: false,
            fflogs: None,
            show_settings: false,
            auto_injected: None,
            install: None,
            install_error: None,
            game_was_running: None,
            install_update_due: None,
            install_update_failed: false,
            toast: None,
            replay: None,
            reload: None,
            update_ready: None,
        }
    }

    fn tick(&mut self, cx: &mut Context<Self>) {
        self.game_pid = inject::find_process(&self.target);

        let meter = self.meter.lock().unwrap();
        let snap = meter.snapshot();

        self.current = snap.active.then_some(snap);
        self.processing = meter.processing();

        if self.history_version != Some(meter.history_version()) {
            self.history_version = Some(meter.history_version());

            let selected = match self.selected {
                Selection::Past(index) => self
                    .history
                    .get(index)
                    .map(|past| past.summary.started.clone()),
                Selection::Latest => None,
            };

            self.history = meter.history().to_vec();
            self.selected = selected
                .and_then(|started| {
                    self.history
                        .iter()
                        .position(|past| past.summary.started == started)
                })
                .map_or(Selection::Latest, Selection::Past);
        }

        drop(meter);

        self.step_reload(cx);
        self.auto_inject(cx);
        let running = self.game_pid.is_some();

        if self.game_was_running != Some(running) {
            self.install_update_due = (!running).then(Instant::now);
            self.install_update_failed = false;
            self.game_was_running = Some(running);
        }

        if self
            .install_update_due
            .is_some_and(|due| Instant::now() >= due)
        {
            self.update_install();
        }

        if self.update_ready.is_none() {
            self.update_ready = update::ready_version();
        }

        if self
            .toast
            .as_ref()
            .is_some_and(|(_, until)| Instant::now() >= *until)
        {
            self.toast = None;
        }
        cx.notify();
    }

    pub fn settings_changed(&mut self, cx: &mut Context<Self>) {
        if let Selection::Past(index) = self.selected
            && self
                .history
                .get(index)
                .is_some_and(|past| !settings::listed(&past.summary))
        {
            self.selected = Selection::Latest;
        }

        cx.notify();
    }

    pub fn reset_overlay_position(&mut self, cx: &mut Context<Self>) {
        settings::reset_position(self.mapping.header());
        cx.notify();
    }

    fn sync_replay(&mut self, cx: &mut Context<Self>) {
        let wanted = self.shown().and_then(|snapshot| snapshot.replay.clone());
        let Some(wanted) = wanted else {
            self.replay = None;
            return;
        };

        let current = self
            .replay
            .as_ref()
            .is_some_and(|replay| std::sync::Arc::ptr_eq(replay.read(cx).replay(), &wanted.0));
        if !current {
            self.replay = Some(cx.new(|_| ReplayView::new(wanted.0)));
        }
    }

    fn current_listed(&self) -> bool {
        self.current.as_ref().is_some_and(|snap| {
            let mut summary = snap.summary();
            summary.incomplete = false;
            settings::listed(&summary)
        })
    }

    fn last_listed(&self) -> Option<usize> {
        self.history
            .iter()
            .rposition(|past| settings::listed(&past.summary))
    }

    fn shown_past(&self) -> Option<&Past> {
        match self.selected {
            Selection::Latest if self.current_listed() => None,
            Selection::Latest => self.history.get(self.last_listed()?),
            Selection::Past(index) => self.history.get(index),
        }
    }

    fn shown(&self) -> Option<&Snapshot> {
        if self.selected == Selection::Latest && self.current_listed() {
            return self.current.as_ref();
        }

        let past = self.shown_past()?;

        match &past.detail {
            Detail::Loaded(snap) => Some(snap),
            Detail::File(_) => self
                .opened
                .as_ref()
                .filter(|(start, _)| *start == past.summary.start_ms)
                .map(|(_, snap)| &**snap),
            Detail::None => None,
        }
    }

    fn sync_opened(&mut self, cx: &mut Context<Self>) {
        let wanted = self.shown_past().and_then(|past| match &past.detail {
            Detail::File(range) => Some((past.summary.start_ms, range.clone())),
            _ => None,
        });

        let Some((start, range)) = wanted else {
            self.opened = None;
            return;
        };

        if self
            .opened
            .as_ref()
            .is_some_and(|(opened_start, _)| *opened_start == start)
        {
            return;
        }

        self.opened = None;

        if self.loading == Some(start) {
            return;
        }

        self.loading = Some(start);

        let task = cx
            .background_executor()
            .spawn(async move { crate::source::load_encounter(&range, start) });

        cx.spawn(async move |this, cx| {
            let snap = task.await;

            this.update(cx, |view, cx| {
                if view.loading == Some(start) {
                    view.loading = None;
                }

                let still_shown = view
                    .shown_past()
                    .is_some_and(|past| past.summary.start_ms == start);

                if still_shown {
                    view.opened = snap.map(|snapshot| (start, snapshot));
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }
}
impl Render for ControlView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        app_icon::sync(window);
        self.sync_opened(cx);
        self.sync_replay(cx);
        self.list_scroll.step(window);
        self.detail_scroll.step(window);
        self.settings_scroll.step(window);

        if self.processing {
            window.request_animation_frame();
        }

        let list_bar = scroll::scrollbar(
            "encounters-bar",
            &self.list_scroll,
            |view: &mut Self| &mut view.list_scroll,
            cx,
        );

        let palette = theme::palette();

        let toast = self.toast.as_ref().map(|(text, _)| {
            div()
                .px_3()
                .py_2()
                .bg(to_rgba(palette.panel))
                .border_1()
                .border_color(to_rgba(palette.line))
                .text_color(to_rgba(palette.text))
                .child(text.clone())
        });

        let error = self.error.as_ref().map(|error| {
            div()
                .id("error")
                .px_3()
                .py_2()
                .bg(to_rgba(palette.panel))
                .border_1()
                .border_color(to_rgba(palette.bad))
                .text_color(to_rgba(palette.bad))
                .cursor_pointer()
                .child(error.clone())
                .on_click(cx.listener(|view, _, _, cx| {
                    view.error = None;
                    cx.notify();
                }))
        });

        let notices = div()
            .absolute()
            .right(px(16.))
            .bottom(px(16.))
            .max_w(px(480.))
            .flex()
            .flex_col()
            .items_end()
            .gap_2()
            .text_size(px(12.))
            .children(error)
            .children(toast);
        div()
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .bg(to_rgba(theme::palette().bg))
            .font_family("Quicksand")
            .text_color(to_rgba(theme::palette().text))
            .text_size(px(13.))
            .child(self.header(window, cx))
            .child(
                div()
                    .flex_1()
                    .min_h(px(0.))
                    .flex()
                    .child(
                        div()
                            .relative()
                            .flex_none()
                            .h_full()
                            .flex()
                            .child(self.encounter_list(cx))
                            .children(list_bar),
                    )
                    .map(|detail| {
                        if self.show_settings {
                            let bar = scroll::scrollbar(
                                "settings-bar",
                                &self.settings_scroll,
                                |view: &mut Self| &mut view.settings_scroll,
                                cx,
                            );

                            detail.child(
                                div()
                                    .relative()
                                    .flex_1()
                                    .min_w(px(0.))
                                    .h_full()
                                    .flex()
                                    .child(
                                        div()
                                            .id("settings-scroll")
                                            .flex_1()
                                            .min_w(px(0.))
                                            .h_full()
                                            .flex()
                                            .flex_col()
                                            .overflow_y_hidden()
                                            .track_scroll(&self.settings_scroll.handle)
                                            .on_scroll_wheel(cx.listener(
                                                |view, event, window, cx| {
                                                    if view.settings_scroll.wheel(event, window) {
                                                        cx.notify();
                                                    }
                                                },
                                            ))
                                            .child(settings::panel(
                                                self.install.clone(),
                                                self.install_error.clone(),
                                                self.locked(),
                                                self.hidden(),
                                                (self.attached() || self.reload.is_some())
                                                    .then_some(self.reload.is_some()),
                                                cx,
                                            )),
                                    )
                                    .children(bar),
                            )
                        } else if self.show_fflogs {
                            let panel = self
                                .fflogs
                                .get_or_insert_with(|| {
                                    let meter = self.meter.clone();
                                    cx.new(|cx| UploadView::new(meter, window, cx))
                                })
                                .clone();

                            detail.child(panel)
                        } else {
                            let bar = scroll::scrollbar(
                                "detail-bar",
                                &self.detail_scroll,
                                |view: &mut Self| &mut view.detail_scroll,
                                cx,
                            );

                            detail.child(
                                div()
                                    .relative()
                                    .flex_1()
                                    .min_w(px(0.))
                                    .h_full()
                                    .flex()
                                    .child(self.detail(window, cx))
                                    .children(bar),
                            )
                        }
                    }),
            )
            .child(notices)
    }
}
