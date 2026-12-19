use std::path::Path;
use std::process::Command;

fn git(args: &[&str]) -> Option<String> {
    let out = Command::new("git").args(args).output().ok()?;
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
    if let Some(path) = git(&["rev-parse", "--git-path", rel])
        && Path::new(&path).exists()
    {
        println!("cargo:rerun-if-changed={path}");
    }
}

fn main() {
    watch_git_path("HEAD");
    watch_git_path("packed-refs");
    if let Some(sym) = git(&["symbolic-ref", "-q", "HEAD"]) {
        watch_git_path(&sym);
    }
    println!("cargo:rerun-if-changed=src");
    println!("cargo:rerun-if-changed=Cargo.toml");

    let pkg = env!("CARGO_PKG_VERSION");
    let version = match git(&["rev-parse", "--short", "HEAD"]) {
        Some(sha) => {
            let dirty = git(&["status", "--porcelain", "--untracked-files=no"]).is_some();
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
