//! Where the app keeps its files, the demo's clock, India time, and the study results that ship
//! inside the binary.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use chrono::{Datelike, FixedOffset, LocalResult, NaiveDate, NaiveDateTime, TimeZone};

/// India time, whatever the computer's own time zone is: the exchange runs on it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ist;

fn offset() -> FixedOffset {
    FixedOffset::east_opt(19_800).unwrap()
}

impl TimeZone for Ist {
    type Offset = FixedOffset;
    fn from_offset(_: &FixedOffset) -> Self {
        Ist
    }
    fn offset_from_local_date(&self, _: &NaiveDate) -> LocalResult<FixedOffset> {
        LocalResult::Single(offset())
    }
    fn offset_from_local_datetime(&self, _: &NaiveDateTime) -> LocalResult<FixedOffset> {
        LocalResult::Single(offset())
    }
    fn offset_from_utc_date(&self, _: &NaiveDate) -> FixedOffset {
        offset()
    }
    fn offset_from_utc_datetime(&self, _: &NaiveDateTime) -> FixedOffset {
        offset()
    }
}

fn is_ours(dir: &Path) -> bool {
    std::fs::read_to_string(dir.join("Cargo.toml")).is_ok_and(|t| t.contains("name = \"nifty-terminal\""))
}

/// The folder for .env, the Kite token, saved days, levels and journals. First match wins:
///   1. NIFTY_TERMINAL_HOME
///   2. the source folder: where you are now, or the one this binary was built in
///   3. ~/.nifty-terminal (downloaded builds)
fn find() -> Result<PathBuf> {
    if let Some(p) = std::env::var_os("NIFTY_TERMINAL_HOME").filter(|p| !p.is_empty()) {
        return Ok(p.into());
    }
    let cwd = std::env::current_dir()?;
    if is_ours(&cwd) {
        return Ok(cwd);
    }
    if let Some(root) = std::env::current_exe().ok().and_then(|e| e.canonicalize().ok()).and_then(|e| e.ancestors().nth(3).map(Path::to_path_buf)) {
        if is_ours(&root) {
            return Ok(root); // target/release/nifty-terminal → the source folder
        }
    }
    let user = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")).context("no HOME folder: set NIFTY_TERMINAL_HOME")?;
    Ok(PathBuf::from(user).join(".nifty-terminal"))
}

/// Move into the data folder (every path in the app is relative to it) and read its .env.
pub fn enter() -> Result<PathBuf> {
    let dir = find()?;
    std::fs::create_dir_all(&dir).with_context(|| format!("can't create {}", dir.display()))?;
    std::env::set_current_dir(&dir).with_context(|| format!("can't open {}", dir.display()))?;
    dotenvy::from_path(".env").ok();
    Ok(dir)
}

/// Write a file only you can read (keys, tokens).
pub fn write_private(path: &str, text: &str) -> Result<()> {
    use std::io::Write;
    let mut o = std::fs::OpenOptions::new();
    o.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut o, 0o600);
    let mut f = o.open(path).with_context(|| format!("can't write {path}"))?;
    #[cfg(unix)]
    f.set_permissions(std::os::unix::fs::PermissionsExt::from_mode(0o600))?; // also when it already existed
    f.write_all(text.as_bytes())?;
    Ok(())
}

/// `nifty-terminal setup`: ask for the two Kite Connect values and write .env.
pub fn setup(dir: &Path) -> Result<()> {
    println!("\nYour data folder: {}\n", dir.display());
    if Path::new(".env").exists() {
        println!(".env is already there; it was not changed. Edit it to change your keys.\nNext: nifty-terminal login\n");
        return Ok(());
    }
    println!("You need a Kite Connect app (docs/KITE_SETUP.md, or https://developers.kite.trade).");
    println!("The two values are written to .env in that folder and stay on this computer.");
    println!("Press Enter on an empty line to skip and fill in the file yourself.\n");
    let ask = |what: &str| -> Result<String> {
        use std::io::Write;
        print!("{what}: ");
        std::io::stdout().flush()?;
        let mut s = String::new();
        std::io::stdin().read_line(&mut s)?;
        Ok(s.trim().to_string())
    };
    let (key, secret) = (ask("API key")?, ask("API secret")?);
    let mut text = include_str!("../.env.example").to_string();
    if !key.is_empty() {
        text = text.replace("your_api_key", &key);
    }
    if !secret.is_empty() {
        text = text.replace("your_api_secret", &secret);
    }
    write_private(".env", &text)?;
    println!("\nSaved .env. Next: nifty-terminal login (once each trading day), then nifty-terminal\n");
    Ok(())
}

/// The demo starts at 12:15 on a weekday, so its made-up session is three hours old at any time
/// of the real day or night.
pub fn demo_clock() {
    let mut d = chrono::Utc::now().with_timezone(&Ist).date_naive();
    while d.weekday().number_from_monday() > 5 {
        d = d.pred_opt().unwrap();
    }
    let t = d.and_hms_opt(12, 15, 0).unwrap().and_local_timezone(Ist).unwrap();
    crate::set_clock(t.timestamp_millis(), 1.0);
}

/// A study's results: your own run in reports/ if there is one, else the copy built into the app.
pub fn report(name: &str) -> Option<serde_json::Value> {
    let own = std::fs::read_to_string(format!("reports/{name}")).ok();
    let text = own.as_deref().or(match name {
        "breakout-stats.json" => Some(include_str!("../reports/breakout-stats.json")),
        "cycle-stats.json" => Some(include_str!("../reports/cycle-stats.json")),
        "dash-stats.json" => Some(include_str!("../reports/dash-stats.json")),
        "glance-stats.json" => Some(include_str!("../reports/glance-stats.json")),
        "orb-stats.json" => Some(include_str!("../reports/orb-stats.json")),
        "orb-year.json" => Some(include_str!("../reports/orb-year.json")),
        "profile-stats.json" => Some(include_str!("../reports/profile-stats.json")),
        "session-stats.json" => Some(include_str!("../reports/session-stats.json")),
        "vwap-stats.json" => Some(include_str!("../reports/vwap-stats.json")),
        _ => None,
    })?;
    serde_json::from_str(text).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn india_time_on_any_computer() {
        let t = chrono::DateTime::from_timestamp(0, 0).unwrap().with_timezone(&Ist);
        assert_eq!(t.format("%Y-%m-%d %H:%M %z").to_string(), "1970-01-01 05:30 +0530");
        let back = NaiveDate::from_ymd_opt(1970, 1, 1).unwrap().and_hms_opt(5, 30, 0).unwrap().and_local_timezone(Ist).unwrap();
        assert_eq!(back.timestamp(), 0);
    }

    #[test]
    fn studies_ship_with_the_app() {
        for n in ["breakout", "cycle", "dash", "glance", "orb", "profile", "session", "vwap"] {
            assert!(report(&format!("{n}-stats.json")).is_some(), "{n}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn secrets_are_readable_only_by_you() {
        use std::os::unix::fs::PermissionsExt;
        let p = std::env::temp_dir().join(format!("nt-private-{}", std::process::id()));
        std::fs::write(&p, "old").unwrap();
        write_private(p.to_str().unwrap(), "x").unwrap();
        assert_eq!(std::fs::metadata(&p).unwrap().permissions().mode() & 0o777, 0o600);
        std::fs::remove_file(p).unwrap();
    }
}
