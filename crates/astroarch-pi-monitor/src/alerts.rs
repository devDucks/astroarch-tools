//! Thresholds and alert levels (with hysteresis, and the hold of the firmware flags).
//! Pure logic, no I/O: everything here is unit tested.

use crate::sensors::{Board, Reading, VoltageKind};
use serde::{Deserialize, Serialize};
use std::time::{Duration, Instant};

/// A temperature alert ends once the value is this much under its threshold (degrees)
pub const TEMP_HYSTERESIS: f64 = 2.0;
/// A voltage alert ends once the value is this much over its threshold (volts)
pub const VOLT_HYSTERESIS: f64 = 0.05;
/// A fan that is asked to turn and reads 0 rpm for this many samples in a row is not
/// turning (it needs a moment to spin up). Only a fan that was seen turning since the
/// daemon started counts: a Raspberry Pi 5 has its fan device (`pwmfan`) and duty cycle
/// even with nothing on the fan connector, and a fan without a speed wire always reads 0
pub const FAN_STALL_SAMPLES: u32 = 5;
/// The firmware flags (under-voltage, throttling) blink: a supply that sags under load sets
/// and clears them every few seconds. They stay an alert this long after they were last seen,
/// so a blinking flag is one alert (one episode), not one per blink (`[monitor] flag_hold_secs`)
pub const FLAG_HOLD: Duration = Duration::from_secs(60);

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub enum Level {
    #[default]
    Ok = 0,
    Warning = 1,
    Critical = 2,
}

/// The defaults follow the Raspberry Pi firmware: it throttles from 80 °C, and flags
/// under-voltage when the 5 V input drops under about 4.63 V. A missing value in the
/// settings file gets this machine's default (see `for_board`)
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default = "Thresholds::for_this_board")]
pub struct Thresholds {
    /// °C
    pub temp_warn: f64,
    pub temp_crit: f64,
    /// V, on the 5 V input (Raspberry Pi 5): the alert is a *low* voltage
    pub volt_warn: f64,
    pub volt_crit: f64,
}

impl Default for Thresholds {
    fn default() -> Self {
        Self { temp_warn: 70.0, temp_crit: 80.0, volt_warn: 4.75, volt_crit: 4.63 }
    }
}

impl Thresholds {
    /// The defaults of a kind of machine. An x86 CPU runs hot under load (a Ryzen 7 8845HS
    /// mini PC: 87 °C during a compile) and throttles itself at 100 °C: the Raspberry Pi's
    /// 70/80 °C would warn all the time
    pub fn for_board(board: Board) -> Thresholds {
        match board {
            Board::Generic => Thresholds { temp_warn: 90.0, temp_crit: 98.0, ..Thresholds::default() },
            _ => Thresholds::default(),
        }
    }

    /// The defaults of this machine
    pub fn for_this_board() -> Thresholds {
        Thresholds::for_board(Board::this())
    }

    pub fn validate(&self) -> Result<(), String> {
        let all = [self.temp_warn, self.temp_crit, self.volt_warn, self.volt_crit];
        if all.iter().any(|v| !v.is_finite()) {
            return Err("thresholds must be numbers".into());
        }
        if !(30.0..=110.0).contains(&self.temp_warn) || !(30.0..=110.0).contains(&self.temp_crit) {
            return Err("temperature thresholds must be between 30 and 110 °C".into());
        }
        if self.temp_warn >= self.temp_crit {
            return Err("the temperature warning must be under the critical threshold".into());
        }
        if !(3.0..=5.5).contains(&self.volt_warn) || !(3.0..=5.5).contains(&self.volt_crit) {
            return Err("voltage thresholds must be between 3.0 and 5.5 V".into());
        }
        if self.volt_crit >= self.volt_warn {
            return Err("the voltage critical threshold must be under the warning one".into());
        }
        Ok(())
    }
}

/// One active alert
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Alert {
    Temperature { level: Level, value: f64 },
    Voltage { level: Level, value: f64 },
    /// The firmware reports an under-voltage right now
    Undervoltage,
    /// The firmware reports that the CPU is being throttled right now
    Throttled,
    /// The fan is asked to turn and does not: unplugged, blocked or dead
    FanStalled,
}

impl Alert {
    pub fn level(&self) -> Level {
        match self {
            Alert::Temperature { level, .. } | Alert::Voltage { level, .. } => *level,
            Alert::Undervoltage => Level::Critical,
            Alert::Throttled | Alert::FanStalled => Level::Warning,
        }
    }

    pub const TEMPERATURE: u8 = 0;
    pub const VOLTAGE: u8 = 1;
    pub const UNDERVOLTAGE: u8 = 2;
    pub const THROTTLED: u8 = 3;
    pub const FAN: u8 = 4;

    /// The kind of alert, whatever its level and value
    pub fn kind(&self) -> u8 {
        match self {
            Alert::Temperature { .. } => Alert::TEMPERATURE,
            Alert::Voltage { .. } => Alert::VOLTAGE,
            Alert::Undervoltage => Alert::UNDERVOLTAGE,
            Alert::Throttled => Alert::THROTTLED,
            Alert::FanStalled => Alert::FAN,
        }
    }

    /// The name of a kind in the status JSON
    pub fn kind_id(kind: u8) -> &'static str {
        match kind {
            Alert::TEMPERATURE => "temperature",
            Alert::VOLTAGE => "voltage",
            Alert::UNDERVOLTAGE => "undervoltage",
            Alert::THROTTLED => "throttled",
            _ => "fan",
        }
    }

    /// What identifies an alert for "did it change?": its kind and its level (the value
    /// changes at every sample)
    pub fn key(&self) -> (u8, Level) {
        (self.kind(), self.level())
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Evaluation {
    pub level: Level,
    pub alerts: Vec<Alert>,
    /// A fan was seen turning (rpm > 0) since the start: there is one to show and to watch
    pub fan_present: bool,
}

/// Turns readings into alerts; remembers the previous levels for the hysteresis, so a
/// value hovering around a threshold does not make the alert flap, and when the firmware
/// flags were last seen, so a blinking flag does not either
#[derive(Debug)]
pub struct Evaluator {
    temp: Level,
    volt: Level,
    /// Samples in a row where the fan was asked to turn and did not
    stalled: u32,
    /// The fan was seen turning since the start (see FAN_STALL_SAMPLES)
    fan_turned: bool,
    /// When the firmware flags were last seen set
    undervoltage_seen: Option<Instant>,
    throttled_seen: Option<Instant>,
    /// How long a firmware flag stays an alert after it was last seen
    hold: Duration,
}

impl Default for Evaluator {
    fn default() -> Self {
        Self { temp: Level::Ok, volt: Level::Ok, stalled: 0, fan_turned: false, undervoltage_seen: None, throttled_seen: None, hold: FLAG_HOLD }
    }
}

/// A firmware flag, held: set now, or seen less than `hold` ago
fn held(seen: &mut Option<Instant>, set_now: bool, now: Instant, hold: Duration) -> bool {
    if set_now {
        *seen = Some(now);
        return true;
    }
    if seen.is_some_and(|t| now.saturating_duration_since(t) >= hold) {
        *seen = None;
    }
    seen.is_some()
}

/// A value where high is bad (temperature)
fn high_is_bad(prev: Level, v: f64, warn: f64, crit: f64, hysteresis: f64) -> Level {
    let now = if v >= crit {
        Level::Critical
    } else if v >= warn {
        Level::Warning
    } else {
        Level::Ok
    };
    let held = if prev == Level::Critical && v >= crit - hysteresis {
        Level::Critical
    } else if prev >= Level::Warning && v >= warn - hysteresis {
        Level::Warning
    } else {
        Level::Ok
    };
    now.max(held)
}

/// A value where low is bad (supply voltage)
fn low_is_bad(prev: Level, v: f64, warn: f64, crit: f64, hysteresis: f64) -> Level {
    let now = if v <= crit {
        Level::Critical
    } else if v <= warn {
        Level::Warning
    } else {
        Level::Ok
    };
    let held = if prev == Level::Critical && v <= crit + hysteresis {
        Level::Critical
    } else if prev >= Level::Warning && v <= warn + hysteresis {
        Level::Warning
    } else {
        Level::Ok
    };
    now.max(held)
}

impl Evaluator {
    /// How long a firmware flag stays an alert after it was last seen (0: only while set)
    pub fn set_hold(&mut self, hold: Duration) {
        self.hold = hold;
    }

    pub fn evaluate(&mut self, r: &Reading, t: &Thresholds) -> Evaluation {
        self.evaluate_at(r, t, Instant::now())
    }

    pub fn evaluate_at(&mut self, r: &Reading, t: &Thresholds, now: Instant) -> Evaluation {
        let mut alerts = Vec::new();

        match r.temperature {
            Some(v) => {
                self.temp = high_is_bad(self.temp, v, t.temp_warn, t.temp_crit, TEMP_HYSTERESIS);
                if self.temp > Level::Ok {
                    alerts.push(Alert::Temperature { level: self.temp, value: v });
                }
            }
            None => self.temp = Level::Ok,
        }

        // The thresholds are for the 5 V input; the core voltage of a Pi 4 is not comparable
        match (r.voltage, r.voltage_kind) {
            (Some(v), VoltageKind::Supply5V) => {
                self.volt = low_is_bad(self.volt, v, t.volt_warn, t.volt_crit, VOLT_HYSTERESIS);
                if self.volt > Level::Ok {
                    alerts.push(Alert::Voltage { level: self.volt, value: v });
                }
            }
            _ => self.volt = Level::Ok,
        }

        if r.fan_rpm.is_some_and(|rpm| rpm > 0) {
            self.fan_turned = true;
        }
        if self.fan_turned && r.fan_percent.is_some_and(|p| p > 0) && r.fan_rpm == Some(0) {
            self.stalled = self.stalled.saturating_add(1);
        } else {
            self.stalled = 0;
        }
        if self.stalled >= FAN_STALL_SAMPLES {
            alerts.push(Alert::FanStalled);
        }

        if held(&mut self.undervoltage_seen, r.undervoltage_now, now, self.hold) {
            alerts.push(Alert::Undervoltage);
        }
        if held(&mut self.throttled_seen, r.throttled_now, now, self.hold) {
            alerts.push(Alert::Throttled);
        }

        let level = alerts.iter().map(Alert::level).max().unwrap_or(Level::Ok);
        Evaluation { level, alerts, fan_present: self.fan_turned }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reading(temp: f64, volt: f64) -> Reading {
        Reading {
            temperature: Some(temp),
            voltage: Some(volt),
            voltage_kind: VoltageKind::Supply5V,
            ..Reading::default()
        }
    }

    #[test]
    fn default_thresholds_are_valid() {
        assert!(Thresholds::default().validate().is_ok());
    }

    #[test]
    fn a_pc_gets_higher_temperature_defaults() {
        assert_eq!(Thresholds::for_board(Board::Pi5), Thresholds::default());
        assert_eq!(Thresholds::for_board(Board::Pi4), Thresholds::default());
        let pc = Thresholds::for_board(Board::Generic);
        assert_eq!((pc.temp_warn, pc.temp_crit), (90.0, 98.0));
        assert!(pc.validate().is_ok());
    }

    #[test]
    fn rejects_inverted_or_absurd_thresholds() {
        let t = Thresholds { temp_warn: 80.0, temp_crit: 70.0, ..Thresholds::default() };
        assert!(t.validate().is_err());
        let t = Thresholds { volt_warn: 4.6, volt_crit: 4.7, ..Thresholds::default() };
        assert!(t.validate().is_err());
        let t = Thresholds { temp_crit: 200.0, ..Thresholds::default() };
        assert!(t.validate().is_err());
        let t = Thresholds { volt_crit: f64::NAN, ..Thresholds::default() };
        assert!(t.validate().is_err());
    }

    #[test]
    fn levels_follow_the_thresholds() {
        let t = Thresholds::default();
        let mut e = Evaluator::default();
        assert_eq!(e.evaluate(&reading(50.0, 5.1), &t).level, Level::Ok);
        assert_eq!(e.evaluate(&reading(72.0, 5.1), &t).level, Level::Warning);
        assert_eq!(e.evaluate(&reading(81.0, 5.1), &t).level, Level::Critical);
        let mut e = Evaluator::default();
        assert_eq!(e.evaluate(&reading(50.0, 4.70), &t).level, Level::Warning);
        assert_eq!(e.evaluate(&reading(50.0, 4.60), &t).level, Level::Critical);
    }

    #[test]
    fn temperature_hysteresis_prevents_flapping() {
        let t = Thresholds::default();
        let mut e = Evaluator::default();
        assert_eq!(e.evaluate(&reading(80.5, 5.1), &t).level, Level::Critical);
        // Just under 80 °C: still critical (within the 2 °C hysteresis)
        assert_eq!(e.evaluate(&reading(79.0, 5.1), &t).level, Level::Critical);
        // Under 78 °C: drops to the warning level
        assert_eq!(e.evaluate(&reading(77.0, 5.1), &t).level, Level::Warning);
        // Just under 70 °C: still a warning
        assert_eq!(e.evaluate(&reading(69.0, 5.1), &t).level, Level::Warning);
        assert_eq!(e.evaluate(&reading(67.0, 5.1), &t).level, Level::Ok);
    }

    #[test]
    fn voltage_hysteresis_prevents_flapping() {
        let t = Thresholds::default();
        let mut e = Evaluator::default();
        assert_eq!(e.evaluate(&reading(50.0, 4.60), &t).level, Level::Critical);
        assert_eq!(e.evaluate(&reading(50.0, 4.66), &t).level, Level::Critical);
        assert_eq!(e.evaluate(&reading(50.0, 4.72), &t).level, Level::Warning);
        assert_eq!(e.evaluate(&reading(50.0, 4.78), &t).level, Level::Warning);
        assert_eq!(e.evaluate(&reading(50.0, 4.85), &t).level, Level::Ok);
    }

    #[test]
    fn core_voltage_is_never_compared_to_the_supply_thresholds() {
        let t = Thresholds::default();
        let mut e = Evaluator::default();
        let r = Reading {
            temperature: Some(40.0),
            voltage: Some(0.86),
            voltage_kind: VoltageKind::Core,
            ..Reading::default()
        };
        assert_eq!(e.evaluate(&r, &t).level, Level::Ok);
    }

    #[test]
    fn firmware_flags_raise_alerts() {
        let t = Thresholds::default();
        let mut e = Evaluator::default();
        let r = Reading { undervoltage_now: true, throttled_now: true, ..Reading::default() };
        let ev = e.evaluate(&r, &t);
        assert_eq!(ev.level, Level::Critical);
        assert!(ev.alerts.contains(&Alert::Undervoltage));
        assert!(ev.alerts.contains(&Alert::Throttled));
        // "since boot" is history, not an alert
        let r = Reading { undervoltage_past: true, ..Reading::default() };
        assert_eq!(Evaluator::default().evaluate(&r, &t).level, Level::Ok);
    }

    fn flag(undervoltage: bool) -> Reading {
        Reading { temperature: Some(50.0), undervoltage_now: undervoltage, ..Reading::default() }
    }

    #[test]
    fn a_firmware_flag_is_held_after_it_was_last_seen() {
        let t = Thresholds::default();
        let mut e = Evaluator::default();
        let t0 = Instant::now();
        let at = |s: u64| t0 + Duration::from_secs(s);
        assert_eq!(e.evaluate_at(&flag(true), &t, at(0)).level, Level::Critical);
        // Cleared, but seen less than FLAG_HOLD ago: still an alert
        assert_eq!(e.evaluate_at(&flag(false), &t, at(2)).alerts, vec![Alert::Undervoltage]);
        assert_eq!(e.evaluate_at(&flag(false), &t, at(59)).level, Level::Critical);
        // FLAG_HOLD after the last time it was seen: back to normal
        assert_eq!(e.evaluate_at(&flag(false), &t, at(60)).level, Level::Ok);
        // Hold switched off: only while it is set
        e.set_hold(Duration::ZERO);
        assert_eq!(e.evaluate_at(&flag(true), &t, at(70)).level, Level::Critical);
        assert_eq!(e.evaluate_at(&flag(false), &t, at(72)).level, Level::Ok);
    }

    fn fan(rpm: u32, percent: u32) -> Reading {
        Reading { fan_rpm: Some(rpm), fan_percent: Some(percent), ..Reading::default() }
    }

    #[test]
    fn a_fan_that_does_not_turn_raises_an_alert_after_a_few_samples() {
        let t = Thresholds::default();
        let mut e = Evaluator::default();
        // It turned once: a fan is connected
        assert!(e.evaluate(&fan(2400, 60), &t).fan_present);
        for _ in 0..FAN_STALL_SAMPLES - 1 {
            assert_eq!(e.evaluate(&fan(0, 60), &t).level, Level::Ok);
        }
        let ev = e.evaluate(&fan(0, 60), &t);
        assert_eq!(ev.alerts, vec![Alert::FanStalled]);
        assert_eq!(ev.level, Level::Warning);
        // It turns again: the alert goes away
        assert_eq!(e.evaluate(&fan(2400, 60), &t).level, Level::Ok);
    }

    #[test]
    fn a_fan_that_is_not_asked_to_turn_is_fine() {
        let t = Thresholds::default();
        let mut e = Evaluator::default();
        for _ in 0..FAN_STALL_SAMPLES * 2 {
            assert_eq!(e.evaluate(&fan(0, 0), &t).level, Level::Ok);
        }
        // No fan at all (Pi 4)
        for _ in 0..FAN_STALL_SAMPLES * 2 {
            assert_eq!(e.evaluate(&Reading::default(), &t).level, Level::Ok);
        }
    }

    #[test]
    fn a_pi5_without_a_fan_never_raises_the_fan_alert() {
        // pwmfan is there, the system asks 29 % from 50 °C, and nothing turns
        let t = Thresholds::default();
        let mut e = Evaluator::default();
        for _ in 0..FAN_STALL_SAMPLES * 10 {
            let ev = e.evaluate(&fan(0, 29), &t);
            assert_eq!(ev.level, Level::Ok);
            assert!(!ev.fan_present);
        }
    }

    #[test]
    fn a_stall_interrupted_by_a_turn_starts_over() {
        let t = Thresholds::default();
        let mut e = Evaluator::default();
        for _ in 0..FAN_STALL_SAMPLES - 1 {
            e.evaluate(&fan(0, 60), &t);
        }
        e.evaluate(&fan(2400, 60), &t);
        for _ in 0..FAN_STALL_SAMPLES - 1 {
            assert_eq!(e.evaluate(&fan(0, 60), &t).level, Level::Ok);
        }
    }

    #[test]
    fn missing_sensors_make_no_alert() {
        let mut e = Evaluator::default();
        assert_eq!(e.evaluate(&Reading::default(), &Thresholds::default()), Evaluation::default());
    }
}
