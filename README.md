# uct

Modern combat tracker for FFXIV

## What is this?

uct is a modern alternative for FFXIV ACT.

This repository is work in progress!

## First Time Development Setup

Download rust and cargo with the MSVC toolchain (requires visual studio build tools). Then run:
```bash
cargo install patch-crate
cargo patch-crate
```
To create a new setup you first need the dotnet cli. Then run:
```bash
cargo xtask release
```
