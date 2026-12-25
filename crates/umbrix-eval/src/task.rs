//! Background work started with `spawn` / `paralelo`.

use crate::snapshot::Snapshot;
use std::fmt;
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;

/// What a finished task leaves behind.
pub struct Outcome {
    /// The value given with `dar`, or the message of the error that stopped the task.
    pub result: Result<Snapshot, String>,
    /// Lines printed while output is being captured.
    pub output: Vec<String>,
}

enum State {
    Running(Option<JoinHandle<Outcome>>),
    Done(Arc<Result<Snapshot, String>>),
}

/// Handle shared by everyone who may wait for the task, on any thread.
pub struct Task {
    state: Mutex<State>,
    /// Lines not yet handed over to the program that started the task.
    output: Mutex<Vec<String>>,
}

impl Task {
    pub fn new(handle: JoinHandle<Outcome>) -> Arc<Self> {
        Arc::new(Self {
            state: Mutex::new(State::Running(Some(handle))),
            output: Mutex::default(),
        })
    }

    /// Waits until the task ends. Later calls return the same result at once.
    pub fn wait(&self) -> Arc<Result<Snapshot, String>> {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        if let State::Running(handle) = &mut *state {
            let outcome = handle
                .take()
                .and_then(|h| h.join().ok())
                .unwrap_or_else(|| Outcome {
                    result: Err("La tarea en paralelo se interrumpió".into()),
                    output: Vec::new(),
                });
            *self.output.lock().unwrap_or_else(PoisonError::into_inner) = outcome.output;
            *state = State::Done(Arc::new(outcome.result));
        }
        match &*state {
            State::Done(result) => Arc::clone(result),
            State::Running(_) => unreachable!("the task was joined above"),
        }
    }

    pub fn is_finished(&self) -> bool {
        // A locked state means that someone is still waiting for it.
        match self.state.try_lock().as_deref() {
            Ok(State::Running(Some(h))) => h.is_finished(),
            Ok(State::Done(_)) => true,
            _ => false,
        }
    }

    pub fn take_output(&self) -> Vec<String> {
        std::mem::take(&mut *self.output.lock().unwrap_or_else(PoisonError::into_inner))
    }
}

impl fmt::Debug for Task {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Task")
    }
}
