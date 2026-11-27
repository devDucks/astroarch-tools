//! The texts of the alerts and notifications, in the languages of AstroArch.
//! The daemon has no Qt, so they are a small table here; the language is the session's
//! (`LC_ALL`, `LC_MESSAGES`, `LANGUAGE`, `LANG`, then `/etc/locale.conf`).

use crate::alerts::{Alert, Level};
use crate::history::Stats;
use crate::sensors::Board;
use std::time::Duration;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lang {
    En,
    Fr,
    De,
    It,
    Es,
}

impl Lang {
    /// "fr_FR.UTF-8", "fr", "fr:en" -> Fr; anything unknown -> En
    pub fn from_tag(tag: &str) -> Lang {
        match tag.trim().to_ascii_lowercase().get(..2) {
            Some("fr") => Lang::Fr,
            Some("de") => Lang::De,
            Some("it") => Lang::It,
            Some("es") => Lang::Es,
            _ => Lang::En,
        }
    }

    pub fn detect() -> Lang {
        for var in ["LC_ALL", "LC_MESSAGES", "LANGUAGE", "LANG"] {
            if let Ok(v) = std::env::var(var) {
                if !v.is_empty() && v != "C" && v != "POSIX" {
                    return Lang::from_tag(&v);
                }
            }
        }
        // A systemd user service does not always get the session's locale
        if let Ok(conf) = std::fs::read_to_string("/etc/locale.conf") {
            for line in conf.lines() {
                if let Some(v) = line.trim().strip_prefix("LANG=") {
                    return Lang::from_tag(v.trim_matches('"'));
                }
            }
        }
        Lang::En
    }
}

pub fn alert_text(lang: Lang, alert: &Alert) -> String {
    use Lang::*;
    match *alert {
        Alert::Temperature { level, value } => {
            let critical = level == Level::Critical;
            let v = format!("{value:.1}");
            match (lang, critical) {
                (En, false) => format!("CPU temperature high: {v} °C"),
                (En, true) => format!("CPU temperature critical: {v} °C"),
                (Fr, false) => format!("Température du processeur élevée : {v} °C"),
                (Fr, true) => format!("Température du processeur critique : {v} °C"),
                (De, false) => format!("CPU-Temperatur hoch: {v} °C"),
                (De, true) => format!("CPU-Temperatur kritisch: {v} °C"),
                (It, false) => format!("Temperatura della CPU alta: {v} °C"),
                (It, true) => format!("Temperatura della CPU critica: {v} °C"),
                (Es, false) => format!("Temperatura de la CPU alta: {v} °C"),
                (Es, true) => format!("Temperatura de la CPU crítica: {v} °C"),
            }
        }
        Alert::Voltage { level, value } => {
            let critical = level == Level::Critical;
            let v = format!("{value:.2}");
            match (lang, critical) {
                (En, false) => format!("Supply voltage low: {v} V"),
                (En, true) => format!("Supply voltage critical: {v} V"),
                (Fr, false) => format!("Tension d'alimentation basse : {v} V"),
                (Fr, true) => format!("Tension d'alimentation critique : {v} V"),
                (De, false) => format!("Versorgungsspannung niedrig: {v} V"),
                (De, true) => format!("Versorgungsspannung kritisch: {v} V"),
                (It, false) => format!("Tensione di alimentazione bassa: {v} V"),
                (It, true) => format!("Tensione di alimentazione critica: {v} V"),
                (Es, false) => format!("Tensión de alimentación baja: {v} V"),
                (Es, true) => format!("Tensión de alimentación crítica: {v} V"),
            }
        }
        Alert::Undervoltage => match lang {
            En => "Under-voltage detected: check the power supply",
            Fr => "Sous-tension détectée : vérifiez l'alimentation",
            De => "Unterspannung erkannt: Netzteil prüfen",
            It => "Sottotensione rilevata: controlla l'alimentatore",
            Es => "Subtensión detectada: revisa la fuente de alimentación",
        }
        .to_string(),
        Alert::FanStalled => match lang {
            En => "The fan is not turning: check the fan cable",
            Fr => "Le ventilateur ne tourne pas : vérifiez son câble",
            De => "Der Lüfter dreht sich nicht: Lüfterkabel prüfen",
            It => "La ventola non gira: controlla il cavo della ventola",
            Es => "El ventilador no gira: revisa el cable del ventilador",
        }
        .to_string(),
        Alert::Throttled => match lang {
            En => "The CPU is being throttled",
            Fr => "Le processeur est bridé (throttling)",
            De => "Die CPU wird gedrosselt",
            It => "La CPU è in throttling",
            Es => "La CPU está limitada (throttling)",
        }
        .to_string(),
    }
}

/// The notification's title: "Raspberry Pi: warning", or "AstroArch: warning" on another
/// computer
pub fn title(lang: Lang, level: Level, board: Board) -> String {
    use Lang::*;
    let what = match (lang, level == Level::Critical) {
        (En, false) => "warning",
        (En, true) => "critical alert",
        (Fr, false) => "attention",
        (Fr, true) => "alerte critique",
        (De, false) => "Warnung",
        (De, true) => "Kritischer Alarm",
        (It, false) => "attenzione",
        (It, true) => "allarme critico",
        (Es, false) => "aviso",
        (Es, true) => "alerta crítica",
    };
    format!("{}{}{what}", who(board), colon(lang))
}

fn who(board: Board) -> &'static str {
    if board.is_pi() { "Raspberry Pi" } else { "AstroArch" }
}

fn colon(lang: Lang) -> &'static str {
    // French puts a space before the colon
    if lang == Lang::Fr { " : " } else { ": " }
}

/// A kind of alert, at the start of a line of the summary
fn kind_name(lang: Lang, kind: u8) -> &'static str {
    use Lang::*;
    match (kind, lang) {
        (Alert::TEMPERATURE, En) => "CPU temperature high",
        (Alert::TEMPERATURE, Fr) => "Température du processeur élevée",
        (Alert::TEMPERATURE, De) => "Hohe CPU-Temperatur",
        (Alert::TEMPERATURE, It) => "Temperatura della CPU alta",
        (Alert::TEMPERATURE, Es) => "Temperatura de la CPU alta",
        (Alert::VOLTAGE, En) => "Low supply voltage",
        (Alert::VOLTAGE, Fr) => "Tension d'alimentation basse",
        (Alert::VOLTAGE, De) => "Niedrige Versorgungsspannung",
        (Alert::VOLTAGE, It) => "Tensione di alimentazione bassa",
        (Alert::VOLTAGE, Es) => "Tensión de alimentación baja",
        (Alert::UNDERVOLTAGE, En) => "Under-voltage",
        (Alert::UNDERVOLTAGE, Fr) => "Sous-tension",
        (Alert::UNDERVOLTAGE, De) => "Unterspannung",
        (Alert::UNDERVOLTAGE, It) => "Sottotensione",
        (Alert::UNDERVOLTAGE, Es) => "Subtensión",
        (Alert::THROTTLED, En) => "CPU throttling",
        (Alert::THROTTLED, Fr) => "Bridage du processeur",
        (Alert::THROTTLED, De) => "CPU-Drosselung",
        (Alert::THROTTLED, It) => "Throttling della CPU",
        (Alert::THROTTLED, Es) => "Limitación de la CPU",
        (_, En) => "Fan not turning",
        (_, Fr) => "Ventilateur arrêté",
        (_, De) => "Lüfter steht",
        (_, It) => "Ventola ferma",
        (_, Es) => "Ventilador parado",
    }
}

/// "45 s", "12 min", "2 h 5 min"
pub fn duration(d: Duration) -> String {
    let s = d.as_secs();
    if s < 60 {
        format!("{s} s")
    } else if s < 2 * 3600 {
        format!("{} min", (s + 30) / 60)
    } else {
        format!("{} h {} min", s / 3600, (s % 3600) / 60)
    }
}

fn times(lang: Lang, n: u32) -> String {
    use Lang::*;
    match (lang, n) {
        (En, 1) => "once".into(),
        (En, 2) => "twice".into(),
        (En, n) => format!("{n} times"),
        (Fr, n) => format!("{n} fois"),
        (De, n) => format!("{n}-mal"),
        (It, 1) => "1 volta".into(),
        (It, n) => format!("{n} volte"),
        (Es, 1) => "1 vez".into(),
        (Es, n) => format!("{n} veces"),
    }
}

/// One kind of alert, over a time (the summary window, or since the start): "Under-voltage:
/// 8 times (lowest 4.62 V, 3 min in total, back to normal)"
pub fn episodes(lang: Lang, kind: u8, s: &Stats) -> String {
    use Lang::*;
    let mut details = Vec::new();
    if let Some(v) = s.extreme {
        details.push(if kind == Alert::TEMPERATURE {
            let v = format!("{v:.1} °C");
            match lang {
                En => format!("highest {v}"),
                Fr => format!("au plus haut {v}"),
                De => format!("Höchstwert {v}"),
                It => format!("massimo {v}"),
                Es => format!("máximo {v}"),
            }
        } else {
            let v = format!("{v:.2} V");
            match lang {
                En => format!("lowest {v}"),
                Fr => format!("au plus bas {v}"),
                De => format!("Tiefstwert {v}"),
                It => format!("minimo {v}"),
                Es => format!("mínimo {v}"),
            }
        });
    }
    if !s.total.is_zero() {
        let d = duration(s.total);
        details.push(match lang {
            En => format!("{d} in total"),
            Fr => format!("{d} au total"),
            De => format!("insgesamt {d}"),
            It => format!("{d} in tutto"),
            Es => format!("{d} en total"),
        });
    }
    details.push(
        match (lang, s.active) {
            (En, true) => "still on",
            (En, false) => "back to normal",
            (Fr, true) => "toujours en cours",
            (Fr, false) => "revenu à la normale",
            (De, true) => "hält an",
            (De, false) => "wieder normal",
            (It, true) => "ancora in corso",
            (It, false) => "tornato normale",
            (Es, true) => "aún en curso",
            (Es, false) => "de nuevo normal",
        }
        .to_string(),
    );
    let name = kind_name(lang, kind);
    let head = if s.count > 0 { format!("{name}{}{}", colon(lang), times(lang, s.count)) } else { name.to_string() };
    format!("{head} ({})", details.join(", "))
}

/// The summary's title: "Raspberry Pi: last hour"
pub fn summary_title(lang: Lang, minutes: u64, board: Board) -> String {
    use Lang::*;
    let what = match (lang, minutes) {
        (En, 60) => "last hour".to_string(),
        (Fr, 60) => "dernière heure".to_string(),
        (De, 60) => "letzte Stunde".to_string(),
        (It, 60) => "ultima ora".to_string(),
        (Es, 60) => "última hora".to_string(),
        (En, m) => format!("last {m} minutes"),
        (Fr, m) => format!("{m} dernières minutes"),
        (De, m) => format!("letzte {m} Minuten"),
        (It, m) => format!("ultimi {m} minuti"),
        (Es, m) => format!("últimos {m} minutos"),
    };
    format!("{}{}{what}", who(board), colon(lang))
}

/// After a critical alert, everything is normal again
pub fn recovered_title(lang: Lang, board: Board) -> String {
    use Lang::*;
    let what = match lang {
        En => "back to normal",
        Fr => "retour à la normale",
        De => "wieder normal",
        It => "tutto normale",
        Es => "todo normal",
    };
    format!("{}{}{what}", who(board), colon(lang))
}

pub fn recovered_body(lang: Lang) -> &'static str {
    use Lang::*;
    match lang {
        En => "All values are back to normal",
        Fr => "Toutes les valeurs sont revenues à la normale",
        De => "Alle Werte sind wieder normal",
        It => "Tutti i valori sono tornati normali",
        Es => "Todos los valores han vuelto a la normalidad",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_the_language_from_a_locale_tag() {
        assert_eq!(Lang::from_tag("fr_FR.UTF-8"), Lang::Fr);
        assert_eq!(Lang::from_tag("de"), Lang::De);
        assert_eq!(Lang::from_tag("it_IT"), Lang::It);
        assert_eq!(Lang::from_tag("es_ES.UTF-8"), Lang::Es);
        assert_eq!(Lang::from_tag("fr:en"), Lang::Fr);
        assert_eq!(Lang::from_tag("C.UTF-8"), Lang::En);
        assert_eq!(Lang::from_tag(""), Lang::En);
    }

    #[test]
    fn the_title_names_the_machine() {
        assert_eq!(title(Lang::En, Level::Critical, Board::Pi5), "Raspberry Pi: critical alert");
        assert_eq!(title(Lang::Fr, Level::Warning, Board::Pi4), "Raspberry Pi : attention");
        assert_eq!(title(Lang::It, Level::Warning, Board::Generic), "AstroArch: attenzione");
    }

    #[test]
    fn the_summary_lines() {
        let s = Stats {
            count: 8,
            total: Duration::from_secs(185),
            extreme: Some(4.6249),
            ..Stats::default()
        };
        assert_eq!(episodes(Lang::En, Alert::UNDERVOLTAGE, &s), "Under-voltage: 8 times (lowest 4.62 V, 3 min in total, back to normal)");
        assert_eq!(episodes(Lang::Fr, Alert::UNDERVOLTAGE, &s), "Sous-tension : 8 fois (au plus bas 4.62 V, 3 min au total, revenu à la normale)");
        assert_eq!(episodes(Lang::It, Alert::UNDERVOLTAGE, &s), "Sottotensione: 8 volte (minimo 4.62 V, 3 min in tutto, tornato normale)");
        let s = Stats { count: 1, total: Duration::from_secs(40), extreme: Some(72.36), active: true, ..Stats::default() };
        assert_eq!(episodes(Lang::En, Alert::TEMPERATURE, &s), "CPU temperature high: once (highest 72.4 °C, 40 s in total, still on)");
        assert_eq!(episodes(Lang::De, Alert::TEMPERATURE, &s), "Hohe CPU-Temperatur: 1-mal (Höchstwert 72.4 °C, insgesamt 40 s, hält an)");
        // Going on since the previous summary: no count
        let s = Stats { total: Duration::from_secs(3600), active: true, ..Stats::default() };
        assert_eq!(episodes(Lang::Es, Alert::THROTTLED, &s), "Limitación de la CPU (60 min en total, aún en curso)");
        assert_eq!(duration(Duration::from_secs(3 * 3600 + 300)), "3 h 5 min");
        assert_eq!(summary_title(Lang::En, 60, Board::Pi5), "Raspberry Pi: last hour");
        assert_eq!(summary_title(Lang::Fr, 30, Board::Pi4), "Raspberry Pi : 30 dernières minutes");
        assert_eq!(recovered_title(Lang::It, Board::Generic), "AstroArch: tutto normale");
    }

    #[test]
    fn texts_carry_the_value() {
        let a = Alert::Temperature { level: Level::Critical, value: 81.26 };
        assert_eq!(alert_text(Lang::En, &a), "CPU temperature critical: 81.3 °C");
        assert!(alert_text(Lang::Fr, &a).contains("81.3"));
        let a = Alert::Voltage { level: Level::Warning, value: 4.7149 };
        assert_eq!(alert_text(Lang::En, &a), "Supply voltage low: 4.71 V");
    }
}
