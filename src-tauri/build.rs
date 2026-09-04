use std::path::Path;

fn watch_frontend_dist(path: &Path) {
    println!("cargo:rerun-if-changed={}", path.display());

    let Ok(entries) = std::fs::read_dir(path) else {
        return;
    };

    for entry in entries.flatten() {
        let entry_path = entry.path();
        if entry_path.is_dir() {
            watch_frontend_dist(&entry_path);
        } else {
            println!("cargo:rerun-if-changed={}", entry_path.display());
        }
    }
}

fn main() {
    // Tauri embeds `frontend/dist` into the desktop binary. Watch every generated
    // asset so a frontend-only change is never hidden behind Cargo's Rust cache.
    watch_frontend_dist(Path::new("../frontend/dist"));
    tauri_build::build()
}
