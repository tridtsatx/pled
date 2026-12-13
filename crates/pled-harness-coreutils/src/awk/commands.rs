//! The commands a run has open: output pipes (`print | "cmd"`) and input pipes
//! (`"cmd" | getline`), by the command string, as long as nothing closes them.

use std::io::{BufWriter, Read, Write};

use super::host::Spawned;
use super::source::{RsMode, Source};
use crate::MAX_INPUT_BYTES;

enum Stream {
    /// Buffered like stdio: what `print` wrote reaches the command at `fflush`, `close`,
    /// when the buffer fills, and at exit.
    Out(BufWriter<Box<dyn Write + Send>>),
    /// The command's whole output, read at the first `getline`, handed out by record.
    // ponytail: a command whose output exceeds MAX_INPUT_BYTES fails instead of being read
    // incrementally; make `Source` pull from the stream if an endless producer matters.
    In(Source),
}

struct Pipe {
    name: String,
    stream: Stream,
    wait: Box<dyn FnOnce() -> i32 + Send>,
}

/// Open pipes in the order they were opened (gawk closes the last opened first at exit).
#[derive(Default)]
pub(super) struct Commands {
    pipes: Vec<Pipe>,
}

impl Commands {
    pub fn len(&self) -> usize {
        self.pipes.len()
    }

    pub fn has_writer(&self, name: &str) -> bool {
        self.pipes
            .iter()
            .any(|p| p.name == name && matches!(p.stream, Stream::Out(_)))
    }

    pub fn has_reader(&self, name: &str) -> bool {
        self.pipes
            .iter()
            .any(|p| p.name == name && matches!(p.stream, Stream::In(_)))
    }

    pub fn add_writer(&mut self, name: &str, spawned: Spawned<Box<dyn Write + Send>>) {
        self.pipes.push(Pipe {
            name: name.to_string(),
            stream: Stream::Out(BufWriter::new(spawned.stream)),
            wait: spawned.wait,
        });
    }

    /// Reads the command's output to its end (at most [`MAX_INPUT_BYTES`]).
    pub fn add_reader(
        &mut self,
        name: &str,
        spawned: Spawned<Box<dyn Read + Send>>,
    ) -> Result<(), String> {
        let Spawned { stream, wait } = spawned;
        let mut data = Vec::new();
        let read = stream.take(MAX_INPUT_BYTES + 1).read_to_end(&mut data);
        // The command's output end is closed either way; a producer that outlives its
        // reader gets a broken pipe.
        let outcome = match read {
            Err(e) => Err(format!("cannot read from `{name}` ({e})")),
            Ok(_) if data.len() as u64 > MAX_INPUT_BYTES => Err(format!(
                "output of `{name}` is larger than {MAX_INPUT_BYTES} bytes"
            )),
            Ok(_) => Ok(()),
        };
        match outcome {
            Ok(()) => {
                self.pipes.push(Pipe {
                    name: name.to_string(),
                    stream: Stream::In(Source::new(&data)),
                    wait,
                });
                Ok(())
            }
            Err(message) => {
                wait();
                Err(message)
            }
        }
    }

    /// Appends `text` to the command `name`'s input.
    pub fn write(&mut self, name: &str, text: &str) -> Result<(), String> {
        for pipe in &mut self.pipes {
            if let (true, Stream::Out(out)) = (pipe.name == name, &mut pipe.stream) {
                return out
                    .write_all(text.as_bytes())
                    .map_err(|e| format!("print to `{name}` failed ({e})"));
            }
        }
        Ok(())
    }

    /// The next record of the command `name`'s output; `None` when it is not open.
    pub fn read(&mut self, name: &str, mode: &RsMode) -> Option<Option<String>> {
        self.pipes
            .iter_mut()
            .find_map(|pipe| match &mut pipe.stream {
                Stream::In(source) if pipe.name == name => Some(source.read_record(mode)),
                Stream::In(_) | Stream::Out(_) => None,
            })
    }

    /// Hands buffered input to every command.
    pub fn flush_all(&mut self) {
        for pipe in &mut self.pipes {
            if let Stream::Out(out) = &mut pipe.stream {
                // A command that has ended no longer reads; `close` reports its status.
                let _ = out.flush();
            }
        }
    }

    /// Hands buffered input to the command `name`; false when it is not an open output pipe.
    pub fn flush(&mut self, name: &str) -> bool {
        let mut found = false;
        for pipe in &mut self.pipes {
            if let (true, Stream::Out(out)) = (pipe.name == name, &mut pipe.stream) {
                let _ = out.flush();
                found = true;
            }
        }
        found
    }

    /// Ends the pipes named `name` and waits for their commands; the exit status of the
    /// first, `None` when none is open.
    pub fn close(&mut self, name: &str) -> Option<i32> {
        let mut status = None;
        while let Some(at) = self.pipes.iter().position(|p| p.name == name) {
            let code = finish(self.pipes.remove(at));
            status.get_or_insert(code);
        }
        status
    }

    /// Ends every pipe, the last opened first.
    pub fn close_all(&mut self) {
        while let Some(pipe) = self.pipes.pop() {
            finish(pipe);
        }
    }
}

fn finish(pipe: Pipe) -> i32 {
    if let Stream::Out(mut out) = pipe.stream {
        // Like `flush_all`: an error here is the command having gone away.
        let _ = out.flush();
        drop(out);
    }
    (pipe.wait)()
}
