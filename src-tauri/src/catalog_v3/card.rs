//! Public vacancy snapshot. Mirrored in CareerAssist/src-tauri/src/catalog_v3.
//! Only the listed vacancy fields can cross the wire. No candidate data.
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Card {
    pub source: String,
    pub url: String,
    pub title: String,
    pub company: String,
    pub description: String,
    pub skills: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub published_at: Option<String>,
    #[serde(default)]
    pub details: Details,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct Details {
    pub location: String,
    pub work_format: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub remote_scope: Option<RemoteScope>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub employment_type: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub salary_min: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub salary: Option<u32>,
    pub salary_net: bool,
    pub salary_basis_unknown: bool,
    pub currency: String,
    pub period: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub months: Option<u32>,
    pub seniority: String,
    pub languages: Vec<Language>,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Language {
    pub code: String,
    pub level: String,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
pub enum RemoteScope {
    Worldwide {},
    Restricted {
        #[serde(default)]
        countries: Vec<String>,
        #[serde(default)]
        cities: Vec<String>,
        #[serde(default)]
        locations: Vec<String>,
    },
}

fn single_line(value: &str, max: usize) -> bool {
    value.chars().count() <= max && !value.chars().any(char::is_control)
}

fn valid_day(day: &str) -> bool {
    if day.len() != 10
        || !day.bytes().enumerate().all(|(i, b)| match i {
            4 | 7 => b == b'-',
            _ => b.is_ascii_digit(),
        })
    {
        return false;
    }
    let year = day[..4].parse::<u32>().unwrap_or_default();
    let leap = year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400));
    let days = match &day[5..7] {
        "02" => {
            if leap {
                29
            } else {
                28
            }
        }
        "04" | "06" | "09" | "11" => 30,
        "01" | "03" | "05" | "07" | "08" | "10" | "12" => 31,
        _ => return false,
    };
    year > 0
        && day[8..]
            .parse::<u32>()
            .is_ok_and(|n| (1..=days).contains(&n))
}

impl RemoteScope {
    fn valid(&self) -> bool {
        match self {
            Self::Worldwide {} => true,
            Self::Restricted {
                countries,
                cities,
                locations,
            } => {
                !(countries.is_empty() && cities.is_empty() && locations.is_empty())
                    && countries.len() <= 250
                    && cities.len() + locations.len() <= 50
                    && countries
                        .iter()
                        .all(|s| s.len() == 2 && s.bytes().all(|b| b.is_ascii_uppercase()))
                    && cities
                        .iter()
                        .chain(locations)
                        .all(|s| !s.trim().is_empty() && single_line(s, 300))
            }
        }
    }
}

impl Details {
    fn valid(&self) -> bool {
        let mut seen = std::collections::HashSet::new();
        single_line(&self.location, 300)
            && matches!(
                self.work_format.as_str(),
                "" | "office" | "remote" | "hybrid"
            )
            && self.remote_scope.as_ref().is_none_or(RemoteScope::valid)
            && matches!(
                self.employment_type.as_deref(),
                None | Some("fullTime" | "partTime" | "internship")
            )
            && self
                .salary_min
                .zip(self.salary)
                .is_none_or(|(min, max)| min <= max)
            && (self.currency.is_empty()
                || (self.currency.len() == 3
                    && self.currency.bytes().all(|b| b.is_ascii_uppercase())))
            && matches!(self.period.as_str(), "" | "hour" | "month" | "year")
            && matches!(
                self.seniority.as_str(),
                "" | "intern" | "junior" | "middle" | "senior" | "lead" | "principal"
            )
            && self.languages.len() <= 50
            && self.languages.iter().all(|l| {
                l.code.len() == 2
                    && l.code.bytes().all(|b| b.is_ascii_lowercase())
                    && seen.insert(&l.code)
                    && matches!(
                        l.level.as_str(),
                        "" | "a1" | "a2" | "b1" | "b2" | "c1" | "c2" | "native"
                    )
            })
    }
}

impl Card {
    pub fn valid(&self) -> bool {
        super::sources::public_link(&self.url)
            .is_some_and(|(source, url)| self.source == source && self.url == url)
            && !self.title.trim().is_empty()
            && single_line(&self.title, 200)
            && single_line(&self.company, 200)
            && !self.description.trim().is_empty()
            && self.description.chars().count() <= 20000
            && !self
                .description
                .chars()
                .any(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t'))
            && self.skills.len() <= 50
            && self
                .skills
                .iter()
                .all(|s| !s.trim().is_empty() && single_line(s, 80))
            && self.published_at.as_deref().is_none_or(valid_day)
            && self.details.valid()
            && serde_json::to_vec(self).is_ok_and(|bytes| bytes.len() <= 65536)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_and_required_fields() {
        assert!(valid_day("2024-02-29"));
        for invalid in [
            "2025-02-29",
            "2025-11-31",
            "2025-12-00",
            "2025-01-01T00:00",
            "0000-01-01",
        ] {
            assert!(!valid_day(invalid));
        }
        let mut card = Card {
            source: "hh".into(),
            url: "https://hh.ru/vacancy/42".into(),
            title: "Engineer".into(),
            description: "Build tools".into(),
            ..Card::default()
        };
        assert!(card.valid());
        card.details.salary_min = Some(2);
        card.details.salary = Some(1);
        assert!(!card.valid());
        card.details = Details::default();
        card.description.clear();
        assert!(!card.valid());
    }
}
