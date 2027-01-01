//! Gives the Windows program its icon and the details its properties show.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

include!("../core/src/name.rs");

/// Says that Lux knows Windows 10 and 11. Windows gives a window within another a picture of its
/// own only then, which remote desktops need.
const MANIFEST: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
  <compatibility xmlns="urn:schemas-microsoft-com:compatibility.v1">
    <application>
      <supportedOS Id="{8e0f7a12-bfb3-4fe8-b9a5-48fd50a15a9a}"/>
    </application>
  </compatibility>
  <trustInfo xmlns="urn:schemas-microsoft-com:asm.v3">
    <security>
      <requestedPrivileges>
        <requestedExecutionLevel level="asInvoker" uiAccess="false"/>
      </requestedPrivileges>
    </security>
  </trustInfo>
</assembly>
"#;

/// The commit this copy is built from, which the about line in settings shows. Absent when there
/// is no git to ask, as when building from a source archive.
fn git() {
    let manifest = PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").unwrap());
    let Some(commit) = run(&manifest, &["rev-parse", "--short=7", "HEAD"]) else {
        return;
    };
    let commit = commit.trim();
    if !commit.is_empty() {
        // Uncommitted changes must not pass for the commit.
        let mark = if dirty(&manifest) { "-dirty" } else { "" };
        println!("cargo:rustc-env=LUX_GIT_COMMIT={commit}{mark}");
    }
    // A new commit, a switch or a pull changes one of these. Without a line for it, Cargo would
    // keep the old commit in the program.
    let Some(head) = path(&manifest, "HEAD") else {
        return;
    };
    println!("cargo:rerun-if-changed={}", head.display());
    if let Ok(text) = std::fs::read_to_string(&head)
        && let Some(reference) = text.trim().strip_prefix("ref: ")
    {
        rerun(&manifest, reference);
    }
    rerun(&manifest, "packed-refs");
}

fn run(manifest: &Path, args: &[&str]) -> Option<String> {
    let output = Command::new("git")
        .args(args)
        .current_dir(manifest)
        .output()
        .ok()?;
    output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).into_owned())
}

/// Whether tracked files have changes that are not committed yet. Untracked files do not count.
fn dirty(manifest: &Path) -> bool {
    Command::new("git")
        .args(["diff", "--quiet", "HEAD"])
        .current_dir(manifest)
        .status()
        .is_ok_and(|status| status.code() == Some(1))
}

/// The moment of this build, in Beijing time, which the about line in settings shows.
fn build_time() {
    let seconds = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs());
    // Beijing is UTC+8 all year round.
    let seconds = seconds + 8 * 60 * 60;
    let (year, month, day) = date(seconds / 24 / 60 / 60);
    let (hour, minute) = (seconds / 3600 % 24, seconds / 60 % 60);
    let time = format!("{year:04}-{month:02}-{day:02} {hour:02}:{minute:02}");
    println!("cargo:rustc-env=LUX_BUILD_TIME={time}");
}

/// The date of a count of days since 1970-01-01, by Howard Hinnant's civil calendar arithmetic.
fn date(days: u64) -> (u64, u64, u64) {
    let z = days + 719_468;
    let era = z / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + u64::from(month <= 2);
    (year, month, day)
}

/// A file in the repository's git folder. Git resolves it for worktrees too.
fn path(manifest: &Path, name: &str) -> Option<PathBuf> {
    let path = run(manifest, &["rev-parse", "--git-path", name])?;
    Some(manifest.join(path.trim()))
}

fn rerun(manifest: &Path, name: &str) {
    let Some(path) = path(manifest, name) else {
        return;
    };
    if path.exists() {
        println!("cargo:rerun-if-changed={}", path.display());
    }
}

fn main() {
    git();
    build_time();
    // A new source makes a new build, whose time must not stay at the old one.
    println!("cargo:rerun-if-changed=../../crates");
    println!("cargo:rerun-if-changed=../core/src/name.rs");
    println!("cargo:rerun-if-changed=assets/icon.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut resource = winresource::WindowsResource::new();
        resource
            .set_icon("assets/icon.ico")
            .set_manifest(MANIFEST)
            .set("ProductName", NAME)
            .set("FileDescription", NAME);
        resource.compile().expect("the icon goes into the program");
        // Windows' libraries come from Windows' folder only. People start Lux from their downloads,
        // where a web page can leave a `dwmapi.dll` for it.
        if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
            println!("cargo:rustc-link-arg-bins=/DEPENDENTLOADFLAG:0x800");
        }
    }
}
