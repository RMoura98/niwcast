//! City search from a list that ships with the app, so nothing typed here leaves the PC.
//! The list comes from GeoNames, see data/NOTICE.txt.
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Place {
    pub city: String,
    pub lat: f64,
    pub lon: f64,
    pub zone: String,
}

impl Place {
    pub fn valid(&self) -> bool {
        !self.city.trim().is_empty()
            && (-90.0..=90.0).contains(&self.lat)
            && (-180.0..=180.0).contains(&self.lon)
            && self.zone.parse::<chrono_tz::Tz>().is_ok()
    }
}

pub struct City {
    /// The line in the list. It is stable for one build, which is as long as a row lives.
    pub index: usize,
    pub region: String,
    pub place: Place,
}

static CITIES: &str = include_str!("../../data/cities.tsv");

fn parse(index: usize, line: &str) -> Option<City> {
    let mut f = line.split('\t');
    let city = f.next()?.to_string();
    let (state, country) = (f.next()?, f.next()?);
    let region = if state.is_empty() { country.into() } else { format!("{state}, {country}") };
    let place = Place { city, lat: f.next()?.parse().ok()?, lon: f.next()?.parse().ok()?, zone: f.next()?.into() };
    Some(City { index, region, place })
}

pub fn city(index: usize) -> Option<City> {
    parse(index, CITIES.lines().nth(index)?)
}

/// Lower case without accents, so `sao paulo` finds São Paulo.
fn fold(text: &str) -> String {
    text.chars()
        .flat_map(char::to_lowercase)
        .map(|c| match c {
            'à'..='å' | 'ā' | 'ă' | 'ą' => 'a',
            'ç' | 'ć' | 'č' => 'c',
            'è'..='ë' | 'ē' | 'ė' | 'ę' | 'ě' => 'e',
            'ì'..='ï' | 'ī' | 'ı' => 'i',
            'ñ' | 'ń' | 'ň' => 'n',
            'ò'..='ö' | 'ø' | 'ō' | 'ő' => 'o',
            'ù'..='ü' | 'ū' | 'ů' | 'ű' => 'u',
            'ý' | 'ÿ' => 'y',
            'ś' | 'š' | 'ş' | 'ș' => 's',
            'ź' | 'ż' | 'ž' => 'z',
            'ł' => 'l',
            'ğ' => 'g',
            'ř' => 'r',
            'ť' | 'ț' => 't',
            'ď' | 'đ' => 'd',
            c => c,
        })
        .collect()
}

/// Larger cities first, and those whose own name matches before those found by another name.
pub fn search(query: &str, limit: usize) -> Vec<City> {
    let query = fold(query.trim());
    let (name, region) = query.split_once(',').map_or((query.as_str(), ""), |(a, b)| (a.trim(), b.trim()));
    if name.is_empty() {
        return vec![];
    }
    let mut found: Vec<(u8, City)> = vec![];
    for (i, line) in CITIES.lines().enumerate() {
        let mut fields = line.split('\t');
        let own = fold(fields.next().unwrap_or_default());
        let area = fold(&fields.by_ref().take(2).collect::<Vec<_>>().join(" "));
        let rank = if own == name {
            0
        } else if own.starts_with(name) {
            1
        } else if fields.last().is_some_and(|also| fold(also).split(' ').any(|a| a.starts_with(name))) {
            2
        } else if own.split([' ', '-']).any(|w| w.starts_with(name)) {
            3
        } else {
            continue;
        };
        if area.split(' ').any(|w| w.starts_with(region)) {
            found.extend(parse(i, line).map(|c| (rank, c)));
        }
    }
    found.sort_by_key(|(rank, c)| (*rank, c.index));
    found.into_iter().take(limit).map(|(_, c)| c).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_line_is_a_valid_place() {
        let mut n = 0;
        for (i, line) in CITIES.lines().enumerate() {
            assert!(parse(i, line).is_some_and(|c| c.place.valid()), "{line}");
            n += 1;
        }
        assert!(n > 10_000);
    }

    #[test]
    fn finding_cities() {
        let first = |q: &str| search(q, 5).into_iter().next().map(|c| (c.place.city, c.place.zone)).unwrap();
        assert_eq!(first("london"), ("London".into(), "Europe/London".into()));
        assert_eq!(first("london, can").1, "America/Toronto");
        assert_eq!(first("sao paulo").0, "São Paulo");
        assert_eq!(first("lisb").0, "Lisbon");
        assert_eq!(first("lisboa").0, "Lisbon");
        assert!(search("", 5).is_empty() && search("zzzzzz", 5).is_empty());
        assert!(city(usize::MAX).is_none());
    }
}
