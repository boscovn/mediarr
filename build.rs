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
    println!("cargo:rerun-if-env-changed=ICONIFY_CACHE_DIR");
    println!("cargo:rerun-if-changed=styles.css");
    watch_dir(Path::new("src"));

    let mut tw = topcoat::tailwind::BuildConfig::new().input("styles.css");
    if let Ok(bin) = std::env::var("TAILWIND_CLI")
        && !bin.trim().is_empty()
    {
        tw = tw.executable(bin);
    }
    tw.render().unwrap();

    let mut iconify = topcoat::icon::iconify::BuildConfig::new().icon_set("lucide");
    if let Ok(dir) = std::env::var("ICONIFY_CACHE_DIR")
        && !dir.trim().is_empty()
    {
        iconify = iconify.cache_dir(dir);
    }
    iconify.stage().unwrap();
}
