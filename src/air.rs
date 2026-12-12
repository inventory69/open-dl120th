//! What the readings say about the air beyond temperature and relative
//! humidity: how much water it holds, its dew point, and when it was aired or
//! got moister.
//!
//! Relative humidity falls when a room is only heated; the water in the air
//! does not. That only changes when water comes in (people, cooking, showers,
//! washing) or goes out (airing, while the air outside is drier). The rules and
//! their limits are in the README ("What the readings tell").

use jiff::Timestamp;
use jiff::tz::TimeZone;

/// Saturation vapour pressure over water in hPa at `t` °C (Magnus formula,
/// coefficients of the WMO guide).
fn saturation(t: f64) -> f64 {
    6.112 * (17.62 * t / (243.12 + t)).exp()
}

/// Grams of water in a cubic metre of air at `t` °C and `rh` % relative humidity.
pub fn water(t: f64, rh: f64) -> f64 {
    216.7 * rh / 100.0 * saturation(t) / (273.15 + t)
}

/// The temperature in °C a surface must be cooled to for this air to condense on it.
pub fn dew_point(t: f64, rh: f64) -> f64 {
    let v = (rh.max(0.1) / 100.0 * saturation(t) / 6.112).ln();
    243.12 * v / (17.62 - v)
}

/// The time a jump of the water in the air is looked for in.
pub const WINDOW: i64 = 1800;
/// How much the water in the air must change within `WINDOW` to count, in
/// g/m³: far above what a reading drifts by (0.07 in a week nobody was home),
/// and what a short airing in winter still leaves after half an hour.
const JUMP: f64 = 0.5;
/// After airing, water coming back up to where it was is not new water for this long.
const RECOVERY: i64 = 6 * 3600;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind {
    /// The air lost water: most likely a window was open.
    Aired,
    /// Water came in: cooking, a shower, washing, people.
    Moister,
}

/// A jump of the water in the air at reading `at`.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Jump {
    pub at: usize,
    pub kind: Kind,
    /// The change in g/m³ over the `WINDOW` before `at`.
    pub change: f64,
}

/// The jumps in `water` (g/m³ of readings `interval` seconds apart): each
/// reading is compared with the one `WINDOW` before it, and a run of readings
/// past the threshold is one jump, at its first reading. None for readings
/// further apart than `WINDOW`: an airing would fall between two of them.
pub fn jumps(water: &[f64], interval: i64) -> Vec<Jump> {
    if !(1..=WINDOW).contains(&interval) {
        return Vec::new();
    }
    let k = ((WINDOW + interval / 2) / interval) as usize;
    let recovery = (RECOVERY / interval) as usize;
    let mut out = Vec::new();
    let mut run = None;
    // the last airing and the water before it
    let mut aired: Option<(usize, f64)> = None;
    for at in k..water.len() {
        let change = water[at] - water[at - k];
        let new_water = match aired {
            Some((i, before)) if at - i <= recovery => water[at] > before,
            _ => true,
        };
        let kind = match change {
            c if c <= -JUMP => Some(Kind::Aired),
            c if c >= JUMP && new_water => Some(Kind::Moister),
            _ => None,
        };
        if let Some(kind) = kind.filter(|&new| run != Some(new)) {
            out.push(Jump { at, kind, change });
            if kind == Kind::Aired {
                aired = Some((at, water[at - k]));
            }
        }
        run = kind;
    }
    out
}

/// The hour of the day water came in most often without airing within two
/// hours after it, if that is a habit: a week of readings at least, five such
/// jumps, and a third of them within an hour of that one.
pub fn moist_hour(times: &[Timestamp], jumps: &[Jump], interval: i64, tz: &TimeZone) -> Option<i8> {
    let (first, last) = (times.first()?, times.last()?);
    if last.duration_since(*first).as_secs() < 7 * 86_400 || interval <= 0 {
        return None;
    }
    let after = (2 * 3600 / interval) as usize;
    let unaired: Vec<usize> = jumps
        .iter()
        .filter(|j| j.kind == Kind::Moister)
        .filter(|j| !jumps.iter().any(|a| a.kind == Kind::Aired && a.at > j.at && a.at <= j.at + after))
        .map(|j| j.at)
        .collect();
    if unaired.len() < 5 {
        return None;
    }
    let mut hours = [0usize; 24];
    for at in unaired.iter() {
        hours[times[*at].to_zoned_datetime(tz.clone()).hour() as usize] += 1;
    }
    let around = |h: usize| hours[(h + 23) % 24] + hours[h] + hours[(h + 1) % 24];
    let h = (0..24).max_by_key(|&h| (around(h), hours[h], std::cmp::Reverse(h)))?;
    (3 * around(h) >= unaired.len()).then_some(h as i8)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f64, b: f64, by: f64) -> bool {
        (a - b).abs() <= by
    }

    #[test]
    fn water_and_dew_point_as_the_tables_give_them() {
        // the Umweltbundesamt's table of outside air at 80 %: 0 °C 3.9 g/m³, 10 °C 7.5 g/m³
        assert!(close(water(0.0, 80.0), 3.9, 0.05) && close(water(10.0, 80.0), 7.5, 0.05));
        assert!(close(water(20.0, 50.0), 8.6, 0.1));
        assert!(close(dew_point(20.0, 50.0), 9.3, 0.1));
        assert!(close(dew_point(15.0, 100.0), 15.0, 1e-9));
        // a wall at 12.6 °C has 80 % next to air of 20 °C and 50 %: the reference of DIN 4108-2
        assert!(close(dew_point(20.0, 50.0 / 0.8), 12.6, 0.05));
        assert!(dew_point(20.0, 0.0).is_finite());
    }

    /// Readings every `interval` s from `(t, rh)` per index.
    fn water_of(n: usize, f: impl Fn(usize) -> (f64, f64)) -> Vec<f64> {
        (0..n).map(f).map(|(t, rh)| water(t, rh)).collect()
    }

    #[test]
    fn airing_is_found_heating_is_not() {
        // every 30 min: 20 °C and 50 % with a little drift
        let w = water_of(80, |i| match i {
            // the window open: cooler and drier, then the air comes back over 1.5 hours
            20 => (18.5, 38.0),
            21 => (19.5, 44.0),
            22 => (20.0, 47.0),
            // heated: 2 °C warmer and the relative humidity down, the same water
            40..50 => (22.0, 50.0 * water(20.0, 50.0) / water(22.0, 50.0)),
            // cooking
            60.. => (20.0, 58.0),
            _ => (20.0, 50.0 + if i % 2 == 0 { 0.3 } else { -0.3 }),
        });
        let found = jumps(&w, 1800);
        let kinds: Vec<(usize, Kind)> = found.iter().map(|j| (j.at, j.kind)).collect();
        assert_eq!(kinds, [(20, Kind::Aired), (60, Kind::Moister)], "the air coming back is no new water");
        assert!(found[0].change < -1.5 && found[1].change > 1.0, "{found:?}");
    }

    #[test]
    fn water_beyond_the_level_before_airing_is_new() {
        let w: Vec<f64> = [10.0, 10.0, 8.5, 8.5, 10.0, 10.0, 11.0, 11.0].into();
        let kinds: Vec<(usize, Kind)> = jumps(&w, 1800).iter().map(|j| (j.at, j.kind)).collect();
        assert_eq!(kinds, [(2, Kind::Aired), (6, Kind::Moister)]);
        // long after the airing any jump up counts
        let mut late = vec![10.0, 10.0, 8.5];
        late.extend([8.5; 12]);
        late.extend([9.5, 9.5]);
        assert_eq!(jumps(&late, 1800).last().map(|j| (j.at, j.kind)), Some((15, Kind::Moister)));
    }

    #[test]
    fn one_airing_is_one_jump_at_any_interval_up_to_half_an_hour() {
        // ten minutes with the window open at readings a minute apart
        let w = water_of(240, |i| if (100..110).contains(&i) { (18.0, 38.0) } else { (20.0, 50.0) });
        let found = jumps(&w, 60);
        assert_eq!(found.iter().map(|j| (j.at, j.kind)).collect::<Vec<_>>(), [(100, Kind::Aired)]);
        // hourly readings would miss most airings: none are looked for
        assert!(jumps(&w, 3600).is_empty() && jumps(&w, 0).is_empty());
        assert!(jumps(&[], 1800).is_empty() && jumps(&[8.0], 1800).is_empty());
    }

    /// Ten days every 30 min from midnight UTC, with water coming in daily at
    /// `moist` o'clock and, if given, airing `aired` readings later.
    fn days(n: i64, moist: usize, aired: Option<usize>) -> (Vec<Timestamp>, Vec<f64>) {
        let start = Timestamp::from_second(1_700_000_000 - 1_700_000_000 % 86_400).unwrap();
        let times = (0..n * 48).map(|i| start + jiff::SignedDuration::from_secs(i * 1800)).collect();
        let water = (0..(n * 48) as usize)
            .map(|i| {
                let since = (i % 48) as isize - 2 * moist as isize;
                match (since, aired) {
                    (s, Some(a)) if s >= a as isize => 7.0,
                    (0.., _) => 9.0 - 0.1 * since.min(10) as f64,
                    _ => 8.0,
                }
            })
            .collect();
        (times, water)
    }

    #[test]
    fn a_daily_habit_is_found() {
        let (times, water) = days(10, 18, None);
        let found = jumps(&water, 1800);
        assert_eq!(found.iter().filter(|j| j.kind == Kind::Moister).count(), 10);
        assert_eq!(moist_hour(&times, &found, 1800, &TimeZone::UTC), Some(18));
        // in local time
        let berlin = TimeZone::posix("CET-1CEST,M3.5.0,M10.5.0/3").unwrap();
        assert_eq!(moist_hour(&times, &found, 1800, &berlin), Some(19));
        // aired an hour later each time: nothing to advise
        let (times, water) = days(10, 18, Some(2));
        let found = jumps(&water, 1800);
        assert!(found.iter().any(|j| j.kind == Kind::Aired));
        assert_eq!(moist_hour(&times, &found, 1800, &TimeZone::UTC), None);
        // less than a week shows no habit
        let (times, water) = days(6, 18, None);
        assert_eq!(moist_hour(&times, &jumps(&water, 1800), 1800, &TimeZone::UTC), None);
    }

    #[test]
    fn jumps_all_over_the_day_are_no_habit() {
        let (times, mut water) = days(10, 0, None);
        // one jump a day, each day at another hour, and no airing after it
        water.iter_mut().for_each(|w| *w = 8.0);
        for day in 0..10 {
            let at = day * 48 + day * 4 + 2;
            for (i, w) in water[at..at + 8].iter_mut().enumerate() {
                *w = 9.0 - 0.25 * i.saturating_sub(3) as f64;
            }
        }
        let found = jumps(&water, 1800);
        assert_eq!(found.iter().filter(|j| j.kind == Kind::Moister).count(), 10);
        assert_eq!(moist_hour(&times, &found, 1800, &TimeZone::UTC), None);
    }
}
