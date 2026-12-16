use std::env;
use std::fs;
use std::path::PathBuf;
use std::process::ExitCode;

use topcoat_asset::{Bundler, BundlerConfig};

fn main() -> ExitCode {
    let mut args = env::args_os().skip(1);
    let Some(binary_path) = args.next().map(PathBuf::from) else {
        eprintln!("Usage: bundle-assets <binary-path> <out-dir> [cache-dir]");
        return ExitCode::FAILURE;
    };
    let Some(out_dir) = args.next().map(PathBuf::from) else {
        eprintln!("Usage: bundle-assets <binary-path> <out-dir> [cache-dir]");
        return ExitCode::FAILURE;
    };
    let cache_dir = args.next().map(PathBuf::from).unwrap_or_else(|| {
        env::var_os("CARGO_TARGET_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("target"))
            .join("topcoat")
            .join("cache")
            .join("asset")
    });

    let bytes = match fs::read(&binary_path) {
        Ok(b) => b,
        Err(err) => {
            eprintln!("failed to read binary {}: {err}", binary_path.display());
            return ExitCode::FAILURE;
        }
    };

    let config = BundlerConfig::new().cache_dir(cache_dir);
    let bundler = Bundler::new(&config);
    match bundler.bundle(&bytes, &out_dir) {
        Ok(()) => {
            eprintln!("Bundled Topcoat assets into {}", out_dir.display());
            ExitCode::SUCCESS
        }
        Err(err) => {
            eprintln!("failed to bundle Topcoat assets: {err}");
            ExitCode::FAILURE
        }
    }
}
