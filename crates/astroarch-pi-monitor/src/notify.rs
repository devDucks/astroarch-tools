//! When a notification is sent. Cumulative, so a night with a weak power supply is not a
//! night of popups:
//!
//! - the first time a kind of alert appears: a notification at once;
//! - worse than what was notified (warning -> critical): a notification at once;
//! - the same kind again: no notification; it is counted (see `history`), and the summary
//!   notification, once per `summary_minutes` (60), says what happened in that time, only
//!   if something did;
//! - a kind that did not happen during a whole summary window is forgotten: if it comes
//!   back, it is notified at once again;
//! - back to normal: a notification only after a critical one (it stays on screen until
//!   closed), else the alert notification is just closed.
//!
//! Pure logic, the clocks are passed in; the daemon sends what `Notifier::step` returns.

use crate::alerts::{Alert, Level};
use crate::history::{Stats, Tracker};
use crate::sensors::Reading;
use std::collections::HashMap;
use std::time::{Duration, Instant, SystemTime};

/// After a failed notification (no notification server yet), try again after this delay
const NOTIFY_RETRY: Duration = Duration::from_secs(30);

/// What the daemon sends
#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    /// The alert notification, with the active alerts (it replaces the previous one)
    Alert(Level),
    /// Everything is back to normal after a critical alert
    Recovered,
    /// Everything is back to normal: close the alert notification
    Close,
    /// What happened during the summary window, by kind
    Summary(Vec<(u8, Stats)>),
}

#[derive(Debug, Default)]
struct Policy {
    /// The highest level notified for each kind, until a summary window without it
    notified: HashMap<u8, Level>,
    /// The level of the alert notification on screen (Ok: none)
    shown: Level,
    retry_at: Option<Instant>,
}

#[derive(Debug, Default)]
pub struct Notifier {
    pub tracker: Tracker,
    policy: Policy,
    /// None: no summary
    summary_every: Option<Duration>,
}

impl Notifier {
    pub fn new(summary_every: Option<Duration>) -> Self {
        Notifier { summary_every, ..Notifier::default() }
    }

    pub fn set_summary_every(&mut self, every: Option<Duration>) {
        self.summary_every = every;
    }

    /// One sample. With `enabled` false nothing is sent, but everything is still counted
    pub fn step(&mut self, alerts: &[Alert], r: &Reading, now: Instant, wall: SystemTime, enabled: bool) -> Vec<Action> {
        let mut actions = Vec::new();
        // The summary window ends before this sample, which belongs to the next one
        if let Some(every) = self.summary_every {
            if self.tracker.window_age(now) >= every {
                let window = self.tracker.take_window(now);
                let happened: Vec<u8> = window.iter().map(|(k, _)| *k).collect();
                // A kind that did not happen in the whole window is news again
                self.policy.notified.retain(|k, _| happened.contains(k));
                if enabled && !window.is_empty() {
                    actions.push(Action::Summary(window));
                }
            }
        }
        self.tracker.observe(alerts, r, now, wall);
        let p = &mut self.policy;

        if alerts.is_empty() {
            p.retry_at = None;
            match std::mem::take(&mut p.shown) {
                Level::Critical if enabled => actions.push(Action::Recovered),
                Level::Ok => {}
                _ => actions.push(Action::Close),
            }
        } else if enabled && p.retry_at.is_none_or(|t| now >= t) {
            let news = alerts.iter().any(|a| p.notified.get(&a.kind()).is_none_or(|n| a.level() > *n));
            if news {
                actions.push(Action::Alert(alerts.iter().map(Alert::level).max().unwrap_or(Level::Ok)));
            }
        }

        actions
    }

    /// The alert notification was delivered, with these alerts
    pub fn alert_sent(&mut self, alerts: &[Alert]) {
        let p = &mut self.policy;
        for a in alerts {
            let n = p.notified.entry(a.kind()).or_insert(a.level());
            *n = (*n).max(a.level());
        }
        p.shown = alerts.iter().map(Alert::level).max().unwrap_or(Level::Ok);
        p.retry_at = None;
    }

    /// The alert notification could not be delivered: try again later, not at every sample
    pub fn alert_failed(&mut self, now: Instant) {
        self.policy.retry_at = Some(now + NOTIFY_RETRY);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::alerts::{Evaluator, Thresholds};

    const HOUR: Duration = Duration::from_secs(3600);

    /// What a simulation sent: the alert notifications (their level), the recoveries, the
    /// summaries (their contents)
    #[derive(Debug, Default)]
    struct Sent {
        alerts: Vec<Level>,
        recovered: u32,
        summaries: Vec<Vec<(u8, Stats)>>,
    }

    /// Runs the readings through the evaluator and the notifier as the daemon does, one sample
    /// every 2 s; `reading(i)` is sample i. Every notification is delivered
    fn simulate(n: &mut Notifier, e: &mut Evaluator, samples: u64, reading: impl Fn(u64) -> Reading) -> Sent {
        let (t, t0, w0) = (Thresholds::default(), Instant::now(), SystemTime::now());
        let mut sent = Sent::default();
        for i in 0..samples {
            let (now, wall) = (t0 + Duration::from_secs(2 * i), w0 + Duration::from_secs(2 * i));
            let r = reading(i);
            let ev = e.evaluate_at(&r, &t, now);
            for action in n.step(&ev.alerts, &r, now, wall, true) {
                match action {
                    Action::Alert(level) => {
                        n.alert_sent(&ev.alerts);
                        sent.alerts.push(level);
                    }
                    Action::Recovered => sent.recovered += 1,
                    Action::Close => {}
                    Action::Summary(s) => sent.summaries.push(s),
                }
            }
        }
        sent
    }

    fn undervoltage(on: bool) -> Reading {
        Reading { temperature: Some(50.0), undervoltage_now: on, ..Reading::default() }
    }

    fn temperature(v: f64) -> Reading {
        Reading { temperature: Some(v), ..Reading::default() }
    }

    /// Samples in `d`
    fn samples(d: Duration) -> u64 {
        d.as_secs() / 2
    }

    #[test]
    fn under_voltage_drops_for_two_hours_give_one_notification_and_one_summary_an_hour() {
        // One drop every 5 minutes (each one outlives the 60 s hold: 24 episodes in 2 h)
        let mut n = Notifier::new(Some(HOUR));
        let sent = simulate(&mut n, &mut Evaluator::default(), samples(2 * HOUR) + 1, |i| undervoltage(i % 150 == 0));
        assert_eq!(sent.alerts, vec![Level::Critical], "only the first drop is a notification");
        assert_eq!(sent.recovered, 1, "back to normal once, after the critical notification");
        assert_eq!(sent.summaries.len(), 2);
        for summary in &sent.summaries {
            assert_eq!(summary.len(), 1);
            let (kind, s) = &summary[0];
            assert_eq!(*kind, Alert::UNDERVOLTAGE);
            assert_eq!(s.count, 12);
            // Each drop is held 60 s (58 s between the first and the last sample of it)
            assert!(s.total >= Duration::from_secs(11 * 60) && s.total <= Duration::from_secs(12 * 60), "{:?}", s.total);
        }
        let since_start = &n.tracker.since_start()[0].1;
        assert_eq!(since_start.count, 25);
    }

    #[test]
    fn a_fast_blinking_flag_is_one_long_episode() {
        // Set at every other sample for 2 h: with the hold it never goes away
        let mut n = Notifier::new(Some(HOUR));
        let sent = simulate(&mut n, &mut Evaluator::default(), samples(2 * HOUR) + 1, |i| undervoltage(i % 2 == 0));
        assert_eq!(sent.alerts, vec![Level::Critical]);
        assert_eq!(sent.recovered, 0);
        assert_eq!(sent.summaries.len(), 2);
        let (first, second) = (&sent.summaries[0][0].1, &sent.summaries[1][0].1);
        assert_eq!((first.count, first.active), (1, true));
        // Still on in the second hour: no new episode, an hour of it
        assert_eq!((second.count, second.active), (0, true));
        assert!(second.total >= HOUR - Duration::from_secs(4));
    }

    #[test]
    fn worse_than_notified_is_notified_at_once() {
        let mut n = Notifier::new(Some(HOUR));
        // 72 °C (warning), 81 °C (critical) a minute later, then 75 °C, then 81 °C again
        let sent = simulate(&mut n, &mut Evaluator::default(), samples(Duration::from_secs(240)), |i| match i {
            0..30 => temperature(72.0),
            30..60 => temperature(81.0),
            60..90 => temperature(75.0),
            _ => temperature(81.0),
        });
        assert_eq!(sent.alerts, vec![Level::Warning, Level::Critical]);
        assert!(sent.summaries.is_empty());
    }

    #[test]
    fn a_clean_hour_sends_no_summary_and_a_kind_absent_for_an_hour_is_news_again() {
        let mut n = Notifier::new(Some(HOUR));
        // Hot during the first 10 minutes, then fine for 2 hours, then hot again
        let hot = |i: u64| i < samples(Duration::from_secs(600)) || i > samples(3 * HOUR);
        let sent = simulate(&mut n, &mut Evaluator::default(), samples(3 * HOUR + Duration::from_secs(60)), |i| {
            temperature(if hot(i) { 72.0 } else { 50.0 })
        });
        // The first hour has the episode, the second and third are clean: one summary
        assert_eq!(sent.summaries.len(), 1);
        assert_eq!(sent.summaries[0][0].1.extreme, Some(72.0));
        // Back after a whole window without it: notified at once
        assert_eq!(sent.alerts, vec![Level::Warning, Level::Warning]);
        // A warning goes back to normal without a notification
        assert_eq!(sent.recovered, 0);
    }

    #[test]
    fn nothing_at_all_sends_nothing() {
        let mut n = Notifier::new(Some(HOUR));
        let sent = simulate(&mut n, &mut Evaluator::default(), samples(3 * HOUR), |_| temperature(50.0));
        assert!(sent.alerts.is_empty() && sent.summaries.is_empty() && sent.recovered == 0);
    }

    #[test]
    fn several_kinds_in_one_summary() {
        let mut n = Notifier::new(Some(HOUR));
        let sent = simulate(&mut n, &mut Evaluator::default(), samples(HOUR) + 1, |i| Reading {
            temperature: Some(if (100..200).contains(&i) { 72.0 } else { 50.0 }),
            undervoltage_now: i % 300 == 0,
            throttled_now: i == 1000,
            ..Reading::default()
        });
        let kinds: Vec<u8> = sent.summaries[0].iter().map(|(k, _)| *k).collect();
        assert_eq!(kinds, vec![Alert::TEMPERATURE, Alert::UNDERVOLTAGE, Alert::THROTTLED]);
    }

    #[test]
    fn disabled_notifications_still_count() {
        let mut n = Notifier::new(Some(HOUR));
        let (t, t0, w0) = (Thresholds::default(), Instant::now(), SystemTime::now());
        let mut e = Evaluator::default();
        for i in 0..samples(2 * HOUR) {
            let now = t0 + Duration::from_secs(2 * i);
            let r = undervoltage(i % 150 == 0);
            let ev = e.evaluate_at(&r, &t, now);
            let actions = n.step(&ev.alerts, &r, now, w0, false);
            assert!(actions.iter().all(|a| *a == Action::Close), "{actions:?}");
        }
        assert_eq!(n.tracker.since_start()[0].1.count, 24);
    }

    #[test]
    fn a_failed_notification_is_retried_later_not_at_every_sample() {
        let mut n = Notifier::new(None);
        let (t0, w0) = (Instant::now(), SystemTime::now());
        let alerts = [Alert::Undervoltage];
        let r = Reading::default();
        assert_eq!(n.step(&alerts, &r, t0, w0, true), vec![Action::Alert(Level::Critical)]);
        n.alert_failed(t0);
        assert!(n.step(&alerts, &r, t0 + Duration::from_secs(2), w0, true).is_empty());
        assert_eq!(n.step(&alerts, &r, t0 + Duration::from_secs(31), w0, true), vec![Action::Alert(Level::Critical)]);
        n.alert_sent(&alerts);
        assert!(n.step(&alerts, &r, t0 + Duration::from_secs(33), w0, true).is_empty());
    }
}
