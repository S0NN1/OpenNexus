//! Whether a watch polls follows from the connections as they are now, not as they were when it
//! was added, so [`Watches::reconfigure`] is told of every change. No clock: callers pass the time.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::time::{Duration, Instant};

use opennexus_core::{Connection, ConnectionKind, DEFAULT_POLL, Watch};

use crate::Owner;
use crate::value::{extract, topic_matches};

/// The owners of the watches whose value changed; None when none did.
pub(crate) type Changed = Option<HashSet<Owner>>;

struct Slot {
    value: Option<String>,
    owners: HashSet<Owner>,
    /// MQTT: whether the broker was asked for this watch, and the topics received since the
    /// connection came up.
    asked: bool,
    heard: HashSet<String>,
    /// None on kinds that don't poll, and while the connection doesn't exist.
    next_poll: Option<Instant>,
    polling: bool,
    /// Changes whenever a poll already under way no longer speaks for this watch.
    stamp: u64,
}

#[derive(Debug)]
pub(crate) struct Poll {
    pub watch: Watch,
    stamp: u64,
}

#[derive(Default)]
pub(crate) struct Watches {
    slots: HashMap<Watch, Slot>,
    connections: BTreeMap<String, Connection>,
    /// Never handed out twice, so a watch dropped and added again doesn't take its predecessor's
    /// answer.
    stamps: u64,
}

fn is_http(connections: &BTreeMap<String, Connection>, name: &str) -> bool {
    connections
        .get(name)
        .is_some_and(|c| c.kind == ConnectionKind::Http)
}

impl Watches {
    /// Values stay until something newer arrives, except on removed connections.
    pub fn reconfigure(&mut self, connections: &BTreeMap<String, Connection>, now: Instant) -> Changed {
        for (w, slot) in &mut self.slots {
            if self.connections.get(&w.connection) != connections.get(&w.connection) {
                self.stamps += 1;
                slot.stamp = self.stamps;
                slot.polling = false;
                slot.next_poll = is_http(connections, &w.connection).then_some(now);
            }
        }
        self.connections = connections.clone();
        self.clear(|w| !connections.contains_key(&w.connection))
    }

    /// True if the watch is new.
    pub fn add(&mut self, owner: Owner, w: &Watch, now: Instant) -> bool {
        if let Some(slot) = self.slots.get_mut(w) {
            slot.owners.insert(owner);
            return false;
        }
        let poll = is_http(&self.connections, &w.connection);
        self.stamps += 1;
        self.slots.insert(
            w.clone(),
            Slot {
                value: None,
                owners: HashSet::from([owner]),
                asked: false,
                heard: HashSet::new(),
                next_poll: poll.then_some(now),
                polling: false,
                stamp: self.stamps,
            },
        );
        true
    }

    /// Returns the names of the connections to resync.
    pub fn set(&mut self, owner: Owner, watches: &[Watch], now: Instant) -> BTreeSet<String> {
        let want: HashSet<&Watch> = watches.iter().collect();
        let mut touched = self.remove(owner, |w| !want.contains(w));
        for w in watches {
            if self.add(owner, w, now) {
                touched.insert(w.connection.clone());
            }
        }
        touched
    }

    pub fn release(&mut self, owner: Owner) -> BTreeSet<String> {
        self.remove(owner, |_| true)
    }

    fn remove(&mut self, owner: Owner, f: impl Fn(&Watch) -> bool) -> BTreeSet<String> {
        let mut touched = BTreeSet::new();
        self.slots.retain(|w, slot| {
            if f(w) && slot.owners.remove(&owner) {
                touched.insert(w.connection.clone());
            }
            !slot.owners.is_empty()
        });
        touched
    }

    pub fn value(&self, w: &Watch) -> Option<String> {
        self.slots.get(w).and_then(|s| s.value.clone())
    }

    pub fn on<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a Watch> {
        self.slots.keys().filter(move |w| w.connection == name)
    }

    /// Calls `f` with each MQTT source, and whether its watch is new since the last call.
    pub fn sources(&mut self, name: &str, mut f: impl FnMut(&str, bool)) {
        for (w, slot) in self.slots.iter_mut().filter(|(w, _)| w.connection == name) {
            f(&w.source, !std::mem::replace(&mut slot.asked, true));
        }
    }

    pub fn forget_heard(&mut self, name: &str) {
        for (_, slot) in self.slots.iter_mut().filter(|(w, _)| w.connection == name) {
            slot.heard.clear();
        }
    }

    /// An MQTT message. A retained one on a topic already heard may be older than the value.
    pub fn message(&mut self, name: &str, topic: &str, text: &str, retained: bool) -> Changed {
        let mut take = HashSet::new();
        for (w, slot) in &mut self.slots {
            if w.connection == name && topic_matches(&w.source, topic) {
                let first = slot.heard.insert(topic.to_string());
                if first || !retained {
                    take.insert(w.clone());
                }
            }
        }
        self.update(name, |w| {
            take.contains(w).then(|| extract(text, &w.pointer)).flatten()
        })
    }

    /// `f` gives a watch's new value, or None to leave it.
    pub fn update(&mut self, name: &str, f: impl Fn(&Watch) -> Option<String>) -> Changed {
        let mut changed = None;
        for (w, slot) in &mut self.slots {
            if w.connection != name {
                continue;
            }
            if let Some(v) = f(w)
                && slot.value.as_ref() != Some(&v)
            {
                slot.value = Some(v);
                changed
                    .get_or_insert_with(HashSet::new)
                    .extend(slot.owners.iter().copied());
            }
        }
        changed
    }

    pub fn clear(&mut self, f: impl Fn(&Watch) -> bool) -> Changed {
        let mut changed = None;
        for (w, slot) in &mut self.slots {
            if f(w) && slot.value.take().is_some() {
                changed
                    .get_or_insert_with(HashSet::new)
                    .extend(slot.owners.iter().copied());
            }
        }
        changed
    }

    /// Each stays out of further calls until it is [`Watches::polled`] or [`Watches::postpone`]d.
    pub fn due(&mut self, now: Instant) -> Vec<Poll> {
        let mut due = Vec::new();
        for (w, slot) in &mut self.slots {
            if !slot.polling && slot.next_poll.is_some_and(|t| t <= now) {
                slot.polling = true;
                due.push(Poll {
                    watch: w.clone(),
                    stamp: slot.stamp,
                });
            }
        }
        due
    }

    fn current(&mut self, poll: &Poll) -> Option<&mut Slot> {
        self.slots.get_mut(&poll.watch).filter(|s| s.stamp == poll.stamp)
    }

    /// `value` is None when the poll failed or found nothing; the old value is then cleared.
    pub fn polled(&mut self, poll: &Poll, value: Option<String>, now: Instant) -> Changed {
        let w = &poll.watch;
        let interval = Duration::from_secs(u64::from(w.interval.unwrap_or(DEFAULT_POLL).max(1)));
        let slot = self.current(poll)?;
        slot.polling = false;
        slot.next_poll = Some(now + interval);
        match value {
            Some(v) => self.update(&w.connection, |x| (x == w).then(|| v.clone())),
            None => self.clear(|x| x == w),
        }
    }

    pub fn postpone(&mut self, poll: &Poll, now: Instant) {
        if let Some(slot) = self.current(poll) {
            slot.polling = false;
            slot.next_poll = Some(now + Duration::from_secs(u64::from(DEFAULT_POLL)));
        }
    }

    pub fn next_due(&self) -> Option<Instant> {
        self.slots
            .values()
            .filter(|s| !s.polling)
            .filter_map(|s| s.next_poll)
            .min()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use opennexus_core::ConnectionKind::{HomeAssistant, Http, Mqtt};

    type Setup = Option<(ConnectionKind, &'static str)>;
    const A: Setup = Some((Http, "http://a"));
    const B: Setup = Some((Http, "http://b"));
    const MQTT: Setup = Some((Mqtt, "mqtt://a"));
    const HA: Setup = Some((HomeAssistant, "http://a"));

    fn conns(c: Setup) -> BTreeMap<String, Connection> {
        c.into_iter()
            .map(|(kind, url)| ("api".to_string(), Connection::new(kind, url)))
            .collect()
    }

    fn watch(interval: Option<u32>) -> Watch {
        Watch {
            connection: "api".into(),
            source: "/state".into(),
            pointer: String::new(),
            interval,
        }
    }

    fn at(t0: Instant, secs: u64) -> Instant {
        t0 + Duration::from_secs(secs)
    }

    fn owners(o: &[Owner]) -> Changed {
        Some(o.iter().copied().collect())
    }

    #[test]
    fn a_connection_change_decides_polling_and_values() {
        // Before, after, when next due (seconds), value kept.
        let table: &[(Setup, Setup, Option<u64>, bool)] = &[
            (None, A, Some(10), true),
            (MQTT, A, Some(10), true),
            (A, A, Some(61), true),
            (A, B, Some(10), true),
            (A, MQTT, None, true),
            (A, HA, None, true),
            (A, None, None, false),
            (MQTT, HA, None, true),
            (None, MQTT, None, true),
        ];
        for (i, &(before, after, due, kept)) in table.iter().enumerate() {
            let t0 = Instant::now();
            let w = watch(Some(60));
            let mut r = Watches::default();
            r.reconfigure(&conns(before), t0);
            r.add(7, &w, t0);
            let polls = r.due(t0);
            match polls.first() {
                Some(p) => r.polled(p, Some("v".into()), at(t0, 1)),
                None => r.update("api", |_| Some("v".into())),
            };
            let changed = r.reconfigure(&conns(after), at(t0, 10));
            assert_eq!(r.next_due(), due.map(|s| at(t0, s)), "row {i}");
            assert_eq!(r.value(&w).as_deref(), kept.then_some("v"), "row {i}");
            assert_eq!(changed, if kept { None } else { owners(&[7]) }, "row {i}");
        }
    }

    #[test]
    fn a_poll_outdated_by_a_connection_change_is_ignored() {
        for (i, &(after, due)) in [(B, Some(5)), (MQTT, None), (None, None)].iter().enumerate() {
            let t0 = Instant::now();
            let w = watch(Some(60));
            let mut r = Watches::default();
            r.reconfigure(&conns(A), t0);
            r.add(7, &w, t0);
            let old = r.due(t0);
            r.reconfigure(&conns(after), at(t0, 5));
            assert_eq!(r.polled(&old[0], Some("old".into()), at(t0, 6)), None, "row {i}");
            assert_eq!(r.value(&w), None, "row {i}");
            assert_eq!(r.next_due(), due.map(|s| at(t0, s)), "row {i}");
        }
    }

    #[test]
    fn polls_follow_the_interval() {
        for (interval, wait) in [(Some(5), 5), (Some(0), 1), (None, 30)] {
            let t0 = Instant::now();
            let w = watch(interval);
            let mut r = Watches::default();
            r.reconfigure(&conns(A), t0);
            assert_eq!(r.next_due(), None);
            r.add(7, &w, t0);
            assert_eq!(r.next_due(), Some(t0));
            let polls = r.due(t0);
            assert_eq!(polls.len(), 1);
            assert!(r.due(at(t0, 100)).is_empty(), "one poll at a time");
            assert_eq!(r.next_due(), None, "nothing while in flight");
            assert_eq!(r.polled(&polls[0], Some("1".into()), at(t0, 2)), owners(&[7]));
            assert_eq!(r.next_due(), Some(at(t0, 2 + wait)));
            assert!(r.due(at(t0, 1 + wait)).is_empty());
            assert_eq!(r.due(at(t0, 2 + wait)).len(), 1);
        }
    }

    #[test]
    fn a_failed_poll_clears_and_a_postponed_one_keeps_the_value() {
        let t0 = Instant::now();
        let w = watch(Some(5));
        let mut r = Watches::default();
        r.reconfigure(&conns(A), t0);
        r.add(7, &w, t0);
        let p = r.due(t0);
        r.polled(&p[0], Some("1".into()), t0);
        let p = r.due(at(t0, 5));
        r.postpone(&p[0], at(t0, 5));
        assert_eq!(r.value(&w).as_deref(), Some("1"));
        assert_eq!(r.next_due(), Some(at(t0, 35)));
        let p = r.due(at(t0, 35));
        assert_eq!(r.polled(&p[0], None, at(t0, 36)), owners(&[7]));
        assert_eq!(r.value(&w), None);
    }

    #[test]
    fn a_watch_lasts_while_someone_uses_it() {
        let t0 = Instant::now();
        let w = watch(None);
        let mut r = Watches::default();
        r.reconfigure(&conns(A), t0);
        assert!(r.add(1, &w, t0));
        assert!(!r.add(2, &w, t0));
        assert!(r.set(1, &[], t0).contains("api"));
        assert_eq!(r.next_due(), Some(t0));
        assert!(r.release(2).contains("api"));
        assert_eq!(r.next_due(), None);
    }
}
