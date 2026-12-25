//! Time spent in each action, for `umbrix perfil`.

use crate::ir::Proto;
use crate::{Interpreter, Text};
use std::collections::HashMap;
use std::time::{Duration, Instant};
use umbrix_ast::Span;

#[derive(Debug, Clone)]
pub struct ActionStats {
    pub name: String,
    pub at: Span,
    pub calls: u64,
    /// Without the actions it called.
    pub own: Duration,
    /// With them. A recursive action counts only its outermost call.
    pub total: Duration,
}

#[derive(Default)]
pub(crate) struct Profile {
    /// Time already attributed to the calls made by each running action.
    inner: Vec<Duration>,
    running: HashMap<(Text, u32, usize), u32>,
    stats: HashMap<(Text, u32, usize), ActionStats>,
}

impl Interpreter {
    pub fn start_profile(&mut self) {
        self.profile = Some(Profile::default());
        self.is_traced = true;
    }

    /// The actions that ran, the most expensive first.
    pub fn take_profile(&mut self) -> Vec<ActionStats> {
        let mut out: Vec<ActionStats> = self
            .profile
            .take()
            .unwrap_or_default()
            .stats
            .into_values()
            .collect();
        out.sort_by(|a, b| b.own.cmp(&a.own).then_with(|| a.name.cmp(&b.name)));
        out
    }

    pub(crate) fn profile_enter(&mut self) -> Instant {
        if let Some(p) = &mut self.profile {
            p.inner.push(Duration::ZERO);
        }
        Instant::now()
    }

    pub(crate) fn profile_leave(&mut self, proto: &Proto, started: Instant) {
        let elapsed = started.elapsed();
        let Some(p) = &mut self.profile else {
            return;
        };
        let inner = p.inner.pop().unwrap_or_default();
        if let Some(outer) = p.inner.last_mut() {
            *outer += elapsed;
        }
        let key = (proto.name.clone(), proto.at.file, proto.at.line);
        let stats = p.stats.entry(key.clone()).or_insert_with(|| ActionStats {
            name: proto.name.to_string(),
            at: proto.at,
            calls: 0,
            own: Duration::ZERO,
            total: Duration::ZERO,
        });
        stats.calls += 1;
        stats.own += elapsed.saturating_sub(inner);
        // `running` is filled when the action starts, see `profile_start`.
        let depth = p.running.entry(key).or_default();
        *depth = depth.saturating_sub(1);
        if *depth == 0 {
            stats.total += elapsed;
        }
    }

    pub(crate) fn profile_start(&mut self, proto: &Proto) {
        if let Some(p) = &mut self.profile {
            let key = (proto.name.clone(), proto.at.file, proto.at.line);
            *p.running.entry(key).or_default() += 1;
        }
    }
}
