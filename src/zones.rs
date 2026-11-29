//! The user's zone list and zone search. Pure: no UI, no Win32.

use chrono_tz::{TZ_VARIANTS, Tz};

use crate::aliases::ALIASES;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Zone {
    pub tz: Tz,
    pub label: String,
}

#[derive(Debug, PartialEq, Eq)]
pub enum AddError {
    Duplicate,
}

#[derive(Default)]
pub struct ZoneList {
    pub entries: Vec<Zone>,
}

impl ZoneList {
    /// A blank label defaults to the city part of the zone ID.
    pub fn add(&mut self, tz: Tz, label: &str) -> Result<(), AddError> {
        let label = match label.trim() {
            "" => default_label(tz),
            l => l.to_owned(),
        };
        if self.entries.iter().any(|z| z.tz == tz && z.label == label) {
            return Err(AddError::Duplicate);
        }
        self.entries.push(Zone { tz, label });
        Ok(())
    }

    pub fn remove(&mut self, idx: usize) {
        if idx < self.entries.len() {
            self.entries.remove(idx);
        }
    }
}

fn city(tz: Tz) -> &'static str {
    tz.name().rsplit('/').next().unwrap_or("")
}

pub fn default_label(tz: Tz) -> String {
    city(tz).replace('_', " ")
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hit {
    pub tz: Tz,
    pub display: String,
    pub via_alias: Option<&'static str>,
}

/// Lowercase and strip spaces, `_` and `-`.
pub fn normalize(s: &str) -> String {
    s.chars()
        .filter(|c| !matches!(c, ' ' | '_' | '-'))
        .flat_map(char::to_lowercase)
        .collect()
}

/// 0 exact, 1 prefix, 2 other substring, None no match.
fn rank(q: &str, fields: &[&str]) -> Option<u8> {
    fields
        .iter()
        .filter_map(|f| {
            if *f == q {
                Some(0)
            } else if f.starts_with(q) {
                Some(1)
            } else if f.contains(q) {
                Some(2)
            } else {
                None
            }
        })
        .min()
}

/// Searches every IANA zone plus the offline aliases. An empty query returns nothing.
pub fn search(query: &str) -> Vec<Hit> {
    let q = normalize(query);
    if q.is_empty() {
        return Vec::new();
    }
    let mut hits: Vec<(u8, Hit)> = Vec::new();
    for &tz in TZ_VARIANTS.iter() {
        let id = tz.name();
        let region = id.split('/').next().unwrap_or("");
        let fields = [normalize(id), normalize(region), normalize(city(tz))];
        let refs = [fields[0].as_str(), fields[1].as_str(), fields[2].as_str()];
        if let Some(r) = rank(&q, &refs) {
            hits.push((
                r,
                Hit {
                    tz,
                    display: id.to_owned(),
                    via_alias: None,
                },
            ));
        }
    }
    for &(name, targets) in ALIASES {
        let Some(r) = rank(&q, &[&normalize(name)]) else {
            continue;
        };
        for t in targets {
            if let Ok(tz) = t.parse::<Tz>() {
                hits.push((
                    r,
                    Hit {
                        tz,
                        display: tz.name().to_owned(),
                        via_alias: Some(name),
                    },
                ));
            }
        }
    }
    // Stable: direct matches come first within a rank. Keep one hit per zone.
    hits.sort_by_key(|(r, _)| *r);
    let mut seen = std::collections::HashSet::new();
    hits.into_iter()
        .filter(|(_, h)| seen.insert(h.tz))
        .map(|(_, h)| h)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono_tz::{America, Asia, Europe};

    fn zones(q: &str) -> Vec<Tz> {
        search(q).iter().map(|h| h.tz).collect()
    }

    #[test]
    fn alias_search() {
        for q in ["hyderabad", "HYDERABAD", "hy der abad"] {
            let hits = search(q);
            let h = hits.iter().find(|h| h.tz == Asia::Kolkata).unwrap();
            assert_eq!(h.via_alias, Some("Hyderabad"), "{q}");
        }
    }

    #[test]
    fn direct_search() {
        for q in ["new york", "new_york", "newyork", "New-York"] {
            assert_eq!(zones(q).first(), Some(&America::New_York), "{q}");
        }
        let h = &search("kolkata")[0];
        assert_eq!((h.tz, h.via_alias), (Asia::Kolkata, None));
        assert!(search("   ").is_empty());
        assert!(search("zzzzqqq").is_empty());
    }

    #[test]
    fn states() {
        assert!(zones("michigan").contains(&America::Detroit));
        let tx = zones("texas");
        assert!(tx.contains(&America::Chicago) && tx.contains(&America::Denver));
        let indiana = zones("indiana");
        for id in [
            "America/Indiana/Indianapolis",
            "America/Chicago",
            "America/Indiana/Knox",
            "America/Indiana/Tell_City",
            "America/Indiana/Vincennes",
            "America/Indiana/Petersburg",
            "America/Indiana/Winamac",
            "America/Indiana/Marengo",
            "America/Indiana/Vevay",
        ] {
            let tz: Tz = id.parse().unwrap();
            assert!(indiana.contains(&tz), "{id}");
        }
    }

    #[test]
    fn country_aliases() {
        for (q, ids) in [
            (
                "mexico",
                &[
                    "America/Tijuana",
                    "America/Hermosillo",
                    "America/Cancun",
                    "America/Chihuahua",
                    "America/Monterrey",
                ][..],
            ),
            ("chile", &["America/Punta_Arenas", "Pacific/Easter"][..]),
            ("canada", &["America/Regina"][..]),
            (
                "australia",
                &["Australia/Hobart", "Australia/Lord_Howe"][..],
            ),
        ] {
            let found = zones(q);
            for id in ids {
                let tz: Tz = id.parse().unwrap();
                assert!(found.contains(&tz), "{q}: {id}");
            }
        }
    }

    #[test]
    fn ranking_exact_before_substring() {
        // "london" exact city beats e.g. "Londonderry"-style substrings.
        assert_eq!(zones("london").first(), Some(&Europe::London));
        assert!(search("asia").len() > 20);
    }

    #[test]
    fn list_rules() {
        let mut l = ZoneList::default();
        assert!(l.add(Asia::Kolkata, "Hyderabad").is_ok());
        assert_eq!(l.add(Asia::Kolkata, "Hyderabad"), Err(AddError::Duplicate));
        assert!(l.add(Asia::Kolkata, "Amma").is_ok());
        assert!(l.add(America::New_York, "  ").is_ok());
        assert_eq!(l.entries[2].label, "New York");
        assert_eq!(l.add(America::New_York, ""), Err(AddError::Duplicate));
        l.remove(99);
        assert_eq!(l.entries.len(), 3);
        while !l.entries.is_empty() {
            l.remove(0);
        }
        assert!(l.entries.is_empty());
    }
}
