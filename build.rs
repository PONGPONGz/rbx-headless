use std::path::Path;
use std::process::Command;

const WATCHED_INPUTS: &[&str] = &["src", "build.rs", "Cargo.toml", "Cargo.lock", "native"];

fn git(args: &[&str]) -> Option<String> {
    let out = Command::new("git")
        .arg("--no-optional-locks")
        .args(args)
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8(out.stdout).ok()?;
    let trimmed = text.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}

fn watch_git_path(rel: &str) {
    let Some(path) = git(&["rev-parse", "--git-path", rel]) else {
        return;
    };
    let mut candidate = Path::new(&path);
    while !candidate.exists() {
        let Some(parent) = candidate.parent() else {
            return;
        };
        candidate = parent;
    }
    println!("cargo:rerun-if-changed={}", candidate.display());
}

fn main() {
    watch_git_path("HEAD");
    watch_git_path("index");
    watch_git_path("packed-refs");
    if let Some(sym) = git(&["symbolic-ref", "-q", "HEAD"]) {
        watch_git_path(&sym);
    }
    for path in WATCHED_INPUTS {
        if Path::new(path).exists() {
            println!("cargo:rerun-if-changed={path}");
        }
    }

    let pkg = env!("CARGO_PKG_VERSION");
    let version = match git(&["rev-parse", "--short", "HEAD"]) {
        Some(sha) => {
            let mut status_args = vec!["status", "--porcelain", "--untracked-files=no", "--"];
            status_args.extend_from_slice(WATCHED_INPUTS);
            let dirty = git(&status_args).is_some();
            if dirty {
                format!("{pkg} ({sha}-dirty)")
            } else {
                format!("{pkg} ({sha})")
            }
        }
        None => pkg.to_string(),
    };
    println!("cargo:rustc-env=RBX_HEADLESS_VERSION={version}");
}
