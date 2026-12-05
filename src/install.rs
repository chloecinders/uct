use std::path::{Path, PathBuf};

use crate::inject;

#[derive(Clone, PartialEq)]
pub enum Status {
    NoGame,
    NotInstalled(PathBuf),
    Installed { dir: PathBuf, current: bool },
    Foreign(PathBuf),
}

fn built_loader() -> Result<PathBuf, String> {
    let built = std::env::current_exe()
        .map_err(|error| error.to_string())?
        .with_file_name("uct_loader.dll");
    if !built.exists() {
        return Err(format!(
            "{} not found, build the loader crate",
            built.display()
        ));
    }
    Ok(built)
}

pub fn status() -> Status {
    let Some(dir) = crate::act::names::game_dir() else {
        return Status::NoGame;
    };

    let loader = dir.join("version.dll");
    let Ok(installed) = std::fs::read(&loader) else {
        return Status::NotInstalled(dir);
    };

    if !installed
        .windows(25)
        .any(|window| window == b"uct game folder loader v1")
    {
        return Status::Foreign(dir);
    }

    let same = |path: Result<PathBuf, String>, installed: &Path| {
        path.ok()
            .and_then(|path| std::fs::read(path).ok())
            .is_some_and(|built| {
                std::fs::read(installed).is_ok_and(|installed_bytes| installed_bytes == built)
            })
    };

    let current =
        same(built_loader(), &loader) && same(inject::hook_dll_path(), &dir.join("uct_hook.dll"));

    Status::Installed { dir, current }
}

pub fn update_hook(dir: &Path) -> Result<(), String> {
    let hook = inject::hook_dll_path()?;
    std::fs::copy(&hook, dir.join("uct_hook.dll"))
        .map(|_| ())
        .map_err(|error| format!("copying uct_hook.dll into the game folder: {error}"))
}

pub fn install(dir: &Path) -> Result<(), String> {
    let loader = built_loader()?;
    let hook = inject::hook_dll_path()?;
    let copy = |from: &Path, name: &str| {
        std::fs::copy(from, dir.join(name))
            .map(|_| ())
            .map_err(|error| format!("copying {name} into the game folder: {error}"))
    };

    copy(&hook, "uct_hook.dll")?;
    copy(&loader, "version.dll")
}

pub fn remove(dir: &Path) -> Result<(), String> {
    for name in ["version.dll", "uct_hook.dll"] {
        match std::fs::remove_file(dir.join(name)) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(format!("removing {name} from the game folder: {error}")),
        }
    }

    Ok(())
}
