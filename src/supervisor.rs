use anyhow::{Context, Result, bail, ensure};
use std::{
    env,
    fs::{self, File, TryLockError},
    io::{self, Read},
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};
use wait_timeout::ChildExt;

// Keep tool discovery and platform settings without forwarding publishing credentials.
fn is_credential_env(name: &str) -> bool {
    if include_str!("credential-env.txt")
        .lines()
        .any(|entry| !entry.is_empty() && entry.eq_ignore_ascii_case(name))
    {
        return true;
    }
    let upper = name.to_ascii_uppercase();
    let parts: Vec<&str> = upper.split('_').collect();
    if parts.iter().any(|part| {
        matches!(
            *part,
            "TOKEN"
                | "SECRET"
                | "SECRETS"
                | "PASSWORD"
                | "PASSWD"
                | "CREDENTIAL"
                | "CREDENTIALS"
                | "COOKIE"
                | "COOKIES"
                | "ROBLOSECURITY"
                | "APIKEY"
                | "AUTHKEY"
                | "PRIVATEKEY"
                | "ACCESSKEY"
                | "SECRETKEY"
                | "CLIENTSECRET"
                | "AUTHTOKEN"
        )
    }) {
        return true;
    }
    parts.windows(2).any(|pair| {
        pair[1] == "KEY"
            && matches!(
                pair[0],
                "API"
                    | "ACCESS"
                    | "SECRET"
                    | "PRIVATE"
                    | "SIGNING"
                    | "AUTH"
                    | "PUBLISH"
                    | "OPENCLOUD"
                    | "CLIENT"
                    | "ENCRYPTION"
                    | "MASTER"
                    | "APP"
                    | "BOT"
                    | "SERVICE"
            )
    })
}

pub fn command(program: impl AsRef<std::ffi::OsStr>) -> Command {
    let mut child = Command::new(program);
    for name in include_str!("credential-env.txt").lines() {
        child.env_remove(name);
    }
    for (key, _) in env::vars_os() {
        if is_credential_env(&key.to_string_lossy()) {
            child.env_remove(&key);
        }
    }
    child
}

// Kernel locks release on exit. Never unlink a slot while another agent may own it.
pub fn acquire() -> Result<File> {
    let dir = env::temp_dir().join("rbx-headless-slots");
    fs::create_dir_all(&dir)?;
    let start = Instant::now();
    loop {
        for i in 0..8 {
            let file = File::options()
                .create(true)
                .truncate(false)
                .read(true)
                .write(true)
                .open(dir.join(i.to_string()))?;
            match file.try_lock() {
                Ok(()) => return Ok(file),
                Err(TryLockError::WouldBlock) => continue,
                Err(TryLockError::Error(e)) => return Err(e.into()),
            }
        }
        ensure!(
            start.elapsed() < Duration::from_secs(300),
            "No worker slot available after 5 min"
        );
        thread::sleep(Duration::from_millis(15));
    }
}

// Continue draining after the limit so verbose children cannot block on a full pipe.
fn capture(mut pipe: impl Read) -> io::Result<String> {
    let mut buf = Vec::new();
    pipe.by_ref().take(64 * 1024).read_to_end(&mut buf)?;
    let mut tail = std::collections::VecDeque::<u8>::with_capacity(16384);
    let mut chunk = [0; 8192];
    loop {
        let n = pipe.read(&mut chunk)?;
        if n == 0 {
            break;
        }
        tail.extend(&chunk[..n]);
        tail.drain(..tail.len().saturating_sub(16384));
    }
    if !tail.is_empty() {
        buf.truncate(48 * 1024);
        buf.extend_from_slice(b"\n[output truncated]\n");
        buf.extend(tail);
    }
    Ok(String::from_utf8_lossy(&buf).into_owned())
}

pub fn execute(command: &mut Command, timeout: Duration) -> Result<String> {
    let _slot = acquire()?;
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .with_context(|| format!("Starting {}", command.get_program().to_string_lossy()))?;
    let stdout = child.stdout.take().unwrap();
    let stderr = child.stderr.take().unwrap();
    let out = thread::spawn(move || capture(stdout));
    let err = thread::spawn(move || capture(stderr));
    let status = child.wait_timeout(timeout);
    if !matches!(status, Ok(Some(_))) {
        let _ = child.kill();
        child.wait()?;
    }
    let log = out.join().unwrap()? + &err.join().unwrap()?;
    let Some(status) = status? else {
        bail!("Timed out after {}s\n{log}", timeout.as_secs())
    };
    ensure!(status.success(), "{status}\n{log}");
    Ok(log)
}

#[cfg(test)]
mod tests {
    use super::is_credential_env;

    #[test]
    fn credential_env_matches_exact_and_pattern_names() {
        for exact in include_str!("credential-env.txt").lines() {
            assert!(is_credential_env(exact), "expected {exact} to match");
            assert!(
                is_credential_env(&exact.to_ascii_lowercase()),
                "expected lowercase {exact} to match"
            );
        }
        for name in [
            "OPENAI_API_KEY",
            "ANTHROPIC_API_KEY",
            "GEMINI_API_KEY",
            "MESHY_API_KEY",
            "ROBLOX_TEST_API_KEY",
            "BEINSECT_GITHUB_TOKEN",
            "CARGO_REGISTRY_TOKEN",
            "NPM_TOKEN",
            "MY_DB_PASSWORD",
            "APP_COOKIE",
            "CLIENT_SECRET",
            "SIGNING_KEY",
            "PRIVATE_KEY",
            "CUSTOM_PASSWD",
            "SERVICE_KEY",
        ] {
            assert!(is_credential_env(name), "expected {name} to match");
        }
    }

    #[test]
    fn credential_env_preserves_legitimate_variables() {
        for name in [
            "PATH",
            "HOME",
            "USERPROFILE",
            "LOCALAPPDATA",
            "WINDIR",
            "TEMP",
            "TMP",
            "SESSIONNAME",
            "XDG_SESSION_TYPE",
            "RBX_TEST_SETTING",
            "RBX_HEADLESS_FONTS",
            "RBX_PLAY_REPORT",
            "RBX_SESSION_TIME",
            "GITHUB_ACTIONS",
            "GITHUB_WORKSPACE",
            "GITHUB_PATH",
            "GITHUB_REF",
            "GITHUB_SHA",
            "CARGO_HOME",
            "RUST_BACKTRACE",
            "KEYBOARD_LAYOUT",
            "PUBLIC_KEY_HINT",
        ] {
            assert!(!is_credential_env(name), "expected {name} to be preserved");
        }
    }
}
