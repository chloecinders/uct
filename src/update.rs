use std::sync::{Condvar, Mutex};

use velopack::sources::{FileSource, GithubSource, HttpSource};
use velopack::{UpdateCheck, UpdateManager, VelopackApp, VelopackAsset};

use crate::install;

#[derive(Clone, PartialEq)]
pub enum Status {
    NoFeed,
    NotInstalled,
    Idle,
    Checking,
    Downloading(String),
    UpToDate,
    Failed(String),
    Ready(String),
}

static STATUS: Mutex<Status> = Mutex::new(Status::NoFeed);
static VERSION: Mutex<String> = Mutex::new(String::new());
static READY: Mutex<Option<(UpdateManager, VelopackAsset)>> = Mutex::new(None);
static CHECK_REQUESTED: Mutex<bool> = Mutex::new(false);
static WAKE: Condvar = Condvar::new();

pub fn startup() {
    VelopackApp::build()
        .on_before_uninstall_fast_callback(|_| {
            if let install::Status::Installed { dir, .. } = install::status() {
                let _ = install::remove(&dir);
            }
        })
        .run();
}

fn manager(feed: &str) -> Option<UpdateManager> {
    let result = if feed.starts_with("https://github.com/") {
        UpdateManager::new(GithubSource::new(feed, None, false), None, None)
    } else if feed.starts_with("http://") || feed.starts_with("https://") {
        UpdateManager::new(HttpSource::new(feed), None, None)
    } else {
        UpdateManager::new(FileSource::new(feed), None, None)
    };

    result.ok()
}

fn set(status: Status) {
    *STATUS.lock().unwrap() = status;
}

pub fn spawn_checks() {
    *VERSION.lock().unwrap() = env!("CARGO_PKG_VERSION").to_string();

    let Some(feed) = option_env!("UCT_UPDATE_URL").filter(|url| !url.is_empty()) else {
        return;
    };

    let Some(manager) = manager(feed) else {
        set(Status::NotInstalled);
        return;
    };

    *VERSION.lock().unwrap() = manager.get_current_version_as_string();
    set(Status::Idle);

    std::thread::spawn(move || {
        loop {
            *CHECK_REQUESTED.lock().unwrap() = false;
            if check(&manager) {
                return;
            }
            let requested = CHECK_REQUESTED.lock().unwrap();
            drop(WAKE.wait_while(requested, |requested_flag| !*requested_flag));
        }
    });
}

fn check(manager: &UpdateManager) -> bool {
    set(Status::Checking);

    let info = match manager.check_for_updates() {
        Ok(UpdateCheck::UpdateAvailable(info)) => info,
        Ok(_) => {
            set(Status::UpToDate);
            return false;
        }
        Err(error) => {
            set(Status::Failed(error.to_string()));
            return false;
        }
    };

    let version = info.TargetFullRelease.Version.clone();
    set(Status::Downloading(version.clone()));

    if let Err(error) = manager.download_updates(&info, None) {
        set(Status::Failed(error.to_string()));
        return false;
    }

    *READY.lock().unwrap() = Some((manager.clone(), info.TargetFullRelease));
    set(Status::Ready(version));
    true
}

pub fn status() -> Status {
    STATUS.lock().unwrap().clone()
}

pub fn version() -> String {
    VERSION.lock().unwrap().clone()
}

pub fn check_now() {
    if matches!(
        status(),
        Status::Idle | Status::UpToDate | Status::Failed(_)
    ) {
        set(Status::Checking);
        *CHECK_REQUESTED.lock().unwrap() = true;
        WAKE.notify_one();
    }
}

pub fn ready_version() -> Option<String> {
    match status() {
        Status::Ready(version) => Some(version),
        _ => None,
    }
}

pub fn restart() -> Result<(), String> {
    let ready = READY.lock().unwrap();
    let Some((manager, asset)) = ready.as_ref() else {
        return Err("no update is downloaded".into());
    };

    manager
        .wait_exit_then_apply_updates(asset, true, true, std::iter::empty::<&str>())
        .map_err(|error| format!("starting the updater: {error}"))
}
