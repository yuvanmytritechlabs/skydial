# Offline alias list

Many places people look for are not IANA zone names (Hyderabad, Seattle, Michigan). SkyDial ships a small
offline list in `src/aliases.rs` that maps such names to the IANA zone(s) that cover them. Search results
show the zone ID with the alias in brackets, for example `Asia/Kolkata (Hyderabad)`.

## How it is sourced
- Hand-curated, about 300 entries. No network access at build or run time.
- Zone targets come from the IANA `zone1970.tab` comments (which name the cities and regions each zone
  covers) and general geography. Nothing is generated or downloaded.
- A unit test checks that every target parses as a `chrono_tz::Tz`, so a typo cannot ship.

## What it covers
- Major Indian cities and all Indian states and union territories (all `Asia/Kolkata`).
- Major US cities and all 50 states plus DC and Puerto Rico.
- Canadian provinces and territories and a few large cities.
- Australian states, territories and major cities; New Zealand cities.
- UK nations and cities; a few countries and cities in Europe, Asia, Africa and South America whose
  common name differs from the IANA city (for example Bali, Beijing, Abu Dhabi).

## Accuracy
Approximate. States and provinces that span several zones list every zone they touch, even if only a
small area uses it. Some counties and towns observe a different zone from the rest of their state
(border areas, tribal lands). If a place is missing or wrong, search the IANA city name instead.

## States and provinces with more than one zone
- **US:** Alaska (Anchorage, Juneau, Sitka, Nome, Yakutat, Metlakatla, Adak), Florida (New York, Chicago),
  Idaho (Boise, Los Angeles), Indiana (Indianapolis, Chicago, Knox, Tell City, Vincennes, Petersburg,
  Winamac, Marengo, Vevay), Kansas (Chicago, Denver), Kentucky (Louisville, Monticello, Chicago),
  Michigan (Detroit, Menominee), Nebraska (Chicago, Denver), Nevada (Los Angeles, Denver),
  North Dakota (Chicago, Denver, Center, New Salem, Beulah), Oregon (Los Angeles, Boise),
  South Dakota (Chicago, Denver), Tennessee (Chicago, New York), Texas (Chicago, Denver).
- **Canada:** British Columbia (Vancouver, Dawson Creek, Fort Nelson, Creston), Newfoundland (St John's,
  Goose Bay), Nunavut (Iqaluit, Rankin Inlet, Cambridge Bay, Resolute), Ontario (Toronto, Winnipeg),
  Quebec (Toronto, Blanc-Sablon), Yukon (Whitehorse, Dawson).
- **Australia:** New South Wales (Sydney, Broken Hill).
- **Countries:** Canada, Australia, Russia, Brazil, Indonesia and Portugal list their main zones.
