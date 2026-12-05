use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use retour::RawDetour;

use crate::log;

struct Installed {
    detour: RawDetour,
    target: usize,
    entry_after_patch: [u8; 16],
    name: &'static str,
}

unsafe impl Send for Installed {}

pub struct Detours {
    installed: Mutex<Vec<Installed>>,
    disabled: Mutex<Vec<Installed>>,
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

fn read_entry(target: usize) -> [u8; 16] {
    let mut bytes = [0u8; 16];
    unsafe { std::ptr::copy_nonoverlapping(target as *const u8, bytes.as_mut_ptr(), 16) };
    bytes
}

impl Detours {
    pub const fn new() -> Self {
        Self {
            installed: Mutex::new(Vec::new()),
            disabled: Mutex::new(Vec::new()),
        }
    }

    pub fn install(
        &self,
        target: usize,
        hook: *const (),
        trampoline: &AtomicUsize,
        name: &'static str,
    ) -> Result<(), String> {
        let detour = unsafe {
            RawDetour::new(target as *const (), hook).and_then(|detour| {
                trampoline.store(detour.trampoline() as *const () as usize, Ordering::Release);
                detour.enable()?;
                Ok(detour)
            })
        }
        .map_err(|e| format!("detouring {name}: {e}"))?;

        lock(&self.installed).push(Installed {
            detour,
            target,
            entry_after_patch: read_entry(target),
            name,
        });

        Ok(())
    }

    pub fn uninstall(&self) -> bool {
        let mut complete = true;

        for detour in lock(&self.installed).drain(..) {
            if read_entry(detour.target) != detour.entry_after_patch {
                log::write(&format!("{} was hooked again; ignoring", detour.name));

                std::mem::forget(detour.detour);
                complete = false;
                continue;
            }

            match unsafe { detour.detour.disable() } {
                Ok(()) => lock(&self.disabled).push(detour),
                Err(e) => {
                    log::write(&format!("removing {} detour failed: {e}", detour.name));
                    std::mem::forget(detour.detour);

                    complete = false;
                }
            }
        }
        complete
    }

    pub fn shutdown(&self) {
        lock(&self.disabled).clear();
    }
}
