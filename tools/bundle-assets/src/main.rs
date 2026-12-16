use std::env;
use std::fs;
use std::path::PathBuf;
use std::process::ExitCode;

use topcoat_asset::{Bundler, BundlerConfig};

fn main() -> ExitCode {
    let mut args = env::args_os().skip(1);
    let Some(binary_path) = args.next().map(PathBuf::from) else {
        eprintln!("Usage: bundle-assets <binary-path> <out-dir>");
        return ExitCode::FAILURE;
    };
    let Some(out_dir) = args.next().map(PathBuf::from) else {
        eprintln!("Usage: bundle-assets <binary-path> <out-dir>");
        return ExitCode::FAILURE;
    };

    let bytes = match fs::read(&binary_path) {
        Ok(b) => b,
        Err(err) => {
            eprintln!("failed to read binary {}: {err}", binary_path.display());
            return ExitCode::FAILURE;
        }
    };

    let bundler = Bundler::new(&BundlerConfig::new());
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
