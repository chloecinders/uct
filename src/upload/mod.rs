mod panels;

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use gpui::{
    Context, Div, Entity, Focusable, FontWeight, IntoElement, Render, SharedString, Window, div,
    prelude::*, px,
};

use crate::fflogs::client::{Account, Choice, Client};
use crate::fflogs::{self, Options, Progress};
use crate::input::{Submitted, TabPressed, TextInput};
use crate::meter::{Meter, Summary};
use crate::scroll::{self, SmoothScroll};
use crate::theme::{self, alpha, clock, numbers, to_rgba};
use crate::time_text::{day_label, today};

struct Job {
    file: PathBuf,
    progress: Mutex<Progress>,
    result: Mutex<Option<Result<String, String>>>,
    cancel: AtomicBool,
}

struct LogFile {
    path: PathBuf,
    day: i64,
    fights: Vec<Fights>,
}

struct Fights {
    zone: String,
    pulls: usize,
    started: String,
    longest_secs: u64,
    cleared: bool,
    files: Vec<PathBuf>,
}

pub struct UploadView {
    meter: Arc<Mutex<Meter>>,
    history_version: Option<u64>,
    client: Arc<Client>,
    account: Option<Account>,
    email: Entity<TextInput>,
    password: Entity<TextInput>,
    logging_in: bool,
    error: Option<String>,
    note: Option<String>,
    region: usize,
    visibility: usize,
    guild: usize,
    files: Vec<LogFile>,
    selected: BTreeSet<PathBuf>,
    job: Option<Arc<Job>>,
    reports: Vec<(PathBuf, String)>,
    scroll: SmoothScroll,
}

impl UploadView {
    pub fn new(meter: Arc<Mutex<Meter>>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let client = Arc::new(Client::new());
        let account = client.saved_account();
        let email = cx.new(|cx| TextInput::new("Email", false, cx));
        let password = cx.new(|cx| TextInput::new("Password", true, cx));

        if let Some(saved) = crate::fflogs::client::saved_email() {
            email.update(cx, |email_input, cx| email_input.set_text(&saved, cx));
        }

        cx.subscribe_in(&email, window, |view, _, _: &Submitted, window, cx| {
            window.focus(&view.password.focus_handle(cx));
        })
        .detach();

        cx.subscribe_in(&email, window, |view, _, _: &TabPressed, window, cx| {
            window.focus(&view.password.focus_handle(cx));
        })
        .detach();

        cx.subscribe_in(&password, window, |view, _, _: &Submitted, _, cx| {
            view.log_in(cx)
        })
        .detach();

        cx.subscribe_in(&password, window, |view, _, _: &TabPressed, window, cx| {
            window.focus(&view.email.focus_handle(cx));
        })
        .detach();

        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(250))
                    .await;
                if this.update(cx, |view, cx| view.tick(cx)).is_err() {
                    break;
                }
            }
        })
        .detach();

        let mut view = UploadView {
            meter,
            history_version: None,
            client,
            account: None,
            email,
            password,
            logging_in: false,
            error: None,
            note: None,
            region: 0,
            visibility: 0,
            guild: 0,
            files: Vec::new(),
            selected: BTreeSet::new(),
            job: None,
            reports: Vec::new(),
            scroll: SmoothScroll::default(),
        };

        if let Some(account) = account {
            view.set_account(account);
        }

        view.refresh_files();
        view
    }

    fn set_account(&mut self, account: Account) {
        self.region = account
            .default_region
            .as_ref()
            .and_then(|region_label| {
                account
                    .regions
                    .iter()
                    .position(|choice| &choice.label == region_label)
            })
            .unwrap_or(0);

        self.visibility = 0;
        self.guild = 0;
        self.account = Some(account);
    }

    fn tick(&mut self, cx: &mut Context<Self>) {
        let version = self.meter.lock().unwrap().history_version();

        if self.history_version != Some(version) {
            self.refresh_files();
            cx.notify();
        }

        let Some(job) = &self.job else {
            return;
        };

        let finished = job.result.lock().unwrap().take();

        if let Some(result) = finished {
            let skipped = job.progress.lock().unwrap().skipped;

            match result {
                Ok(code) => {
                    self.reports.push((job.file.clone(), code));
                    self.note = (skipped > 0).then(|| format!("Some logs could not be read."));
                }
                Err(error) => {
                    if error.contains("logged you out") {
                        self.account = None;
                    }
                    self.error = Some(error);
                }
            }

            self.job = None;
            self.refresh_files();
        }
        cx.notify();
    }

    pub fn refresh_files(&mut self) {
        let meter = self.meter.lock().unwrap();
        self.history_version = Some(meter.history_version());

        let history: Vec<Summary> = meter
            .history()
            .iter()
            .map(|past| past.summary.clone())
            .collect();

        drop(meter);

        let dir = crate::source::log_dir();

        let mut files: Vec<LogFile> = std::fs::read_dir(&dir)
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|entry| {
                let name = entry.file_name().to_string_lossy().into_owned();
                let date = name.strip_prefix("Network_uct_")?.strip_suffix(".log")?;
                let num = |range: std::ops::Range<usize>| date.get(range)?.parse::<i64>().ok();
                let day = uct_shared::time::days_from_civil(
                    num(0..4)?,
                    num(4..6)? as u32,
                    num(6..8)? as u32,
                );

                Some(LogFile {
                    path: entry.path(),
                    day,
                    fights: Vec::new(),
                })
            })
            .collect();
        files.sort_by(|left, right| right.day.cmp(&left.day));
        for snap in &history {
            let day = snap.start_ms.div_euclid(86400000);
            let Some(file) = files.iter_mut().find(|existing| existing.day == day) else {
                continue;
            };

            let zone = if snap.zone.is_empty() {
                "Unknown zone".to_string()
            } else {
                snap.zone.clone()
            };

            let fight_file = snap
                .duty
                .then(|| crate::split::fight_path(snap))
                .filter(|path| path.is_file());

            match file.fights.last_mut() {
                Some(last) if last.zone == zone => {
                    last.files.extend(fight_file);
                    last.pulls += 1;
                    last.longest_secs = last.longest_secs.max(snap.duration_secs);
                    last.cleared |= snap.cleared;
                }
                _ => file.fights.push(Fights {
                    zone,
                    pulls: 1,
                    started: snap.started.clone(),
                    longest_secs: snap.duration_secs,
                    cleared: snap.cleared,
                    files: fight_file.into_iter().collect(),
                }),
            }
        }
        let present: BTreeSet<&PathBuf> = files
            .iter()
            .flat_map(|file| &file.fights)
            .flat_map(|fight| &fight.files)
            .collect();
        self.selected.retain(|path| present.contains(path));
        self.files = files;
    }

    fn log_in(&mut self, cx: &mut Context<Self>) {
        if self.logging_in {
            return;
        }

        let email = self.email.read(cx).text().trim().to_string();
        let password = self.password.read(cx).text().to_string();

        if email.is_empty() || password.is_empty() {
            self.error = Some("Enter your FF Logs email and password.".into());
            cx.notify();
            return;
        }

        self.logging_in = true;
        self.error = None;
        cx.notify();

        let client = self.client.clone();
        let task = cx
            .background_executor()
            .spawn(async move { client.log_in(&email, &password) });

        cx.spawn(async move |this, cx| {
            let result = task.await;

            this.update(cx, |view, cx| {
                view.logging_in = false;

                match result {
                    Ok(account) => {
                        view.password
                            .update(cx, |password_input, cx| password_input.set_text("", cx));
                        view.set_account(account);
                    }
                    Err(error) => view.error = Some(format!("Logging in failed: {error}")),
                }

                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn log_out(&mut self, cx: &mut Context<Self>) {
        let client = self.client.clone();

        cx.background_executor()
            .spawn(async move { client.log_out() })
            .detach();
        self.account = None;

        cx.notify();
    }

    fn start_upload(&mut self, path: PathBuf, parts: Vec<PathBuf>, cx: &mut Context<Self>) {
        let Some(account) = &self.account else {
            return;
        };

        if self.job.is_some() {
            return;
        }

        let pick = |choices: &[Choice], index: usize| {
            choices
                .get(index)
                .or(choices.first())
                .map_or(serde_json::Value::Null, |choice| choice.value.clone())
        };

        let options = Options {
            region: pick(&account.regions, self.region),
            visibility: pick(&account.visibilities, self.visibility),
            guild: account
                .guilds
                .get(self.guild)
                .map(|guild| guild.value.clone())
                .filter(|value| value.as_i64() != Some(-1)),
            description: String::new(),
        };

        let job = Arc::new(Job {
            file: path.clone(),
            progress: Mutex::new(Progress::default()),
            result: Mutex::new(None),
            cancel: AtomicBool::new(false),
        });

        self.error = None;
        self.note = None;
        self.job = Some(job.clone());
        let client = self.client.clone();

        std::thread::Builder::new()
            .name("fflogs upload".into())
            .spawn(move || {
                let result = combine(&parts, &path).and_then(|()| {
                    fflogs::upload(&client, &path, &options, &job.cancel, |progress| {
                        *job.progress.lock().unwrap() = progress;
                    })
                });

                *job.result.lock().unwrap() = Some(result);
            })
            .ok();

        cx.notify();
    }
}

impl Render for UploadView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.scroll.step(window);
        let palette = theme::palette();

        let mut pane = div()
            .id("fflogs")
            .flex_1()
            .min_w(px(0.))
            .h_full()
            .overflow_y_hidden()
            .track_scroll(&self.scroll.handle)
            .on_scroll_wheel(cx.listener(|view, event, window, cx| {
                if view.scroll.wheel(event, window) {
                    cx.notify();
                }
            }))
            .px_6()
            .pt_5()
            .pb_6()
            .flex()
            .flex_col()
            .gap_4()
            .child(
                div()
                    .text_size(px(22.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("FF Logs"),
            );

        if let Some(error) = &self.error {
            pane = pane.child(div().text_color(to_rgba(palette.bad)).child(error.clone()));
        }

        if let Some(note) = &self.note {
            pane = pane.child(
                div()
                    .text_color(to_rgba(palette.text_2))
                    .child(note.clone()),
            );
        }

        let pane = match self.account.clone() {
            None => pane.child(self.login_form(cx)),
            Some(account) => pane
                .child(self.account_row(&account, cx))
                .child(self.settings(&account, cx))
                .child(self.file_list(cx)),
        };

        let bar = scroll::scrollbar(
            "fflogs-bar",
            &self.scroll,
            |view: &mut Self| &mut view.scroll,
            cx,
        );

        div()
            .relative()
            .flex_1()
            .min_w(px(0.))
            .h_full()
            .flex()
            .child(pane)
            .children(bar)
    }
}

fn selection_path(parts: &BTreeSet<PathBuf>) -> PathBuf {
    let stamp = |path: &PathBuf| {
        let name = path.file_name().unwrap_or_default().to_string_lossy();

        name.strip_prefix("Network_uct_")
            .and_then(|stem| stem.get(..15))
            .unwrap_or_default()
            .to_string()
    };

    let first = parts.first().map(stamp).unwrap_or_default();
    let last = parts.last().map(stamp).unwrap_or_default();
    let last_time = last.get(9..).unwrap_or_default();

    crate::split::fights_dir().join("selections").join(format!(
        "Network_uct_{first}-{last_time}_{} fights.log",
        parts.len()
    ))
}

fn combine(parts: &[PathBuf], to: &Path) -> Result<(), String> {
    if parts.is_empty() {
        return Ok(());
    }

    let mut lines = Vec::new();

    for part in parts {
        let text = std::fs::read_to_string(part).map_err(|error| {
            let name = part.file_name().unwrap_or_default().to_string_lossy();
            format!("Couldn't read {name}: {error}")
        })?;

        lines.extend(text.lines().map(str::to_string));
    }

    let lines = crate::act::output::rehash(&lines);

    crate::split::write(to, &lines)
        .map_err(|error| format!("Couldn't write the selection: {error}"))
}
