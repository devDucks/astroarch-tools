# astroarch-pi-monitor

Temperature, voltage and fan of the Raspberry Pi (4 and 5), alerts when a threshold is
exceeded, and a Plasma 6 widget to see it all. Rust (zbus, tokio) for the service, QML
(Qt 6, Kirigami) for the widget.

```
 sensors ──► astroarch-pi-monitor daemon ──► notifications (org.freedesktop.Notifications)
 (sysfs,        │  org.astroarch.PiMonitor
  vcgencmd)     │  on the session bus
                ▼
   Plasma widget (Plasma's D-Bus module)
   astroarch-pi-monitor status --json / set ...  (the widget's fallback without the service)
```

## Install

On AstroArch the package `astroarch-tools` installs everything (binary, widget, icons, the
service enabled for the desktop session): there is nothing to run. The `install` command is
for development, or for a system without the package:

    cargo build --release -p astroarch-pi-monitor
    target/release/astroarch-pi-monitor install

That is all: it copies the binary to `~/.local/bin`, puts the widget in
`~/.local/share/plasma/plasmoids/org.astroarch.pimonitor`, writes the systemd user service
and starts it. Then right-click the desktop or a panel → *Add Widgets…* →
*AstroArch Pi Monitor* (restart the Plasma shell if it is not listed yet:
`systemctl --user restart plasma-plasmashell`).

`install --system` (as root) puts the binary in `/usr/local/bin`, the widget and the icons
in `/usr/local/share` and the service in `/etc/systemd/user`, enabled for every user from
their next login: never in `/usr/share` or `/usr/lib`, which belong to the package.
`uninstall [--system]` removes what `install` put (the settings are kept), and stops only
the service it installed.

When the package is installed, `install` refuses: a copy in the home (or in `/usr/local`)
would hide the packaged widget and service, and package upgrades would no longer reach
them. `--force` installs anyway (to try a development build; `uninstall` brings the
packaged ones back).

The widget and the unit are embedded in the binary; for a package, the same files are in
`plasmoid/`, `icons/` and `systemd/` (replace `@BIN@` by the binary's path in the two
files that have it: `contents/ui/Backend.qml` and the unit).

## The service

`systemd/astroarch-pi-monitor.service` is a user unit of the desktop session:
`WantedBy=graphical-session.target` and `PartOf=` it, so it starts with the Plasma session
(Plasma 6 reaches that target on Wayland and X11 alike) and stops with it, and does not run
for an ssh-only login, where there is nobody to notify. `ConditionUser=!astronaut-kiosk`
keeps it out of AstroArch's kiosk session, a second Plasma session on its own virtual
screen: one daemon per computer, in the main desktop, so the sensors are not sampled twice
and an alert is not notified twice. Remove that line to have one in the kiosk too. The
daemon refuses to start next to another one on the same session bus (exit status 3, not
restarted).

## What is monitored

| | Raspberry Pi 5 | Raspberry Pi 4 | PC (x86) |
|---|---|---|---|
| CPU temperature | `cpu_thermal` hwmon device (= `thermal_zone0`) | same | `coretemp` (Intel, *Package id 0*), `k10temp` / `zenpower` (AMD, *Tdie*, else *Tctl*), else the `x86_pkg_temp` thermal zone |
| Voltage | the 5 V input, `vcgencmd pmic_read_adc EXT5V_V` | no input sensor: the core voltage is shown, for information | none |
| Fan | `pwmfan` hwmon device (the Active Cooler on the fan connector): speed in rpm, and the duty cycle the system asks for | no sensor: nothing is shown | the first hwmon fan that turns, speed only |
| Under-voltage now / since boot, throttling | `vcgencmd get_throttled`, and the kernel's `rpi_volt` hwmon device | same | none |

The board is told by the device tree (`brcm,bcm2712`: Pi 5, 500, CM5; `brcm,bcm2711`: Pi 4,
400, CM4). `vcgencmd` is only run on a Raspberry Pi; it comes with the package
`raspberrypi-utils`, whose udev rule also lets the `video` group (the desktop user) use
`/dev/vcio`. Without it, a Pi shows the temperature and the fan only.

Alerts, each with a hysteresis so a value hovering around a threshold does not flap
(2 °C, 0.05 V):

| Alert | Level | Default |
|---|---|---|
| Temperature | warning / critical | from 70 °C / from 80 °C (PC: 90 °C / 98 °C) |
| 5 V input voltage (Pi 5) | warning / critical | under 4.75 V / under 4.63 V |
| Under-voltage reported by the firmware | critical | held 60 s after the flag was last seen |
| CPU throttled by the firmware | warning | held 60 s after the flag was last seen |
| Fan not turning: asked to turn (duty cycle above 0) and 0 rpm for 5 samples in a row (10 s), once the fan was seen turning | warning | |

The Raspberry Pi firmware throttles from 80 °C and flags an under-voltage under about
4.63 V; the warnings come before. An x86 CPU runs much hotter under load (87 °C for a
Ryzen 7 8845HS mini PC during a compile) and throttles itself at 100 °C, hence its own
defaults. On a Pi 4 only the firmware's under-voltage flag raises a
voltage alert.

A Raspberry Pi 5 has its fan device (`pwmfan`) and a duty cycle even with nothing on the fan
connector, and a fan without a speed wire always reads 0 rpm. So a fan is shown, and watched,
only once it was seen turning since the daemon started: no false "fan not turning" on a Pi 5
with a passive case. The other side of the rule: a fan that is already unplugged when the
daemon starts is not noticed (it never turned).

The firmware flags blink: a supply that sags under load (a camera, a mount and a dew heater
on USB) sets and clears the under-voltage bit every few seconds. Each flag therefore stays an
alert for `flag_hold_secs` (60 s) after it was last seen: a blinking flag is one alert, and
"back to normal" comes once, a minute after the last blink.

## Notifications

Sent by the daemon (so also without the widget), and cumulative, so a night with a weak
power supply is not a night of popups:

- **The first time** a kind of alert appears (temperature, 5 V input, under-voltage,
  throttling, fan): a notification at once.
- **Worse than notified** (a warning that becomes critical): a notification at once.
- **The same kind again**: no notification. It is counted: how many times, how long in
  total, the extreme value (the highest temperature, the lowest 5 V input), when.
- **A summary** once per `summary_minutes` (60), only if something happened in that time,
  every kind in one notification, for example:

      Raspberry Pi: last hour
      Under-voltage: 8 times (lowest 4.62 V, 3 min in total, back to normal)
      CPU throttling: twice (1 min in total, back to normal)

  Nothing is sent for a clean hour. A kind that did not happen during a whole summary
  window is forgotten: if it comes back, it is notified at once again.
- **Back to normal**: after a critical alert (whose notification stays until it is
  closed) a "back to normal" notification replaces it; after a warning the notification is
  just closed. The recovery of the later episodes is in the summary.

The firmware flags are held for `flag_hold_secs` (see above), so a blinking flag is one
episode, not one per blink. The counts since the service started are in the widget
("Since the service started", with the time of the last one) and in `status`, also with the
notifications off. If the notification server is not up yet (early in the session), an
alert is retried 30 s later. Texts are in English, French, German, Italian and Spanish,
after the session's language.

## Settings

`~/.config/astroarch/pi-monitor.toml` (created by `install`):

    [thresholds]
    temp_warn = 70.0        # 90.0 on a PC
    temp_crit = 80.0        # 98.0 on a PC
    volt_warn = 4.75
    volt_crit = 4.63

    [notifications]
    enabled = true
    summary_minutes = 60

    [monitor]
    interval_secs = 2
    flag_hold_secs = 60

Change them in the widget's settings page (*Configure…*, then *Apply* or *OK*), or:

    astroarch-pi-monitor set --temp-warn 65 --temp-crit 78 --notifications on

The running daemon applies them at once and saves them; without a daemon the file is
written. A file edited by hand is read at the next start.

## Commands

    astroarch-pi-monitor daemon             the D-Bus service (what the systemd unit runs)
    astroarch-pi-monitor status [--json]    what the service reports; a direct reading if it is not running
    astroarch-pi-monitor set [options]      thresholds and notifications
    astroarch-pi-monitor install [--system] [--force] | uninstall [--system]

## D-Bus

Session bus, `org.astroarch.PiMonitor`, `/org/astroarch/PiMonitor`,
interface `org.astroarch.PiMonitor1`:

- properties `Temperature` (d, NaN if unknown), `Voltage` (d, NaN if unknown),
  `FanRpm` and `FanPercent` (i, -1 if there is no fan sensor),
  `Level` (u: 0 ok, 1 warning, 2 critical), `Message` (s, one alert per line); they emit
  `PropertiesChanged`
- `GetStatus() → s`: the JSON of `status --json` (with `history`: each kind of alert since
  the service started, see `HistoryEntry` in `status.rs`)
- `SetConfig(d tempWarn, d tempCrit, d voltWarn, d voltCrit, b notifications)`
- signal `AlertChanged(u level, s message)`, when an alert appears, goes or changes level

Another AstroArch tool can read them, e.g.
`busctl --user get-property org.astroarch.PiMonitor /org/astroarch/PiMonitor org.astroarch.PiMonitor1 Level`.

## The widget

`plasmoid/org.astroarch.pimonitor`: a Plasma 6 package (QML). It has no logic of its own: it
shows the temperature and the voltage in the panel (red or orange from the thresholds), with
the details and the active alerts when opened. Its settings page edits the thresholds. A
plasmoid is a QML package that plasmashell loads, so it cannot be Rust itself; the Rust
service is what it displays.

`Backend.qml` is how it reaches the monitor: it calls `GetStatus` (and `SetConfig`) on the
session bus with Plasma's own D-Bus module, `org.kde.plasma.workspace.dbus`
(`SessionBus.asyncCall`). Nothing of ours is loaded into the Plasma shell, no process is
started, and nothing needs a rebuild after a Qt update. When the service is not running,
it runs `astroarch-pi-monitor status --json` instead (a direct reading of the sensors), and
`set` writes the settings to the file. Each poll that finds no service doubles the wait for
the next one (2, 4, 8 … 60 s), so a stopped service costs one process a minute, not one
every 2 s; the first answer of the service brings the widget back to its refresh interval.

One catch of that module (Plasma 6.8): a call given a `signature` is sent without its
arguments. `Backend.qml` passes typed values (`DBus.double`, `DBus.bool`) and no signature.

## License

MIT, like the rest of the repository, except the two alert icons (`icons/`): they are the
Breeze icon `temperature-warm` (KDE) with a coloured mercury, LGPL-3.0-or-later.

## Tests

    cargo test -p astroarch-pi-monitor

The alert levels, the hysteresis, the fan alert, the notification policy, the parsing of the sensors, the
settings and the installer's files are unit tested. The widget's QML is not covered by
`cargo test`: it needs a Plasma session.
