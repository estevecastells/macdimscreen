//! What the screen should look like at a given moment.
//!
//! The day has four phases, like f.lux: daylight, a sunset transition that
//! starts at sunset, night, and a morning transition that ends at the wake
//! time (or sunrise if no wake time is set). Colour temperature is
//! interpolated in mireds (1e6 / kelvin), which is roughly perceptually
//! uniform, with smoothstep easing at both ends.

use crate::config::{Config, Mode, NIGHT_SHIFT_OFF_KELVIN};
use crate::solar;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Phase {
    Day,
    Sunset,
    Night,
    Sunrise,
    Paused,
    Off,
    Manual,
}

/// Key times for one local day, as Unix seconds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct DayPlan {
    pub sunrise: Option<i64>,
    pub sunset: Option<i64>,
    /// Daylight colours are fully restored at this time (wake time, else sunrise).
    pub morning: Option<i64>,
    /// The evening transition starts here (sunset).
    pub evening: Option<i64>,
    /// No sunset and the sun is up: midnight sun.
    pub polar_day: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Target {
    pub phase: Phase,
    /// Colour temperature to show. 6500 K or more means "unchanged".
    pub kelvin: f64,
    /// Overlay dimming in percent.
    pub dim_pct: f64,
    /// Extra-warmth tint in percent; below 25 it isn't shown (see `MIN_TINT_PCT`).
    pub tint_pct: f64,
    /// 0 = full daylight, 1 = full night (before mode overrides).
    pub night_factor: f64,
    /// When the phase next changes, and to what.
    pub next_change: Option<i64>,
    pub next_phase: Option<Phase>,
    pub today: DayPlan,
}

/// Unix time of the local midnight that starts the day containing `now`.
pub fn local_midnight(now: i64, utc_offset: i64) -> i64 {
    now - (now + utc_offset).rem_euclid(86_400)
}

pub fn day_plan(cfg: &Config, midnight: i64) -> DayPlan {
    let sun = solar::sun_times(midnight, cfg.latitude, cfg.longitude);
    let polar_day = sun.sunset.is_none() && (sun.up_at_start || sun.sunrise.is_some());
    let morning = if sun.up_at_start && sun.sunrise.is_none() {
        // Sun was already up at midnight and didn't rise today (full polar day
        // or the day exiting polar day): daylight carries over from yesterday.
        None
    } else {
        cfg.wake_seconds().map(|w| midnight + w).or(sun.sunrise)
    };
    DayPlan { sunrise: sun.sunrise, sunset: sun.sunset, morning, evening: sun.sunset, polar_day }
}

/// A daylight interval on the timeline, distinguishing real morning/evening
/// boundaries from window edges carried across polar day.
#[derive(Clone, Copy, Debug)]
struct DaySpan {
    start: i64,
    end: i64,
    has_morning: bool,
    has_evening: bool,
}

fn schedule_spans(cfg: &Config, midnight: i64, utc_offset: i64) -> Vec<DaySpan> {
    let solar_spans = solar::daylight_spans(midnight - 86_400, midnight + 2 * 86_400, cfg.latitude, cfg.longitude);
    let wake_s = cfg.wake_seconds();
    let mut raw = Vec::with_capacity(solar_spans.len());
    let mut last_wake: Option<i64> = None;

    for s in solar_spans {
        let start = match (s.has_rise, wake_s) {
            (true, Some(w)) => {
                let mut wake = local_midnight(s.start, utc_offset) + w;
                // A high-latitude day with solar midnight before 00:00 can have two sunrises
                // in the same local calendar day; the second belongs to tomorrow's wake time.
                if last_wake.is_some_and(|prev| wake <= prev) {
                    wake += 86_400;
                }
                last_wake = Some(wake);
                wake
            }
            _ => s.start,
        };
        if s.has_set && start >= s.end {
            // Wake time at or after sunset: no daylight window for this day.
            continue;
        }
        let end = if s.has_set { s.end } else { s.end.max(start + 1) };
        raw.push(DaySpan { start, end, has_morning: s.has_rise, has_evening: s.has_set });
    }

    let mut merged: Vec<DaySpan> = Vec::with_capacity(raw.len());
    for span in raw {
        if let Some(prev) = merged.last_mut() {
            if prev.end >= span.start {
                if span.end > prev.end {
                    prev.end = span.end;
                    prev.has_evening = span.has_evening;
                } else if span.end == prev.end {
                    prev.has_evening = prev.has_evening && span.has_evening;
                }
                continue;
            }
        }
        merged.push(span);
    }
    merged
}

/// Where in the day/night cycle `t` falls, ignoring the mode.
fn cycle(spans: &[DaySpan], t: i64, transition: i64) -> (f64, Phase, Option<i64>, Option<Phase>) {
    let mut prev_eve: Option<i64> = None;
    let mut next_morn: Option<i64> = None;

    for s in spans {
        if t < s.start {
            if s.has_morning {
                next_morn = Some(s.start);
            }
            break;
        }
        if t < s.end {
            let next_change = s.has_evening.then_some(s.end);
            return (0.0, Phase::Day, next_change, next_change.map(|_| Phase::Sunset));
        }
        if s.has_evening {
            prev_eve = Some(s.end);
        }
    }

    let tr = transition as f64;
    if let (Some(s), Some(m)) = (prev_eve, next_morn) {
        if s + transition > m - transition {
            // Short summer night: evening and morning ramps meet in the middle instead of jumping.
            let mid = s + (m - s) / 2;
            return if t < mid {
                ((t - s) as f64 / tr, Phase::Sunset, Some(mid), Some(Phase::Sunrise))
            } else {
                ((m - t) as f64 / tr, Phase::Sunrise, Some(m), Some(Phase::Day))
            };
        }
    }
    if let Some(s) = prev_eve {
        if t < s + transition {
            return ((t - s) as f64 / tr, Phase::Sunset, Some(s + transition), Some(Phase::Night));
        }
    }
    if let Some(m) = next_morn {
        if t >= m - transition {
            return ((m - t) as f64 / tr, Phase::Sunrise, Some(m), Some(Phase::Day));
        }
        return (1.0, Phase::Night, Some(m - transition), Some(Phase::Sunrise));
    }
    (1.0, Phase::Night, None, None)
}

fn smoothstep(x: f64) -> f64 {
    let x = x.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

/// Interpolate between two colour temperatures in mired space.
pub fn mix_kelvin(day: f64, night: f64, f: f64) -> f64 {
    let (a, b) = (1e6 / day, 1e6 / night);
    1e6 / (a + (b - a) * f)
}

pub fn target(cfg: &Config, now: i64, utc_offset: i64) -> Target {
    let midnight = local_midnight(now, utc_offset);
    let today = day_plan(cfg, midnight);
    let spans = schedule_spans(cfg, midnight, utc_offset);
    let transition = (cfg.transition_minutes * 60.0).round() as i64;
    let (raw, phase, next_change, next_phase) = cycle(&spans, now, transition);
    let eased = smoothstep(raw);
    let mut t = Target {
        phase,
        kelvin: mix_kelvin(cfg.day_kelvin, cfg.night_kelvin, eased),
        dim_pct: cfg.night_dim_pct * eased,
        tint_pct: cfg.night_tint_pct * eased,
        night_factor: raw,
        next_phase,
        next_change,
        today,
    };
    match cfg.mode {
        Mode::Auto => {}
        Mode::Paused { until } if until > now => {
            (t.phase, t.kelvin, t.dim_pct, t.tint_pct) = (Phase::Paused, NIGHT_SHIFT_OFF_KELVIN, 0.0, 0.0);
            (t.next_change, t.next_phase) = (Some(until), None);
        }
        Mode::Paused { .. } => {} // expired: behaves like Auto until the daemon resets it
        Mode::Off => {
            (t.phase, t.kelvin, t.dim_pct, t.tint_pct) = (Phase::Off, NIGHT_SHIFT_OFF_KELVIN, 0.0, 0.0);
            (t.next_change, t.next_phase) = (None, None);
        }
        Mode::Manual { kelvin, dim_pct, tint_pct } => {
            (t.phase, t.kelvin, t.dim_pct, t.tint_pct) = (Phase::Manual, kelvin, dim_pct, tint_pct);
            (t.next_change, t.next_phase) = (None, None);
        }
    }
    t
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Barcelona, CET (UTC+1), 2026-03-20: sunrise ≈ 06:55, sunset ≈ 19:03.
    const MIDNIGHT: i64 = 1_773_964_800 - 3600;
    const OFFSET: i64 = 3600;

    fn cfg() -> Config {
        Config { latitude: 41.39, longitude: 2.17, location_estimated: false, ..Config::default() }
    }

    fn at(h: i64, m: i64) -> i64 {
        MIDNIGHT + h * 3600 + m * 60
    }

    #[test]
    fn midnight_math() {
        assert_eq!(local_midnight(at(13, 37), OFFSET), MIDNIGHT);
        assert_eq!(local_midnight(MIDNIGHT, OFFSET), MIDNIGHT);
        assert_eq!(local_midnight(MIDNIGHT - 1, OFFSET), MIDNIGHT - 86_400);
    }

    #[test]
    fn follows_the_sun() {
        let c = cfg();
        let noon = target(&c, at(12, 0), OFFSET);
        assert_eq!((noon.phase, noon.kelvin), (Phase::Day, 6500.0));
        assert_eq!(noon.next_phase, Some(Phase::Sunset));
        let sunset = noon.today.sunset.unwrap();
        assert_eq!(noon.next_change, Some(sunset));

        let mid = target(&c, sunset + 20 * 60, OFFSET);
        assert_eq!(mid.phase, Phase::Sunset);
        assert!(mid.kelvin < 6500.0 && mid.kelvin > 3400.0, "{}", mid.kelvin);

        let night = target(&c, at(23, 0), OFFSET);
        assert_eq!(night.phase, Phase::Night);
        assert!((night.kelvin - 3400.0).abs() < 1e-6);
        // Next change: tomorrow's morning transition, 40 minutes before sunrise.
        let tomorrow_sunrise = day_plan(&c, MIDNIGHT + 86_400).sunrise.unwrap();
        assert_eq!(night.next_change, Some(tomorrow_sunrise - 40 * 60));
    }

    #[test]
    fn wake_time_ends_the_night() {
        let c = Config { wake_time: Some("09:00".into()), ..cfg() };
        // After sunrise but before the wake-time transition: still night colours.
        assert_eq!(target(&c, at(8, 0), OFFSET).phase, Phase::Night);
        let ramp = target(&c, at(8, 40), OFFSET);
        assert_eq!(ramp.phase, Phase::Sunrise);
        assert_eq!(ramp.next_change, Some(at(9, 0)));
        assert_eq!(target(&c, at(9, 0), OFFSET).phase, Phase::Day);
    }

    #[test]
    fn transitions_are_monotonic_and_continuous() {
        let c = Config { night_dim_pct: 30.0, night_tint_pct: 40.0, ..cfg() };
        let sunset = target(&c, at(12, 0), OFFSET).today.sunset.unwrap();
        let mut last = target(&c, sunset - 60, OFFSET);
        for s in (0..=50 * 60).step_by(15) {
            let t = target(&c, sunset + s, OFFSET);
            assert!(t.kelvin <= last.kelvin + 1e-9 && t.dim_pct >= last.dim_pct - 1e-9);
            assert!(last.kelvin - t.kelvin < 40.0, "jump of {} K", last.kelvin - t.kelvin);
            last = t;
        }
        assert!((last.dim_pct - 30.0).abs() < 1e-9 && (last.tint_pct - 40.0).abs() < 1e-9);
    }

    #[test]
    fn modes_override_the_schedule() {
        let night = at(23, 0);
        let paused = Config { mode: Mode::Paused { until: night + 3600 }, ..cfg() };
        let t = target(&paused, night, OFFSET);
        assert_eq!((t.phase, t.kelvin, t.next_change), (Phase::Paused, 6500.0, Some(night + 3600)));
        assert_eq!(target(&paused, night + 3600, OFFSET).phase, Phase::Night, "pause expires");

        let off = Config { mode: Mode::Off, ..cfg() };
        assert_eq!(target(&off, night, OFFSET).phase, Phase::Off);

        let manual = Config { mode: Mode::Manual { kelvin: 2700.0, dim_pct: 20.0, tint_pct: 30.0 }, ..cfg() };
        let t = target(&manual, at(12, 0), OFFSET);
        assert_eq!((t.phase, t.kelvin, t.dim_pct, t.tint_pct), (Phase::Manual, 2700.0, 20.0, 30.0));
    }

    #[test]
    fn mired_interpolation() {
        assert_eq!(mix_kelvin(6500.0, 3400.0, 0.0), 6500.0);
        assert!((mix_kelvin(6500.0, 3400.0, 1.0) - 3400.0).abs() < 1e-9);
        // Halfway in mireds is cooler than halfway in kelvin.
        assert!(mix_kelvin(6500.0, 3400.0, 0.5) < 4950.0);
    }

    #[test]
    fn polar_regions_do_not_panic() {
        let c = Config { latitude: 78.2, longitude: 15.6, ..cfg() };
        let june = 1_782_000_000;
        assert_eq!(target(&c, june, 7200).phase, Phase::Day);
        let december = 1_797_811_200;
        assert_eq!(target(&c, december, 3600).phase, Phase::Night);
    }

    #[test]
    fn post_midnight_sunset_stays_daylight_in_summer() {
        // Reykjavik (64.15 N, 21.94 W), UTC+0, 2026-06-21: sunrise ~02:55, sunset ~00:03 next day.
        let c = Config { latitude: 64.15, longitude: -21.94, ..cfg() };
        let solstice = 1_782_000_000; // 2026-06-21 00:00 UTC

        // Solar noon (~13:30 UTC) is full daylight, not permanent night.
        let noon = target(&c, solstice + 13 * 3600 + 30 * 60, 0);
        assert_eq!(noon.phase, Phase::Day);
        assert_eq!(noon.kelvin, 6500.0);
        assert!(noon.next_change.unwrap() >= solstice + 86_400);
        assert_eq!(noon.next_phase, Some(Phase::Sunset));

        // 00:00 UTC is still in yesterday's daylight (sunset is ~00:03).
        assert_eq!(target(&c, solstice, 0).phase, Phase::Day);

        // Even with a wake time set, noon is still daylight.
        let with_wake = Config { wake_time: Some("08:00".into()), ..c };
        assert_eq!(target(&with_wake, solstice + 13 * 3600 + 30 * 60, 0).phase, Phase::Day);
    }

    #[test]
    fn evening_transition_crossing_midnight_is_continuous() {
        // Anchorage (61.22 N, 149.90 W), AKDT (UTC-8), 2026-06-21: sunset ~23:42, 40m transition
        // finishes ~00:22 on 2026-06-22.
        let c = Config { latitude: 61.22, longitude: -149.90, ..cfg() };
        let offset = -8 * 3600;
        let midnight = 1_782_000_000 - offset; // 2026-06-21 00:00 local (AKDT)
        let next_midnight = midnight + 86_400;

        let before = target(&c, next_midnight - 1, offset);
        let at_mid = target(&c, next_midnight, offset);
        assert_eq!(before.phase, Phase::Sunset);
        assert_eq!(at_mid.phase, Phase::Sunset, "sunset transition must continue past midnight");
        assert!((before.kelvin - at_mid.kelvin).abs() < 5.0, "jump {} -> {}", before.kelvin, at_mid.kelvin);
    }

    #[test]
    fn morning_transition_crossing_midnight_is_continuous() {
        // Wake time 00:20 with 40m transition: morning ramp starts at 23:40 the evening before.
        let c = Config { wake_time: Some("00:20".into()), ..cfg() };
        let next_midnight = MIDNIGHT + 86_400;

        let during_ramp = target(&c, next_midnight - 10 * 60, OFFSET); // 23:50
        assert_eq!(during_ramp.phase, Phase::Sunrise);
        assert_eq!(during_ramp.next_change, Some(next_midnight + 20 * 60));
        assert_eq!(during_ramp.next_phase, Some(Phase::Day));

        let before = target(&c, next_midnight - 1, OFFSET);
        let at_mid = target(&c, next_midnight, OFFSET);
        assert_eq!(before.phase, Phase::Sunrise);
        assert_eq!(at_mid.phase, Phase::Sunrise);
        assert!((before.kelvin - at_mid.kelvin).abs() < 5.0, "jump {} -> {}", before.kelvin, at_mid.kelvin);
    }

    #[test]
    fn short_summer_night_overlapping_transitions_are_continuous() {
        // Reykjavik solstice night is ~2h51m; with 120m transitions they overlap.
        let c = Config { latitude: 64.15, longitude: -21.94, transition_minutes: 120.0, ..cfg() };
        let solstice = 1_782_000_000;
        let mut last = target(&c, solstice, 0);
        let (mut saw_day, mut saw_sunset, mut saw_sunrise, mut saw_night) = (false, false, false, false);
        for s in (15..=4 * 3600).step_by(15) {
            let t = target(&c, solstice + s, 0);
            match t.phase {
                Phase::Day => saw_day = true,
                Phase::Sunset => saw_sunset = true,
                Phase::Sunrise => saw_sunrise = true,
                Phase::Night => saw_night = true,
                _ => {}
            }
            assert!(
                (t.kelvin - last.kelvin).abs() < 40.0,
                "discontinuous jump at +{s}s: {} -> {} ({:?} -> {:?})",
                last.kelvin,
                t.kelvin,
                last.phase,
                t.phase
            );
            if let Some(next) = t.next_change {
                assert!(next > solstice + s, "next_change {next} must be in the future at {}", solstice + s);
            }
            last = t;
        }
        assert!(
            saw_day && saw_sunset && saw_sunrise && !saw_night,
            "short night should go Day -> Sunset -> Sunrise -> Day"
        );
    }

    #[test]
    fn polar_day_entry_and_exit_days_stay_daylight() {
        // Tromso (69.65 N, 18.96 E) in CEST (UTC+2) enters polar day with sunrise and no sunset.
        let tromso = Config { latitude: 69.65, longitude: 18.96, ..cfg() };
        let may_1 = 1_777_593_600 - 7200; // 2026-05-01 00:00 CEST
        let mut saw_entry = false;
        for d in 0..30 {
            let day = may_1 + d * 86_400;
            let plan = day_plan(&tromso, day);
            if plan.sunrise.is_some() && plan.sunset.is_none() {
                saw_entry = true;
                assert_eq!(target(&tromso, day + 12 * 3600, 7200).phase, Phase::Day);
            }
        }
        assert!(saw_entry, "expected a polar-day entry day in Tromso");

        // Longyearbyen (78.22 N, 15.63 E) in UTC+0 exits polar day with sunset and no sunrise.
        let svalbard = Config { latitude: 78.22, longitude: 15.63, ..cfg() };
        let aug_1 = 1_785_542_400; // 2026-08-01 00:00 UTC
        let mut saw_exit = false;
        for d in 0..40 {
            let day = aug_1 + d * 86_400;
            let plan = day_plan(&svalbard, day);
            if plan.sunrise.is_none() && plan.sunset.is_some() {
                saw_exit = true;
                let noon = target(&svalbard, day + 12 * 3600, 0);
                assert_eq!(noon.phase, Phase::Day);
                assert_eq!(noon.next_change, plan.sunset);
                assert_eq!(noon.next_phase, Some(Phase::Sunset));

                // Even with a wake time set, exiting polar day must not drop to Night at 00:00.
                let with_wake = Config { wake_time: Some("08:00".into()), ..svalbard.clone() };
                assert_eq!(target(&with_wake, day + 3600, 0).phase, Phase::Day);
            }
        }
        assert!(saw_exit, "expected a polar-day exit day in Longyearbyen");
    }

    #[test]
    fn full_year_is_continuous_across_latitudes_and_midnight() {
        // Check midnight boundaries and transitions across a full year for mid-latitude,
        // sub-arctic (post-midnight sunset, midnight-crossing transitions), and polar sites.
        let jan_1 = 1_767_225_600; // 2026-01-01 00:00 UTC
        let cases = [
            ("Barcelona", 41.39, 2.17, 3600, None),
            ("Barcelona+early-wake", 41.39, 2.17, 3600, Some("00:20")),
            ("Reykjavik", 64.15, -21.94, 0, None),
            ("Reykjavik+wake", 64.15, -21.94, 0, Some("08:00")),
            ("Anchorage", 61.22, -149.90, -8 * 3600, None),
            ("Anchorage+early-wake", 61.22, -149.90, -8 * 3600, Some("00:15")),
            ("Tromso", 69.65, 18.96, 7200, None),
            ("Tromso+wake", 69.65, 18.96, 7200, Some("08:00")),
            ("Svalbard", 78.22, 15.63, 0, None),
            ("Svalbard+wake", 78.22, 15.63, 0, Some("08:00")),
            ("McMurdo", -77.85, 166.67, 12 * 3600, None),
        ];
        for (name, lat, lon, offset, wake) in cases {
            let c = Config { latitude: lat, longitude: lon, wake_time: wake.map(String::from), ..cfg() };
            // Check 1 s before and at every local midnight of the year.
            let first_mid = local_midnight(jan_1, offset);
            for d in 1..=365 {
                let mid = first_mid + d * 86_400;
                let before = target(&c, mid - 1, offset);
                let at_mid = target(&c, mid, offset);
                assert!(
                    (before.kelvin - at_mid.kelvin).abs() < 20.0,
                    "{name} day {d} jumped across midnight: {} ({:?}) -> {} ({:?})",
                    before.kelvin,
                    before.phase,
                    at_mid.kelvin,
                    at_mid.phase
                );
                if let Some(next) = at_mid.next_change {
                    assert!(next > mid, "{name} day {d} next_change {next} <= {mid}");
                }
            }
        }
    }
}
