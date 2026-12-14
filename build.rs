use std::fs;
use std::path::Path;

fn watch_dir(dir: &Path) {
    println!("cargo:rerun-if-changed={}", dir.display());
    if let Ok(entries) = fs::read_dir(dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                watch_dir(&path);
            } else if path.extension().and_then(|e| e.to_str()) == Some("rs") {
                println!("cargo:rerun-if-changed={}", path.display());
            }
        }
    }
}

fn main() {
    println!("cargo:rerun-if-env-changed=TAILWIND_CLI");
    println!("cargo:rerun-if-changed=styles.css");
    watch_dir(Path::new("src"));

    let mut tw = topcoat::tailwind::BuildConfig::new().input("styles.css");
    if let Ok(bin) = std::env::var("TAILWIND_CLI") {
        if !bin.is_empty() {
            tw = tw.executable(bin);
        } else {
            tw = tw.executable("tailwindcss");
        }
    } else {
        tw = tw.executable("tailwindcss");
    }
    tw.render().unwrap();

    topcoat::icon::iconify::BuildConfig::new()
        .icon_set("lucide")
        .stage()
        .unwrap();
}
