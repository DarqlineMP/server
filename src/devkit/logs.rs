//! Log lines kept for the developer tools: a tracing layer that writes each event, formatted, into a bounded buffer.

use std::collections::VecDeque;
use std::fmt::Write as _;
use std::sync::{Arc, Mutex, MutexGuard};

use tracing::field::{Field, Visit};
use tracing::{Event, Level, Subscriber};
use tracing_subscriber::layer::{Context, Layer};

use crate::resource::SCRIPT_ERRORS;

/// One log line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogLine {
    /// Counts up from 1 in the order the lines were written.
    pub seq: u64,
    pub level: Level,
    pub target: String,
    /// The message, then its fields as `name=value`.
    pub text: String,
}

impl LogLine {
    /// An error that escaped a resource's Lua code.
    pub fn is_script_error(&self) -> bool {
        self.target == SCRIPT_ERRORS
    }

    /// The script file and line the text names first.
    pub fn script_location(&self) -> Option<(String, u32)> {
        script_location(&self.text)
    }
}

/// The first `file.lua:line` in `text`, in either form Lua writes it: `[string "res/file.lua"]:12:` for a chunk named
/// without a prefix, `res/file.lua:12:` for a file.
pub fn script_location(text: &str) -> Option<(String, u32)> {
    let line_at = |rest: &str| -> Option<u32> {
        let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
        rest[digits.len()..].starts_with(':').then(|| digits.parse().ok())?
    };
    if let Some(start) = text.find("[string \"") {
        let rest = &text[start + "[string \"".len()..];
        if let Some(end) = rest.find("\"]:")
            && let Some(line) = line_at(&rest[end + "\"]:".len()..])
        {
            return Some((rest[..end].to_string(), line));
        }
    }
    let mut from = 0;
    while let Some(at) = text[from..].find(".lua:") {
        let end = from + at + ".lua".len();
        let start = text[..end]
            .rfind(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | '(' | '[' | '<'))
            .map_or(0, |i| i + 1);
        if start < end - ".lua".len()
            && let Some(line) = line_at(&text[end + 1..])
        {
            return Some((text[start..end].to_string(), line));
        }
        from = end;
    }
    None
}

struct Lines {
    lines: VecDeque<LogLine>,
    last: u64,
    capacity: usize,
    script_errors: u64,
}

/// The last lines written, shared between the layer and its readers.
#[derive(Clone)]
pub struct LogBuffer(Arc<Mutex<Lines>>);

impl LogBuffer {
    /// A buffer that keeps the last `capacity` lines.
    pub fn new(capacity: usize) -> LogBuffer {
        LogBuffer(Arc::new(Mutex::new(Lines {
            lines: VecDeque::with_capacity(capacity.min(1024)),
            last: 0,
            capacity: capacity.max(1),
            script_errors: 0,
        })))
    }

    // A panic while the lock was held leaves whole lines behind: the buffer stays readable.
    fn lock(&self) -> MutexGuard<'_, Lines> {
        self.0.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// The kept lines written after line `seq`, oldest first, and the number of the last line written (0 before the
    /// first), read together.
    pub fn after(&self, seq: u64) -> (Vec<LogLine>, u64) {
        let lines = self.lock();
        (
            lines.lines.iter().filter(|l| l.seq > seq).cloned().collect(),
            lines.last,
        )
    }

    /// The script errors written so far, those the buffer no longer keeps too.
    pub fn script_errors(&self) -> u64 {
        self.lock().script_errors
    }

    fn push(&self, level: Level, target: &str, text: String) {
        let mut lines = self.lock();
        lines.last += 1;
        if target == SCRIPT_ERRORS {
            lines.script_errors += 1;
        }
        let seq = lines.last;
        if lines.lines.len() == lines.capacity {
            lines.lines.pop_front();
        }
        lines.lines.push_back(LogLine {
            seq,
            level,
            target: target.to_string(),
            text,
        });
    }
}

#[derive(Default)]
struct Text {
    message: String,
    fields: String,
}

impl Visit for Text {
    fn record_str(&mut self, field: &Field, value: &str) {
        if field.name() == "message" {
            self.message.push_str(value);
        } else {
            let _ = write!(self.fields, " {}={value:?}", field.name());
        }
    }

    fn record_debug(&mut self, field: &Field, value: &dyn std::fmt::Debug) {
        if field.name() == "message" {
            let _ = write!(self.message, "{value:?}");
        } else {
            let _ = write!(self.fields, " {}={value:?}", field.name());
        }
    }
}

impl<S: Subscriber> Layer<S> for LogBuffer {
    fn on_event(&self, event: &Event<'_>, _: Context<'_, S>) {
        let mut text = Text::default();
        event.record(&mut text);
        let meta = event.metadata();
        self.push(*meta.level(), meta.target(), text.message + &text.fields);
    }
}

#[cfg(test)]
mod tests {
    use tracing_subscriber::layer::SubscriberExt;

    use super::*;

    #[test]
    fn the_buffer_keeps_the_last_lines_with_their_fields_and_tells_script_errors() {
        let buffer = LogBuffer::new(2);
        let subscriber = tracing_subscriber::registry().with(buffer.clone());
        tracing::subscriber::with_default(subscriber, || {
            tracing::info!("first");
            tracing::warn!(resource = %"race", "second");
            tracing::warn!(target: SCRIPT_ERRORS, "'/go' handler error: [string \"race/server.lua\"]:7: boom");
        });
        let (lines, last) = buffer.after(0);
        assert_eq!(last, 3);
        assert_eq!(buffer.script_errors(), 1);
        assert_eq!(lines.len(), 2, "{lines:?}");
        assert_eq!(lines[0].seq, 2);
        assert_eq!(lines[0].text, "second resource=race");
        assert!(!lines[0].is_script_error());
        assert!(lines[1].is_script_error());
        assert_eq!(lines[1].script_location(), Some(("race/server.lua".to_string(), 7)));
        assert_eq!(buffer.after(2).0.len(), 1);
    }

    #[test]
    fn a_location_is_read_in_both_forms_lua_writes() {
        assert_eq!(
            script_location("x [string \"a/b.lua\"]:12: bad"),
            Some(("a/b.lua".to_string(), 12))
        );
        assert_eq!(
            script_location("race/tests/start.lua:4: expected 1, got 2"),
            Some(("race/tests/start.lua".to_string(), 4))
        );
        assert_eq!(script_location("a.lua: no line"), None);
        assert_eq!(script_location("nothing here"), None);
    }
}
