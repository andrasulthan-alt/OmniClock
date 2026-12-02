//! World clock: cities from the time-zone database.

use chrono::{DateTime, Offset, TimeZone, Timelike, Utc};
use chrono_tz::Tz;

const REGIONS: [&str; 9] = [
    "Africa",
    "America",
    "Antarctica",
    "Asia",
    "Atlantic",
    "Australia",
    "Europe",
    "Indian",
    "Pacific",
];

#[derive(Clone, Debug, PartialEq)]
pub struct City {
    /// IANA id, for example "Asia/Jakarta".
    pub id: String,
    /// "Jakarta"
    pub name: String,
    /// "Asia"
    pub region: String,
}

fn city_of(id: &str) -> Option<City> {
    let (region, rest) = id.split_once('/')?;
    if !REGIONS.contains(&region) {
        return None;
    }
    let name = rest.rsplit('/').next()?.replace('_', " ");
    Some(City {
        id: id.to_string(),
        name,
        region: region.to_string(),
    })
}

/// All cities, sorted by name.
pub fn all_cities() -> Vec<City> {
    let mut v: Vec<City> = chrono_tz::TZ_VARIANTS
        .iter()
        .filter_map(|tz| city_of(tz.name()))
        .collect();
    v.sort_by(|a, b| a.name.cmp(&b.name).then(a.region.cmp(&b.region)));
    v.dedup_by(|a, b| a.id == b.id);
    v
}

/// Cities whose name or id contains `query` (case-insensitive). Empty query → all.
/// Shown before anything is typed: well-known cities instead of the whole time zone list.
const POPULAR: &[&str] = &[
    "Europe/Amsterdam",
    "Asia/Bangkok",
    "Europe/Berlin",
    "Asia/Dubai",
    "Asia/Hong_Kong",
    "Europe/Istanbul",
    "Asia/Jakarta",
    "Asia/Jayapura",
    "Asia/Kolkata",
    "Asia/Kuala_Lumpur",
    "Europe/London",
    "America/Los_Angeles",
    "Europe/Madrid",
    "Asia/Makassar",
    "America/Mexico_City",
    "Europe/Moscow",
    "America/New_York",
    "Europe/Paris",
    "Asia/Riyadh",
    "America/Sao_Paulo",
    "Asia/Seoul",
    "Asia/Shanghai",
    "Asia/Singapore",
    "Australia/Sydney",
    "Asia/Tokyo",
    "America/Toronto",
];

pub fn search(query: &str, limit: usize) -> Vec<City> {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        let mut v: Vec<City> = POPULAR.iter().filter_map(|id| city(id)).collect();
        v.sort_by(|a, b| a.name.cmp(&b.name));
        v.truncate(limit);
        return v;
    }
    let mut v: Vec<City> = all_cities()
        .into_iter()
        .filter(|c| {
            q.is_empty() || c.name.to_lowercase().contains(&q) || c.id.to_lowercase().contains(&q)
        })
        .collect();
    if !q.is_empty() {
        // Names that start with the query first.
        v.sort_by_key(|c| !c.name.to_lowercase().starts_with(&q));
    }
    v.truncate(limit);
    v
}

pub fn parse(id: &str) -> Option<Tz> {
    id.parse::<Tz>().ok()
}

pub fn city(id: &str) -> Option<City> {
    parse(id)?;
    city_of(id)
}

/// Local time in a city: (hour, minute).
pub fn time_in(id: &str, now: DateTime<Utc>) -> Option<(u32, u32)> {
    let t = now.with_timezone(&parse(id)?);
    Some((t.hour(), t.minute()))
}

/// "Today, +2 hrs", "Tomorrow, +5 hrs 30 min", "Yesterday, −6 hrs", "Today, same time".
pub fn relative_text<L: TimeZone>(id: &str, now: DateTime<Utc>, local: &L) -> Option<String> {
    let tz = parse(id)?;
    let there = now.with_timezone(&tz);
    let here = now.with_timezone(local);
    let diff_min =
        (there.offset().fix().local_minus_utc() - here.offset().fix().local_minus_utc()) / 60;
    let day = match there
        .date_naive()
        .signed_duration_since(here.date_naive())
        .num_days()
    {
        d if d > 0 => "Tomorrow",
        d if d < 0 => "Yesterday",
        _ => "Today",
    };
    if diff_min == 0 {
        return Some(format!("{day}, same time"));
    }
    let sign = if diff_min > 0 { "+" } else { "\u{2212}" };
    let (h, m) = (diff_min.abs() / 60, diff_min.abs() % 60);
    let hrs = if h == 1 { "hr" } else { "hrs" };
    Some(match (h, m) {
        (0, m) => format!("{day}, {sign}{m} min"),
        (h, 0) => format!("{day}, {sign}{h} {hrs}"),
        (h, m) => format!("{day}, {sign}{h} {hrs} {m} min"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono_tz::Asia::Jakarta;

    #[test]
    fn list_and_search() {
        let all = all_cities();
        assert!(all.len() > 300);
        assert!(all.iter().all(|c| !c.id.starts_with("Etc/")));
        // Before typing: every well-known city resolves, in name order.
        let p = search("", 100);
        assert_eq!(p.len(), POPULAR.len());
        assert!(p.windows(2).all(|w| w[0].name <= w[1].name));
        let r = search("jak", 10);
        assert_eq!(r[0].id, "Asia/Jakarta");
        assert_eq!(r[0].name, "Jakarta");
        let ny = search("new york", 5);
        assert_eq!(ny[0].name, "New York");
        assert!(city("Nope/Nowhere").is_none());
    }

    #[test]
    fn relative() {
        let now = Utc.with_ymd_and_hms(2026, 12, 2, 12, 0, 0).unwrap(); // 19:00 in Jakarta
        assert_eq!(
            relative_text("Asia/Tokyo", now, &Jakarta).unwrap(),
            "Today, +2 hrs"
        );
        assert_eq!(
            relative_text("Europe/London", now, &Jakarta).unwrap(),
            "Today, \u{2212}7 hrs"
        );
        assert_eq!(
            relative_text("Asia/Kolkata", now, &Jakarta).unwrap(),
            "Today, \u{2212}1 hr 30 min"
        );
        assert_eq!(
            relative_text("Asia/Bangkok", now, &Jakarta).unwrap(),
            "Today, same time"
        );
        let late = Utc.with_ymd_and_hms(2026, 12, 2, 16, 30, 0).unwrap(); // 23:30 Jakarta
        assert_eq!(
            relative_text("Asia/Tokyo", late, &Jakarta).unwrap(),
            "Tomorrow, +2 hrs"
        );
        assert_eq!(time_in("Asia/Tokyo", late), Some((1, 30)));
    }
}
