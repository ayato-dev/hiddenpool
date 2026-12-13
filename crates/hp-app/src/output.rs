//! Console output of the process. The CLI's answer is its product, so it bypasses the
//! `print_*` lints on purpose.

use std::io::Write;

pub fn out(text: &str) {
    // A closed pipe is the reader's business, not an error of the command.
    let _ = writeln!(std::io::stdout().lock(), "{text}");
}

pub fn err(text: &str) {
    let _ = writeln!(std::io::stderr().lock(), "{text}");
}
