//! Files a caller has open already, named by operands: a shell's `/dev/fd/N` (the end of a
//! process substitution, `diff <(a) <(b)`) is a descriptor of the shell's, not a path the
//! process can open. Set for the utility's thread by [`with_open_files`]; utilities read
//! such an operand through [`crate::io::read_file`] and `tee` writes to it.

use std::cell::RefCell;
use std::io::{Read, Write};

/// A file the caller has open, read or written as the utility needs.
pub trait OpenOperand: Read + Write + Send {}

impl<T: Read + Write + Send> OpenOperand for T {}

/// Operand names with the files they stand for.
pub type OpenOperands = Vec<(String, Box<dyn OpenOperand>)>;

thread_local! {
    static OPEN: RefCell<OpenOperands> = const { RefCell::new(Vec::new()) };
}

/// Runs `f` with each of `files` standing for the operand it is named by, on this thread.
/// The files are dropped when `f` returns.
pub fn with_open_files<R>(files: OpenOperands, f: impl FnOnce() -> R) -> R {
    struct Restore(OpenOperands);
    impl Drop for Restore {
        fn drop(&mut self) {
            let previous = std::mem::take(&mut self.0);
            OPEN.with(|cell| *cell.borrow_mut() = previous);
        }
    }
    let previous = OPEN.with(|cell| cell.replace(files));
    let _restore = Restore(previous);
    f()
}

/// `use_file` on the file standing for operand `name`, if there is one.
pub(crate) fn with_open<R>(
    name: &str,
    use_file: impl FnOnce(&mut dyn OpenOperand) -> R,
) -> Option<R> {
    OPEN.with(|cell| {
        let mut files = cell.borrow_mut();
        let (_, file) = files.iter_mut().find(|(n, _)| n == name)?;
        Some(use_file(file.as_mut()))
    })
}

#[cfg(test)]
#[path = "open_files_tests.rs"]
mod open_files_tests;
