//! What happened, for each kind of alert: since the daemon started (shown by the widget),
//! and in the current summary window (the hourly summary notification).
//!
//! An episode is an alert from the sample where it appears to the one where it is gone.
//! The firmware flags are held (see `alerts::FLAG_HOLD`), so a blinking flag is one episode.
//! Pure logic, the clocks are passed in.

use crate::alerts::Alert;
use crate::sensors::{Reading, VoltageKind};
use std::collections::BTreeMap;
use std::time::{Duration, Instant, SystemTime};

/// A gap between two samples longer than this is not counted in a duration (the computer
/// was suspended, or the clock jumped)
const MAX_STEP: Duration = Duration::from_secs(120);

/// The episodes of one kind of alert
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Stats {
    /// Episodes that started
    pub count: u32,
    /// Time spent in an episode
    pub total: Duration,
    /// During the episodes: the highest CPU temperature (temperature alert), the lowest 5 V
    /// input (voltage and under-voltage alerts, Raspberry Pi 5); none for the other kinds
    pub extreme: Option<f64>,
    /// When the first and the last episode started, and when the last one ended
    pub first: Option<SystemTime>,
    pub last: Option<SystemTime>,
    pub last_end: Option<SystemTime>,
    /// An episode is going on
    pub active: bool,
}

impl Stats {
    fn is_empty(&self) -> bool {
        self.count == 0 && !self.active && self.total.is_zero()
    }

    fn update(&mut self, kind: u8, was_active: bool, step: Duration, value: Option<f64>, wall: SystemTime) {
        if was_active && self.active {
            self.total += step;
        } else {
            self.count += 1;
            self.first.get_or_insert(wall);
            self.last = Some(wall);
            self.last_end = None;
        }
        self.active = true;
        self.extreme = match (self.extreme, value) {
            (Some(a), Some(b)) => Some(if kind == Alert::TEMPERATURE { a.max(b) } else { a.min(b) }),
            (a, b) => a.or(b),
        };
    }

    fn end(&mut self, wall: SystemTime) {
        self.active = false;
        self.last_end = Some(wall);
    }
}

/// The value an extreme is kept of, for a kind of alert
fn value(kind: u8, r: &Reading) -> Option<f64> {
    match kind {
        Alert::TEMPERATURE => r.temperature,
        Alert::VOLTAGE | Alert::UNDERVOLTAGE => r.voltage.filter(|_| r.voltage_kind == VoltageKind::Supply5V),
        _ => None,
    }
}

/// The kinds that appeared and went away at a sample
#[derive(Debug, Default, PartialEq)]
pub struct Change {
    pub started: Vec<u8>,
    pub ended: Vec<u8>,
}

#[derive(Debug, Default)]
pub struct Tracker {
    since_start: BTreeMap<u8, Stats>,
    window: BTreeMap<u8, Stats>,
    window_start: Option<Instant>,
    previous: Option<Instant>,
    /// The kinds active at the previous sample
    active: Vec<u8>,
}

impl Tracker {
    /// One sample: the active alerts and the reading they come from
    pub fn observe(&mut self, alerts: &[Alert], r: &Reading, now: Instant, wall: SystemTime) -> Change {
        self.window_start.get_or_insert(now);
        let step = self
            .previous
            .map(|p| now.saturating_duration_since(p))
            .filter(|d| *d <= MAX_STEP)
            .unwrap_or_default();
        let mut kinds: Vec<u8> = alerts.iter().map(Alert::kind).collect();
        kinds.dedup();
        let mut change = Change::default();
        for &k in &kinds {
            let was = self.active.contains(&k);
            let v = value(k, r);
            self.since_start.entry(k).or_default().update(k, was, step, v, wall);
            self.window.entry(k).or_default().update(k, was, step, v, wall);
            if !was {
                change.started.push(k);
            }
        }
        for &k in &self.active {
            if !kinds.contains(&k) {
                for map in [&mut self.since_start, &mut self.window] {
                    if let Some(s) = map.get_mut(&k) {
                        s.end(wall);
                    }
                }
                change.ended.push(k);
            }
        }
        self.active = kinds;
        self.previous = Some(now);
        change
    }

    /// How long the current summary window has been open
    pub fn window_age(&self, now: Instant) -> Duration {
        self.window_start.map_or(Duration::ZERO, |t| now.saturating_duration_since(t))
    }

    /// Ends the summary window: what happened in it, by kind; a new one starts now. An
    /// episode still going on carries over (it shows in the next window as "still on")
    pub fn take_window(&mut self, now: Instant) -> Vec<(u8, Stats)> {
        self.window_start = Some(now);
        let out: Vec<(u8, Stats)> =
            std::mem::take(&mut self.window).into_iter().filter(|(_, s)| !s.is_empty()).collect();
        // The next window goes on with the episodes still active (no new count for them)
        for (k, s) in &out {
            if s.active {
                self.window.insert(*k, Stats { active: true, ..Stats::default() });
            }
        }
        out
    }

    /// Everything since the daemon started, by kind
    pub fn since_start(&self) -> Vec<(u8, Stats)> {
        self.since_start.iter().map(|(k, s)| (*k, s.clone())).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::alerts::Level;

    fn temp(value: f64) -> Alert {
        Alert::Temperature { level: Level::Warning, value }
    }

    #[test]
    fn counts_episodes_durations_and_extremes() {
        let mut t = Tracker::default();
        let (t0, w0) = (Instant::now(), SystemTime::now());
        let at = |s: u64| (t0 + Duration::from_secs(s), w0 + Duration::from_secs(s));
        let r = |v: f64| Reading { temperature: Some(v), ..Reading::default() };
        let (now, wall) = at(0);
        assert_eq!(t.observe(&[temp(71.0)], &r(71.0), now, wall).started, vec![Alert::TEMPERATURE]);
        let (now, wall) = at(2);
        t.observe(&[temp(73.5)], &r(73.5), now, wall);
        let (now, wall) = at(4);
        assert_eq!(t.observe(&[], &r(60.0), now, wall).ended, vec![Alert::TEMPERATURE]);
        let (now, wall) = at(10);
        t.observe(&[temp(72.0)], &r(72.0), now, wall);
        let s = &t.since_start()[0].1;
        assert_eq!((s.count, s.total, s.extreme, s.active), (2, Duration::from_secs(2), Some(73.5), true));
        assert_eq!((s.first, s.last), (Some(w0), Some(w0 + Duration::from_secs(10))));

        // The window: the same, then a new one where the active episode carries over
        let w = t.take_window(at(10).0);
        assert_eq!(w.len(), 1);
        assert_eq!(w[0].1.count, 2);
        let (now, wall) = at(12);
        t.observe(&[temp(72.5)], &r(72.5), now, wall);
        let w = t.take_window(at(12).0);
        assert_eq!((w[0].1.count, w[0].1.total, w[0].1.active), (0, Duration::from_secs(2), true));
        // Nothing after: an empty window
        let (now, wall) = at(14);
        t.observe(&[], &r(60.0), now, wall);
        let (now, wall) = at(16);
        t.observe(&[], &r(60.0), now, wall);
        assert!(t.take_window(at(16).0).is_empty());
    }

    #[test]
    fn the_lowest_voltage_of_an_undervoltage() {
        let mut t = Tracker::default();
        let (t0, w0) = (Instant::now(), SystemTime::now());
        for (i, v) in [4.70, 4.58, 4.66].into_iter().enumerate() {
            let r = Reading { voltage: Some(v), voltage_kind: VoltageKind::Supply5V, ..Reading::default() };
            t.observe(&[Alert::Undervoltage], &r, t0 + Duration::from_secs(2 * i as u64), w0);
        }
        assert_eq!(t.since_start()[0].1.extreme, Some(4.58));
    }

    #[test]
    fn a_long_gap_is_not_counted() {
        let mut t = Tracker::default();
        let (t0, w0) = (Instant::now(), SystemTime::now());
        t.observe(&[Alert::Throttled], &Reading::default(), t0, w0);
        t.observe(&[Alert::Throttled], &Reading::default(), t0 + Duration::from_secs(3600), w0);
        assert_eq!(t.since_start()[0].1.total, Duration::ZERO);
    }
}
