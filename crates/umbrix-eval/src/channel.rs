//! How background tasks agree: a queue that carries values between them, and turns to do
//! something one at a time.

use crate::snapshot::Snapshot;
use std::collections::{HashMap, VecDeque};
use std::fmt;
use std::sync::{Condvar, Mutex, MutexGuard, OnceLock, PoisonError};
use std::thread::{self, ThreadId};
use std::time::{Duration, Instant};

#[derive(Default)]
struct State {
    waiting: VecDeque<Snapshot>,
    closed: bool,
}

pub struct Channel {
    state: Mutex<State>,
    changed: Condvar,
    /// Values that may wait to be received; sending more makes the sender wait.
    capacity: usize,
}

pub enum Received {
    Value(Snapshot),
    /// Closed, and everything sent was already received.
    Closed,
    TimedOut,
}

impl Channel {
    pub fn new(capacity: Option<usize>) -> Self {
        Self {
            state: Mutex::default(),
            changed: Condvar::new(),
            capacity: capacity.unwrap_or(usize::MAX).max(1),
        }
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Returns false if the channel is closed.
    pub fn send(&self, value: Snapshot) -> bool {
        let mut state = self.lock();
        while !state.closed && state.waiting.len() >= self.capacity {
            state = self
                .changed
                .wait(state)
                .unwrap_or_else(PoisonError::into_inner);
        }
        if state.closed {
            return false;
        }
        state.waiting.push_back(value);
        self.changed.notify_all();
        true
    }

    pub fn receive(&self, limit: Option<Duration>) -> Received {
        let until = limit.map(|l| Instant::now() + l);
        let mut state = self.lock();
        loop {
            if let Some(value) = state.waiting.pop_front() {
                self.changed.notify_all();
                return Received::Value(value);
            }
            if state.closed {
                return Received::Closed;
            }
            state = match until {
                None => self
                    .changed
                    .wait(state)
                    .unwrap_or_else(PoisonError::into_inner),
                Some(until) => {
                    let left = until.saturating_duration_since(Instant::now());
                    if left.is_zero() {
                        return Received::TimedOut;
                    }
                    self.changed
                        .wait_timeout(state, left)
                        .unwrap_or_else(PoisonError::into_inner)
                        .0
                }
            };
        }
    }

    pub fn close(&self) {
        self.lock().closed = true;
        self.changed.notify_all();
    }
}

impl fmt::Debug for Channel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Channel")
    }
}

/// Who has each turn, and how many times it took it: an action may call another one that
/// needs the same turn.
#[derive(Default)]
struct Turns {
    taken: Mutex<HashMap<String, (ThreadId, usize)>>,
    changed: Condvar,
}

/// The turn of a name, which is of this thread until it is dropped.
pub struct Turn {
    name: String,
}

impl Turn {
    fn all() -> &'static Turns {
        static ALL: OnceLock<Turns> = OnceLock::new();
        ALL.get_or_init(Turns::default)
    }

    /// Waits until nobody else has it.
    pub fn take(name: &str) -> Self {
        let me = thread::current().id();
        let turns = Self::all();
        let mut taken = turns.taken.lock().unwrap_or_else(PoisonError::into_inner);
        while taken.get(name).is_some_and(|(owner, _)| *owner != me) {
            taken = turns
                .changed
                .wait(taken)
                .unwrap_or_else(PoisonError::into_inner);
        }
        taken.entry(name.to_string()).or_insert((me, 0)).1 += 1;
        Self { name: name.to_string() }
    }
}

impl Drop for Turn {
    fn drop(&mut self) {
        let turns = Self::all();
        let mut taken = turns.taken.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((_, times)) = taken.get_mut(&self.name) {
            *times -= 1;
            if *times == 0 {
                taken.remove(&self.name);
                turns.changed.notify_all();
            }
        }
    }
}
