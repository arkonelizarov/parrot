//! Messages from Claude, one per line, and those that wait while one is dealt with.

use std::collections::VecDeque;
use std::io::{self, Read};
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};

use super::protocol::{self, Id};

const MAX_LINE: usize = 64 * 1024;
/// The rest stay in the pipe and not in memory.
const MAX_WAITING: usize = 16;

#[derive(Clone, Debug, PartialEq)]
pub enum Line {
    Text(Vec<u8>),
    TooLong,
}

/// However long a line is, not much more than `MAX_LINE` of it is kept.
pub struct Lines<R> {
    input: R,
    buffer: Vec<u8>,
    skipping: bool,
}

impl<R: Read> Lines<R> {
    pub fn new(input: R) -> Self {
        Self {
            input,
            buffer: Vec::new(),
            skipping: false,
        }
    }

    /// `None` at the end. What came without a line break was cut off and doesn't count.
    pub fn next(&mut self) -> Option<Line> {
        let mut bytes = [0; 8192];
        loop {
            if let Some(end) = self.buffer.iter().position(|byte| *byte == b'\n') {
                let mut line: Vec<u8> = self.buffer.drain(..=end).collect();
                line.pop();
                let too_long = std::mem::take(&mut self.skipping) || line.len() > MAX_LINE;
                return Some(if too_long {
                    Line::TooLong
                } else {
                    Line::Text(line)
                });
            }
            if self.buffer.len() > MAX_LINE {
                self.skipping = true;
            }
            if self.skipping {
                self.buffer.clear();
            }
            match self.input.read(&mut bytes) {
                Ok(0) => return None,
                Ok(count) => self.buffer.extend_from_slice(&bytes[..count]),
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(_) => return None,
            }
        }
    }
}

#[derive(Default)]
struct State {
    waiting: VecDeque<Line>,
    /// What is being dealt with.
    current: Option<Id>,
    /// Claude expects no answer to it any more.
    taken_back: bool,
    closed: bool,
    stopped: bool,
}

#[derive(Default)]
pub struct Inbox {
    state: Mutex<State>,
    changed: Condvar,
}

impl Inbox {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Returns once there is room for another one.
    pub fn put(&self, line: Line) {
        let mut state = self.lock();
        if let Some(id) = protocol::taken_back(&line) {
            state
                .waiting
                .retain(|waiting| protocol::id_of(waiting).as_ref() != Some(&id));
            if state.current.as_ref() == Some(&id) {
                state.taken_back = true;
            }
            self.changed.notify_all();
            return;
        }
        state.waiting.push_back(line);
        self.changed.notify_all();
        while state.waiting.len() >= MAX_WAITING && !state.stopped {
            state = self
                .changed
                .wait(state)
                .unwrap_or_else(PoisonError::into_inner);
        }
    }

    /// Claude has closed its end, which is how it says goodbye. What was begun is still
    /// answered, but nothing new is begun.
    pub fn close(&self) {
        let mut state = self.lock();
        state.closed = true;
        state.waiting.clear();
        self.changed.notify_all();
    }

    /// Nobody waits for answers any more, so nothing new is begun.
    pub fn stop(&self) {
        let mut state = self.lock();
        state.stopped = true;
        state.waiting.clear();
        self.changed.notify_all();
    }

    /// `None` at the end.
    pub fn next(&self) -> Option<Line> {
        let mut state = self.lock();
        state.current = None;
        state.taken_back = false;
        loop {
            if state.stopped {
                return None;
            }
            if let Some(line) = state.waiting.pop_front() {
                state.current = protocol::id_of(&line);
                self.changed.notify_all();
                return Some(line);
            }
            if state.closed {
                return None;
            }
            state = self
                .changed
                .wait(state)
                .unwrap_or_else(PoisonError::into_inner);
        }
    }

    /// Whether nobody waits for the answer that is being worked on.
    pub fn is_unwanted(&self) -> bool {
        let state = self.lock();
        state.taken_back || state.stopped
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(text: &str) -> Line {
        Line::Text(text.as_bytes().to_vec())
    }

    fn request(id: u32) -> Line {
        text(&format!(r#"{{"jsonrpc":"2.0","id":{id},"method":"ping"}}"#))
    }

    fn cancel(id: u32) -> Line {
        text(&format!(
            r#"{{"jsonrpc":"2.0","method":"notifications/cancelled","params":{{"requestId":{id}}}}}"#
        ))
    }

    #[test]
    fn lines_have_a_limit() {
        let mut input = b"one\n\n".to_vec();
        input.extend(vec![b'x'; MAX_LINE]);
        input.push(b'\n');
        input.extend(vec![b'y'; MAX_LINE + 1]);
        input.push(b'\n');
        input.extend(vec![b'z'; 1_000_000]);
        input.extend(b"\ntwo\ncut off");
        let mut lines = Lines::new(&input[..]);
        assert_eq!(lines.next(), Some(text("one")));
        assert_eq!(lines.next(), Some(text("")));
        assert_eq!(lines.next(), Some(Line::Text(vec![b'x'; MAX_LINE])));
        assert_eq!(lines.next(), Some(Line::TooLong));
        assert_eq!(lines.next(), Some(Line::TooLong));
        assert_eq!(lines.next(), Some(text("two")));
        assert_eq!(lines.next(), None);
    }

    #[test]
    fn what_is_taken_back_is_never_begun() {
        let inbox = Inbox::default();
        for id in [1, 2, 3] {
            inbox.put(request(id));
        }
        inbox.put(cancel(2));
        assert_eq!(inbox.next(), Some(request(1)));
        assert!(!inbox.is_unwanted());
        inbox.put(cancel(1));
        assert!(inbox.is_unwanted());
        assert_eq!(inbox.next(), Some(request(3)));
        assert!(!inbox.is_unwanted());
        inbox.close();
        assert_eq!(inbox.next(), None);
    }

    #[test]
    fn nothing_new_is_begun_at_the_end_but_what_was_begun_is_answered() {
        let inbox = Inbox::default();
        inbox.put(request(1));
        inbox.put(request(2));
        assert_eq!(inbox.next(), Some(request(1)));
        inbox.close();
        assert!(!inbox.is_unwanted());
        inbox.stop();
        assert!(inbox.is_unwanted());
        assert_eq!(inbox.next(), None);
    }

    #[test]
    fn only_so_many_wait() {
        let inbox = Inbox::default();
        std::thread::scope(|scope| {
            scope.spawn(|| {
                for id in 0..100 {
                    inbox.put(request(id));
                }
            });
            for id in 0..100 {
                assert_eq!(inbox.next(), Some(request(id)));
                assert!(inbox.lock().waiting.len() <= MAX_WAITING);
            }
        });
    }
}
