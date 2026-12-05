use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

const USAGE: &str = "usage: cargo xtask release [--feed <url or folder>] [--publish]";

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<(), String> {
    let mut args = std::env::args().skip(1);

    if args.next().as_deref() != Some("release") {
        return Err(USAGE.into());
    }

    let mut feed = String::new();
    let mut publish = false;

    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--feed" => feed = args.next().ok_or(USAGE)?,
            "--publish" => publish = true,
            _ => return Err(USAGE.into()),
        }
    }

    let github = feed.starts_with("https://github.com/");

    if publish && !github {
        return Err("--publish needs a https://github.com/<owner>/<repo> feed".into());
    }

    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    std::env::set_current_dir(root).map_err(|error| error.to_string())?;
    let version = version()?;

    println!("Building uct {version}");

    run_cmd(
        Command::new("cargo")
            .args(["build", "--release"])
            .env("UCT_UPDATE_URL", &feed),
    )?;

    let stage = PathBuf::from(format!("target/pack/uct-{version}"));
    let _ = std::fs::remove_dir_all(&stage);

    std::fs::create_dir_all(&stage)
        .map_err(|error| format!("creating {}: {error}", stage.display()))?;

    for file in ["uct.exe", "uct_hook.dll", "uct_loader.dll"] {
        std::fs::copy(Path::new("target/release").join(file), stage.join(file))
            .map_err(|error| format!("copying {file}: {error}"))?;
    }

    run_cmd(Command::new("dotnet").args(["tool", "restore"]))?;
    let token = if github { Some(gh_token()?) } else { None };

    if let Some(token) = &token {
        run_cmd(Command::new("dotnet").args([
            "vpk",
            "download",
            "github",
            "--repoUrl",
            &feed,
            "--outputDir",
            "releases",
            "--token",
            token,
        ]))?;
    }

    let stage = stage.to_string_lossy();
    run_cmd(Command::new("dotnet").args([
        "vpk",
        "pack",
        "--packId",
        "uct",
        "--runtime",
        "win-x64",
        "--packVersion",
        &version,
        "--packTitle",
        "uct",
        "--packDir",
        &stage,
        "--mainExe",
        "uct.exe",
        "--icon",
        "assets/misc/icon.ico",
        "--outputDir",
        "releases",
    ]))?;

    if publish {
        let token = token.unwrap();
        run_cmd(Command::new("dotnet").args([
            "vpk",
            "upload",
            "github",
            "--repoUrl",
            &feed,
            "--outputDir",
            "releases",
            "--token",
            &token,
            "--publish",
            "--releaseName",
            &format!("uct {version}"),
            "--tag",
            &format!("v{version}"),
        ]))?;
    }

    println!("Done: releases\\uct-win-Setup.exe");
    Ok(())
}

fn version() -> Result<String, String> {
    let toml =
        std::fs::read_to_string("Cargo.toml").map_err(|error| format!("Cargo.toml: {error}"))?;

    toml.lines()
        .find_map(|line| line.strip_prefix("version = \"")?.strip_suffix('"'))
        .map(str::to_string)
        .ok_or("no version in Cargo.toml".into())
}

fn gh_token() -> Result<String, String> {
    let out = Command::new("gh")
        .args(["auth", "token"])
        .output()
        .map_err(|error| format!("running gh: {error}"))?;

    if !out.status.success() {
        return Err("gh auth token failed, log in with `gh auth login`".into());
    }

    Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

fn run_cmd(cmd: &mut Command) -> Result<(), String> {
    let status = cmd
        .status()
        .map_err(|error| format!("running {:?}: {error}", cmd.get_program()))?;

    if !status.success() {
        return Err(format!("{:?} failed: {status}", cmd.get_program()));
    }

    Ok(())
}
