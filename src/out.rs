//! The command's output, a line at a time.

use std::fmt;
use std::io::{self, ErrorKind, Write};
use std::process;

/// What a shell reports for a program that the end of its pipe stopped.
const PIPE_ENDED: i32 = 141;

/// Prints a line of the command's output. A reader that has gone, as in
/// `list | head -1`, ends the program the way a closed pipe ends any other:
/// the output was for that reader.
pub fn line(text: fmt::Arguments<'_>) {
    match writeln!(io::stdout().lock(), "{text}") {
        Ok(()) => {}
        Err(error) if error.kind() == ErrorKind::BrokenPipe => process::exit(PIPE_ENDED),
        Err(_) => {
            let _ = writeln!(io::stderr(), "error: the output could not be written");
            process::exit(1);
        }
    }
}
