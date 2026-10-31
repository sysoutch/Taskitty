@echo off
cd /d "%~dp0"
cargo build --release -p taskitty --bin taskitty-api > build-release.log 2>&1
