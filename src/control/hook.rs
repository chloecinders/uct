use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use gpui::Context;
use uct_shared::UnloadRequest;

use crate::inject;
use crate::install;
use crate::settings;
use crate::update;

use super::{ControlView, Reload};

impl ControlView {
    pub fn update_install(&mut self) {
        self.install_update_due = None;
        let status = install::status();

        let install::Status::Installed {
            dir,
            current: false,
        } = &status
        else {
            self.install = Some(status);
            return;
        };

        match install::install(dir) {
            Ok(()) => {
                if self.install_update_failed {
                    self.install_error = None;
                }

                self.toast = Some((
                    "In-game recording updated to this version".into(),
                    Instant::now() + Duration::from_secs(5),
                ));
            }
            Err(error) => {
                self.install_error = Some(format!(
                    "Updating in-game recording failed, retrying: {error}"
                ));
                self.install_update_failed = true;
                self.install_update_due = Some(Instant::now() + Duration::from_secs(3));
            }
        }
        self.install = Some(install::status());
    }

    pub fn restart_for_update(&mut self, cx: &mut Context<Self>) {
        match update::restart() {
            Ok(()) => cx.quit(),
            Err(error) => {
                self.error = Some(format!("Updating failed: {error}"));
                cx.notify();
            }
        }
    }

    pub fn set_installed(&mut self, on: bool, cx: &mut Context<Self>) {
        if self.game_pid.is_some() {
            self.install_error =
                Some("In-game recording can only be removed when the game is closed.".into());

            cx.notify();
            return;
        }

        let result = match (on, install::status()) {
            (true, install::Status::NotInstalled(dir) | install::Status::Installed { dir, .. }) => {
                install::install(&dir)
            }
            (false, install::Status::Installed { dir, .. }) => install::remove(&dir),
            _ => Ok(()),
        };

        self.install_error = result.err();
        self.install = Some(install::status());
        cx.notify();
    }

    pub fn auto_inject(&mut self, cx: &mut Context<Self>) {
        let Some(pid) = self.game_pid else { return };
        if self.auto_injected == Some(pid) {
            return;
        }

        if self.attached() {
            self.auto_injected = Some(pid);
            return;
        }

        if !settings::auto_inject() || self.injecting {
            return;
        }

        if inject::process_age(pid).is_some_and(|age| age >= Duration::from_secs(20)) {
            self.auto_injected = Some(pid);
            self.inject(cx);
        }
    }

    pub fn attached(&self) -> bool {
        let hook_pid = self.mapping.header().hook_pid.load(Ordering::Acquire);
        hook_pid != 0 && Some(hook_pid) == self.game_pid
    }

    pub fn unload(&mut self, cx: &mut Context<Self>) {
        self.mapping
            .header()
            .unload_request
            .store(UnloadRequest::Unload as u32, Ordering::Release);

        self.auto_injected = self.game_pid;
        cx.notify();
    }

    pub fn reload(&mut self, cx: &mut Context<Self>) {
        let Some(pid) = self.game_pid else { return };

        if self.reload.is_some() || !self.attached() {
            return;
        }

        let resident = inject::resident_hook(pid);

        if resident {
            if !inject::loader_reloads(pid) {
                self.error = Some(
                    "The game was started with an older uct loader, restart the game to reload the hook"
                        .into(),
                );

                cx.notify();
                return;
            }

            let copied = match install::status() {
                install::Status::Installed { dir, .. } => install::update_hook(&dir),
                _ => Err("the game folder's uct loader is missing".into()),
            };

            if let Err(error) = copied {
                self.error = Some(format!("Reloading the hook failed: {error}"));
                cx.notify();
                return;
            }
        }

        let request = if resident {
            UnloadRequest::Reload
        } else {
            UnloadRequest::Unload
        };

        self.mapping
            .header()
            .unload_request
            .store(request as u32, Ordering::Release);

        self.auto_injected = self.game_pid;
        self.reload = Some(Reload {
            started: Instant::now(),
            inject: !resident,
        });

        self.error = None;
        cx.notify();
    }

    pub fn step_reload(&mut self, cx: &mut Context<Self>) {
        let Some(reload) = &mut self.reload else {
            return;
        };

        if reload.started.elapsed() >= Duration::from_secs(60) {
            self.reload = None;
            self.error =
                Some("Reloading the hook timed out, see uct_hook.log in the temp folder".into());
            return;
        }

        let header = self.mapping.header();

        if UnloadRequest::from_u32(header.unload_request.load(Ordering::Acquire))
            != UnloadRequest::None
        {
            return;
        }

        if reload.inject {
            if header.hook_pid.load(Ordering::Acquire) == 0 && !self.injecting {
                reload.inject = false;
                self.inject(cx);
            }
            return;
        }

        if !self.injecting && self.attached() {
            self.reload = None;
            self.error = None;
            self.toast = Some((
                "Hook reloaded".into(),
                Instant::now() + Duration::from_secs(5),
            ));
        }
    }

    pub fn locked(&self) -> bool {
        self.mapping.header().locked.load(Ordering::Acquire) != 0
    }

    pub fn inject(&mut self, cx: &mut Context<Self>) {
        let Some(pid) = self.game_pid else { return };

        if self.injecting {
            return;
        }

        if inject::resident_hook(pid) {
            self.mapping
                .header()
                .unload_request
                .store(UnloadRequest::None as u32, Ordering::Release);

            self.error = None;
            cx.notify();
            return;
        }

        let dll = match inject::hook_dll_path() {
            Ok(dll) => dll,
            Err(error) => {
                self.error = Some(error);
                cx.notify();
                return;
            }
        };

        self.injecting = true;
        self.error = None;
        cx.notify();

        let task = cx
            .background_executor()
            .spawn(async move { inject::inject(pid, &dll) });

        cx.spawn(async move |this, cx| {
            let result = task.await;

            this.update(cx, |view, cx| {
                view.injecting = false;

                if result.is_err() {
                    view.reload = None;
                }

                view.error = result
                    .err()
                    .map(|error| format!("Injection failed: {error}"));

                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    pub fn hidden(&self) -> bool {
        self.mapping.header().hidden.load(Ordering::Acquire) != 0
    }

    pub fn toggle_hidden(&mut self, cx: &mut Context<Self>) {
        let hidden = !self.hidden();

        self.mapping
            .header()
            .hidden
            .store(hidden as u32, Ordering::Release);

        cx.notify();
    }

    pub fn toggle_lock(&mut self, cx: &mut Context<Self>) {
        let locked = !self.locked();

        self.mapping
            .header()
            .locked
            .store(locked as u32, Ordering::Release);

        cx.notify();
    }
}
