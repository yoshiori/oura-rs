//! Writing JSON to stdout.

use std::io::{self, Write};

use serde::Serialize;

use crate::error::CliError;

/// Whether the reader of stdout is still there.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[must_use]
pub enum Flow {
    Continue,
    /// The pipe was closed (`| head`): stop quietly, this is not an error.
    Closed,
}

/// Writes `value` as compact JSON on its own line (JSON Lines). Not flushed.
pub fn write_line<T: Serialize + ?Sized>(out: &mut dyn Write, value: &T) -> Result<Flow, CliError> {
    let mut line = serde_json::to_vec(value).map_err(serialize_error)?;
    line.push(b'\n');
    io_flow(out.write_all(&line))
}

/// Writes `value` as one JSON document, pretty-printed if `pretty`, and
/// flushes.
pub fn write_document<T: Serialize + ?Sized>(
    out: &mut dyn Write,
    value: &T,
    pretty: bool,
) -> Result<Flow, CliError> {
    let mut text = if pretty {
        serde_json::to_vec_pretty(value)
    } else {
        serde_json::to_vec(value)
    }
    .map_err(serialize_error)?;
    text.push(b'\n');
    if io_flow(out.write_all(&text))? == Flow::Closed {
        return Ok(Flow::Closed);
    }
    flush(out)
}

pub fn flush(out: &mut dyn Write) -> Result<Flow, CliError> {
    io_flow(out.flush())
}

fn io_flow(result: io::Result<()>) -> Result<Flow, CliError> {
    match result {
        Ok(()) => Ok(Flow::Continue),
        Err(e) if e.kind() == io::ErrorKind::BrokenPipe => Ok(Flow::Closed),
        Err(e) => Err(CliError::other(format!(
            "could not write to standard output ({e}); check where the output is redirected"
        ))),
    }
}

fn serialize_error(e: serde_json::Error) -> CliError {
    CliError::other(format!("could not format the response as JSON ({e})"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    struct Failing(io::ErrorKind);

    impl Write for Failing {
        fn write(&mut self, _: &[u8]) -> io::Result<usize> {
            Err(self.0.into())
        }
        fn flush(&mut self) -> io::Result<()> {
            Err(self.0.into())
        }
    }

    #[test]
    fn lines_are_compact_and_newline_terminated() {
        let mut out = Vec::new();
        let value = json!({"id": "a", "nested": {"x": [1, 2]}});
        assert_eq!(write_line(&mut out, &value).unwrap(), Flow::Continue);
        assert_eq!(write_line(&mut out, &json!(1)).unwrap(), Flow::Continue);
        assert_eq!(
            String::from_utf8(out).unwrap(),
            "{\"id\":\"a\",\"nested\":{\"x\":[1,2]}}\n1\n"
        );
    }

    #[test]
    fn documents_are_pretty_only_when_asked() {
        let value = json!({"a": 1});
        let mut out = Vec::new();
        let _ = write_document(&mut out, &value, false).unwrap();
        assert_eq!(out, b"{\"a\":1}\n");
        let mut out = Vec::new();
        let _ = write_document(&mut out, &value, true).unwrap();
        assert_eq!(out, b"{\n  \"a\": 1\n}\n");
    }

    #[test]
    fn numbers_are_written_as_received_also_when_pretty() {
        let json = crate::json::Json::parse("{\"b\":1.10,\"a\":1e3}").unwrap();
        let mut out = Vec::new();
        let _ = write_line(&mut out, &json).unwrap();
        let _ = write_document(&mut out, &json, true).unwrap();
        assert_eq!(
            String::from_utf8(out).unwrap(),
            "{\"a\":1e3,\"b\":1.10}\n{\n  \"a\": 1e3,\n  \"b\": 1.10\n}\n"
        );
    }

    #[test]
    fn a_closed_pipe_stops_quietly_and_other_errors_fail() {
        let mut closed = Failing(io::ErrorKind::BrokenPipe);
        assert_eq!(write_line(&mut closed, &json!(1)).unwrap(), Flow::Closed);
        assert_eq!(
            write_document(&mut closed, &json!(1), false).unwrap(),
            Flow::Closed
        );
        assert_eq!(flush(&mut closed).unwrap(), Flow::Closed);
        let mut full = Failing(io::ErrorKind::StorageFull);
        let err = write_line(&mut full, &json!(1)).unwrap_err();
        assert_eq!(err.exit_code(), 1);
        assert!(err.to_string().contains("standard output"), "{err}");
    }
}
