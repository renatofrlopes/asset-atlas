//! What every queue job is doing, kept in the backend. The window learns this from
//! `download-progress` events; anything without a window (agents, over MCP) asks here.
use serde::Serialize;
use std::collections::HashMap;
use std::sync::Mutex;

/// Finished jobs remembered; the oldest go first.
const KEEP_FINISHED: usize = 200;

/// A job's latest state, with the same fields as a `download-progress` event.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct JobSnapshot {
    pub key: String,
    pub kind: String,
    pub target: Option<String>,
    pub asset_id: String,
    pub title: String,
    /// The texture size for free assets; empty when agents get that as `size`.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub engine_version: String,
    pub state: String,
    pub done_bytes: u64,
    pub total_bytes: u64,
    pub bytes_per_sec: u64,
    pub message: Option<String>,
}

impl JobSnapshot {
    pub fn finished(&self) -> bool {
        matches!(self.state.as_str(), "done" | "failed" | "cancelled")
    }
}

#[derive(Default)]
struct Inner {
    /// Each job with the order it was last queued in.
    jobs: HashMap<String, (u64, JobSnapshot)>,
    next: u64,
}

#[derive(Default)]
pub struct JobBoard(Mutex<Inner>);

impl JobBoard {
    pub fn record(&self, mut s: JobSnapshot) {
        let mut b = self.0.lock().unwrap();
        let old = b.jobs.get(&s.key).cloned();
        // End events carry no byte counts: keep the last ones of this run.
        if s.finished()
            && s.total_bytes == 0
            && let Some((_, o)) = &old
        {
            s.done_bytes = if s.state == "done" {
                o.total_bytes
            } else {
                o.done_bytes
            };
            s.total_bytes = o.total_bytes;
        }
        let order = match old {
            // Queued again after it ended: a new run.
            Some((n, o)) if !o.finished() || s.finished() => n,
            _ => {
                b.next += 1;
                b.next
            }
        };
        b.jobs.insert(s.key.clone(), (order, s));
        b.prune();
    }

    /// Marks a job that crashed as failed.
    pub fn fail(&self, key: &str, message: &str) {
        let mut b = self.0.lock().unwrap();
        if let Some((_, j)) = b.jobs.get_mut(key) {
            j.state = "failed".into();
            j.bytes_per_sec = 0;
            j.message = Some(message.into());
        }
        b.prune();
    }

    pub fn get(&self, key: &str) -> Option<JobSnapshot> {
        let b = self.0.lock().unwrap();
        b.jobs.get(key).map(|(_, j)| j.clone())
    }

    /// Which run of `key` this is. A job queued again after it ended is a new run.
    pub fn run(&self, key: &str) -> Option<u64> {
        self.0.lock().unwrap().jobs.get(key).map(|(n, _)| *n)
    }

    /// Every remembered job, most recently queued first.
    pub fn list(&self) -> Vec<JobSnapshot> {
        let b = self.0.lock().unwrap();
        let mut v: Vec<_> = b.jobs.values().cloned().collect();
        v.sort_by_key(|(n, _)| std::cmp::Reverse(*n));
        v.into_iter().map(|(_, j)| j).collect()
    }
}

impl Inner {
    fn prune(&mut self) {
        let mut ended: Vec<(u64, String)> = self
            .jobs
            .iter()
            .filter(|(_, (_, j))| j.finished())
            .map(|(k, (n, _))| (*n, k.clone()))
            .collect();
        ended.sort();
        for (_, k) in ended.iter().rev().skip(KEEP_FINISHED) {
            self.jobs.remove(k);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn snap(key: &str, state: &str, done: u64, total: u64) -> JobSnapshot {
        JobSnapshot {
            key: key.into(),
            state: state.into(),
            done_bytes: done,
            total_bytes: total,
            ..Default::default()
        }
    }

    #[test]
    fn ended_jobs_keep_their_byte_counts() {
        let b = JobBoard::default();
        b.record(snap("a", "downloading", 40, 100));
        b.record(snap("a", "cancelled", 0, 0));
        let j = b.get("a").unwrap();
        assert_eq!((j.done_bytes, j.total_bytes), (40, 100));
        b.record(snap("b", "downloading", 90, 100));
        b.record(snap("b", "done", 0, 0));
        assert_eq!(b.get("b").unwrap().done_bytes, 100);
    }

    #[test]
    fn a_retry_starts_clean_and_moves_to_the_top() {
        let b = JobBoard::default();
        b.record(snap("a", "downloading", 40, 100));
        b.record(snap("a", "failed", 0, 0));
        b.record(snap("b", "queued", 0, 0));
        assert_eq!(b.list()[0].key, "b");
        b.record(snap("a", "queued", 0, 0));
        let l = b.list();
        assert_eq!((l[0].key.as_str(), l[0].total_bytes), ("a", 0));
        assert_eq!(l.len(), 2);
    }

    #[test]
    fn a_crash_reads_as_failed() {
        let b = JobBoard::default();
        b.record(snap("a", "downloading", 40, 100));
        b.fail("a", "Internal error");
        let j = b.get("a").unwrap();
        assert!(j.finished());
        assert_eq!(j.message.as_deref(), Some("Internal error"));
        b.fail("unknown", "x");
        assert_eq!(b.get("unknown"), None);
    }

    #[test]
    fn only_old_finished_jobs_are_forgotten() {
        let b = JobBoard::default();
        b.record(snap("running", "downloading", 1, 2));
        for i in 0..KEEP_FINISHED + 5 {
            b.record(snap(&format!("j{i}"), "done", 0, 0));
        }
        assert_eq!(b.list().len(), KEEP_FINISHED + 1);
        assert!(b.get("running").is_some());
        assert!(b.get("j0").is_none());
        assert!(b.get(&format!("j{}", KEEP_FINISHED + 4)).is_some());
    }
}
