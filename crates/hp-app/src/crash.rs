//! Crash reports (01 §11.3): the panic hook writes `logs\crash\<UTC>-<pid>.txt`.

use std::backtrace::Backtrace;
use std::fs::File;
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use hp_core::crash_reports;
use hp_domain::Clock;
use hp_domain::clock::format_utc_compact;

use crate::logging::delete_first;

/// Reports kept at start; older ones are deleted.
pub const KEPT_REPORTS: usize = 20;
/// Holds the name of the latest report the person has been told about.
const ANNOUNCED: &str = "announced";

fn report_text(
    version: &str,
    thread: &str,
    message: &str,
    location: &str,
    backtrace: &str,
) -> String {
    format!(
        "HiddenPool {version}\nthread: {thread}\nmessage: {message}\nlocation: {location}\n\nbacktrace:\n{backtrace}\n"
    )
}

/// One panic often leads to the next, and the first of them tells the cause. Those of the same second
/// stand in one file.
fn write_report(dir: &Path, now_ms: i64, pid: u32, text: &str) -> io::Result<PathBuf> {
    std::fs::create_dir_all(dir)?;
    let path = dir.join(format!("{}-{pid}.txt", format_utc_compact(now_ms)));
    let mut file = File::options().create(true).append(true).open(&path)?;
    file.write_all(text.as_bytes())?;
    Ok(path)
}

/// Whether the program has crashed since the person was last told about a crash. Asking counts
/// as telling, so the next start is quiet.
pub fn take_news(dir: &Path) -> bool {
    let Some(latest) = crash_reports(dir).pop() else {
        return false;
    };
    let latest = latest.file_name().unwrap_or_default().to_string_lossy();
    let marker = dir.join(ANNOUNCED);
    let announced = std::fs::read_to_string(&marker).unwrap_or_default();
    if *latest <= *announced {
        return false;
    }
    if let Err(e) = std::fs::write(&marker, &*latest) {
        tracing::warn!(error = %e, "cannot remember that the crash was announced");
    }
    true
}

/// Whether the program calls something so among its reports.
pub fn is_ours(name: &str) -> bool {
    name == ANNOUNCED || hp_core::is_crash_report(name)
}

/// Keeps the newest `keep` reports.
pub fn prune(dir: &Path, keep: usize) {
    delete_first(crash_reports(dir), keep);
}

fn payload_message(payload: &(dyn std::any::Any + Send)) -> &str {
    payload
        .downcast_ref::<&str>()
        .copied()
        .or_else(|| payload.downcast_ref::<String>().map(String::as_str))
        .unwrap_or("<non-text panic payload>")
}

/// Writes a report on every panic, then runs the hook that was installed before.
pub fn install(dir: PathBuf, version: &'static str, clock: Arc<dyn Clock>) {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let thread = std::thread::current();
        let location = info.location().map_or_else(
            || "<unknown>".to_owned(),
            |l| format!("{}:{}:{}", l.file(), l.line(), l.column()),
        );
        let text = report_text(
            version,
            thread.name().unwrap_or("<unnamed>"),
            payload_message(info.payload()),
            &location,
            &Backtrace::force_capture().to_string(),
        );
        // A report that cannot be written must not hide the panic itself.
        let _ = write_report(&dir, clock.now_ms(), std::process::id(), &text);
        previous(info);
    }));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn report_has_version_thread_message_location_and_backtrace() {
        let text = report_text("0.1.0", "main", "boom", "a.rs:1:2", "frame 0");
        for part in [
            "HiddenPool 0.1.0",
            "thread: main",
            "message: boom",
            "location: a.rs:1:2",
            "frame 0",
        ] {
            assert!(text.contains(part), "{part}");
        }
    }

    #[test]
    fn a_report_is_named_by_utc_time_and_pid_and_takes_the_next_one_in() {
        let dir = tempfile::tempdir().unwrap();
        let write = |text| write_report(&dir.path().join("crash"), 1_797_156_930_000, 42, text);
        let path = write("the cause\n").unwrap();
        assert_eq!(
            path.file_name().unwrap().to_string_lossy(),
            "20261213T101530Z-42.txt"
        );
        assert_eq!(write("what follows\n").unwrap(), path);
        let text = std::fs::read_to_string(path).unwrap();
        assert_eq!(text, "the cause\nwhat follows\n");
    }

    #[test]
    fn prune_keeps_the_newest_reports_only() {
        let dir = tempfile::tempdir().unwrap();
        for day in 1..=25 {
            std::fs::write(
                dir.path().join(format!("202612{day:02}T000000Z-1.txt")),
                "x",
            )
            .unwrap();
        }
        let others = ["notes.md", "2019 trip.txt"];
        for name in others {
            std::fs::write(dir.path().join(name), "keep me").unwrap();
        }
        prune(dir.path(), KEPT_REPORTS);
        let mut left: Vec<_> = std::fs::read_dir(dir.path())
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .filter(|n| n.starts_with("2026"))
            .collect();
        left.sort();
        assert_eq!(left.len(), 20);
        assert_eq!(left[0], "20261206T000000Z-1.txt");
        assert!(others.iter().all(|name| dir.path().join(name).exists()));
    }

    #[test]
    fn a_crash_is_told_about_once() {
        let dir = tempfile::tempdir().unwrap();
        let crash = |day: u8| {
            let name = format!("202612{day:02}T000000Z-1.txt");
            std::fs::write(dir.path().join(name), "x").unwrap();
        };
        assert!(!take_news(&dir.path().join("missing")) && !take_news(dir.path()));
        crash(1);
        assert!(take_news(dir.path()));
        assert!(!take_news(dir.path()), "the same crash again");
        crash(2);
        assert!(take_news(dir.path()));
    }

    #[test]
    fn payload_text_is_read_from_str_and_string() {
        assert_eq!(payload_message(&"a"), "a");
        assert_eq!(payload_message(&String::from("b")), "b");
        assert_eq!(payload_message(&5_u8), "<non-text panic payload>");
    }
}
