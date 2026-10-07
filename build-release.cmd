@echo off
cd /d C:\Files\github\taskitty-suite\taskitty-rust
cargo build --release -p taskitty --bin taskitty-api > build-release.log 2>&1
