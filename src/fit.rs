//! Deterministic desktop fit assessment. Amounts use the same gross basis on both sides.
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

pub const LEVELS: &[&str] = &["a1", "a2", "b1", "b2", "c1", "c2", "native"];
pub const GRADES: &[&str] = &["intern", "junior", "middle", "senior", "lead", "principal"];

#[derive(Debug, Clone, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct Conditions {
    pub months: Option<u32>,
    pub languages: Vec<Language>,
    pub location: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub country: String,
    pub work_format: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub remote_scope: Option<RemoteScope>,
    pub relocation: bool,
    pub salary: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub salary_min: Option<u32>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub salary_net: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub salary_basis_unknown: bool,
    pub currency: String,
    pub period: String,
    pub seniority: String,
}

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
pub enum RemoteScope {
    Worldwide,
    Restricted {
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        countries: Vec<String>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        cities: Vec<String>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        locations: Vec<String>,
    },
}

impl RemoteScope {
    pub fn validate(&self) -> Result<(), &'static str> {
        if let Self::Restricted {
            countries,
            cities,
            locations,
        } = self
            && ((countries.is_empty() && cities.is_empty() && locations.is_empty())
                || countries.len() > 250
                || cities.len() + locations.len() > 50
                || countries.iter().any(|code| {
                    code.len() != 2 || !code.bytes().all(|byte| byte.is_ascii_uppercase())
                })
                || cities.iter().chain(locations).any(|place| {
                    place.trim().is_empty()
                        || place.chars().count() > 300
                        || place.chars().any(char::is_control)
                }))
        {
            return Err(
                "Проверьте географию удалённой работы. / Check the eligible remote work locations.",
            );
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Language {
    pub code: String,
    pub level: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub certificate: String,
}

impl Conditions {
    pub fn validate(&self) -> Result<(), &'static str> {
        if let Some(scope) = &self.remote_scope {
            scope.validate()?;
        }
        if !self.seniority.is_empty() && !GRADES.contains(&self.seniority.as_str()) {
            return Err("Недопустимый грейд.");
        }
        let mut languages = HashSet::new();
        for lang in &self.languages {
            if lang.code.len() != 2
                || !lang.code.bytes().all(|c| c.is_ascii_lowercase())
                || (!lang.level.is_empty() && !LEVELS.contains(&lang.level.as_str()))
                || !languages.insert(&lang.code)
            {
                return Err("Проверьте язык и его уровень.");
            }
        }
        if !self.currency.is_empty()
            && (self.currency.len() != 3 || !self.currency.bytes().all(|c| c.is_ascii_uppercase()))
        {
            return Err("Введите трёхбуквенный код валюты.");
        }
        if !matches!(self.period.as_str(), "" | "hour" | "month" | "year") {
            return Err("Недопустимый период оплаты.");
        }
        if self
            .salary_min
            .zip(self.salary)
            .is_some_and(|(min, max)| min > max)
        {
            return Err(
                "Нижняя граница зарплаты должна быть не выше верхней. / The minimum salary cannot exceed the maximum.",
            );
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum WorkLocation {
    RelocationRequired,
    Unknown,
    CurrentLocation,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Assessment {
    pub overall: Option<u32>,
    pub skills: Option<u32>,
    pub experience: Option<u32>,
    pub language: Option<u32>,
    pub location: Option<u32>,
    pub work_location: WorkLocation,
    pub salary: Option<u32>,
    pub seniority: Option<u32>,
}

fn percentage(have: u64, need: u64) -> u32 {
    if have >= need {
        100
    } else {
        ((have * 100 + need / 2) / need) as u32
    }
}

fn rank(list: &[&str], value: &str) -> Option<usize> {
    list.iter().position(|&s| s == value)
}

fn language_score(candidate: &[Language], required: &[Language]) -> Option<u32> {
    let mut score = 0;
    for req in required {
        if let Some(have) = candidate.iter().find(|l| l.code == req.code) {
            if req.level.is_empty() {
                score += 100;
            } else if let Some(level) = rank(LEVELS, &have.level) {
                score += if level >= rank(LEVELS, &req.level)? {
                    100
                } else {
                    50
                };
            }
        }
    }
    (!required.is_empty()).then(|| percentage(score, required.len() as u64 * 100))
}

fn format_key(value: &str) -> Option<&'static str> {
    match value.trim().to_lowercase().as_str() {
        "remote" | "удалённо" | "удаленно" | "удалённый" | "удаленный" | "удалёнка" => {
            Some("remote")
        }
        "office" | "onsite" | "on-site" | "офис" | "в офисе" => Some("office"),
        "hybrid" | "гибрид" | "гибридный" => Some("hybrid"),
        _ => None,
    }
}

fn place_key(value: &str) -> String {
    value
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
        .replace('ё', "е")
}

fn city_match(
    candidate: &Conditions,
    options: impl IntoIterator<Item = impl AsRef<str>>,
) -> Option<WorkLocation> {
    let (city, qualifiers) = city_and_qualifiers(&candidate.location);
    let script = city_script(&city);
    options
        .into_iter()
        .filter_map(|option| {
            let (other_city, other_qualifiers) = city_and_qualifiers(option.as_ref());
            if other_city.is_empty() {
                return None;
            }
            let result = if city == other_city {
                let different_qualifiers = !qualifiers.is_empty()
                    && !other_qualifiers.is_empty()
                    && qualifiers != other_qualifiers;
                let different_country = other_qualifiers.len() == 2
                    && !candidate.country.is_empty()
                    && other_qualifiers != candidate.country.to_ascii_lowercase();
                if different_qualifiers || different_country {
                    WorkLocation::Unknown
                } else {
                    WorkLocation::CurrentLocation
                }
            } else if script.is_none()
                || script != city_script(&other_city)
                || qualifiers
                    .split(',')
                    .map(str::trim)
                    .any(|part| part == other_city)
            {
                WorkLocation::Unknown
            } else {
                WorkLocation::RelocationRequired
            };
            Some(result)
        })
        .max()
}

fn city_script(value: &str) -> Option<&'static str> {
    match value.chars().find(|ch| ch.is_alphabetic())? {
        'a'..='z' | '\u{00c0}'..='\u{024f}' => Some("latin"),
        '\u{0400}'..='\u{052f}' => Some("cyrillic"),
        _ => None,
    }
}

fn city_and_qualifiers(value: &str) -> (String, String) {
    let (city, qualifiers) = value.split_once(',').unwrap_or((value, ""));
    (place_key(city), place_key(qualifiers))
}

fn remote_location(candidate: &Conditions, scope: Option<&RemoteScope>) -> WorkLocation {
    let Some(scope) = scope else {
        return WorkLocation::Unknown;
    };
    let RemoteScope::Restricted {
        countries,
        cities,
        locations,
    } = scope
    else {
        return WorkLocation::CurrentLocation;
    };
    let country = (!countries.is_empty()).then(|| {
        if candidate.country.is_empty() {
            WorkLocation::Unknown
        } else if countries
            .iter()
            .any(|code| code.eq_ignore_ascii_case(&candidate.country))
        {
            WorkLocation::CurrentLocation
        } else {
            WorkLocation::RelocationRequired
        }
    });
    let city = city_match(candidate, cities);
    let place = place_key(&candidate.location);
    let region = (!locations.is_empty()).then(|| {
        if locations
            .iter()
            .map(|location| place_key(location))
            .any(|location| {
                location == place || place.split(',').map(str::trim).any(|part| part == location)
            })
        {
            WorkLocation::CurrentLocation
        } else {
            WorkLocation::Unknown
        }
    });
    [country, city, region]
        .into_iter()
        .flatten()
        .max()
        .unwrap_or(WorkLocation::Unknown)
}

fn work_location(candidate: &Conditions, vacancy: &Conditions) -> WorkLocation {
    match format_key(&vacancy.work_format) {
        Some("remote") => remote_location(candidate, vacancy.remote_scope.as_ref()),
        Some("office" | "hybrid") => {
            city_match(candidate, vacancy.location.split(';')).unwrap_or(WorkLocation::Unknown)
        }
        _ => WorkLocation::Unknown,
    }
}

fn location_score(
    candidate: &Conditions,
    vacancy: &Conditions,
    work_location: WorkLocation,
) -> Option<u32> {
    let offered = format_key(&vacancy.work_format)?;
    let mut known_preferences = false;
    let mut matches = false;
    let mut unknown = false;
    for preference in candidate.work_format.split([',', ';', '/']) {
        if let Some(key) = format_key(preference) {
            known_preferences = true;
            matches |= key == offered;
        } else if !preference.trim().is_empty() {
            unknown = true;
        }
    }
    if !matches {
        return (known_preferences && !unknown).then_some(0);
    }
    match work_location {
        WorkLocation::CurrentLocation => Some(100),
        WorkLocation::RelocationRequired => Some(if candidate.relocation { 50 } else { 0 }),
        WorkLocation::Unknown => None,
    }
}

pub fn assess(
    candidate: &Conditions,
    vacancy: &Conditions,
    covered_skills: u32,
    required_skills: u32,
) -> Assessment {
    let skills =
        (required_skills > 0).then(|| percentage(covered_skills.into(), required_skills.into()));
    let experience = candidate
        .months
        .zip(vacancy.months)
        .map(|(have, need)| percentage(have.into(), need.into()));
    let language = language_score(&candidate.languages, &vacancy.languages);
    let work_location = work_location(candidate, vacancy);
    let location = location_score(candidate, vacancy, work_location);
    let salary = candidate
        .salary
        .filter(|_| {
            !candidate.salary_basis_unknown
                && !vacancy.salary_basis_unknown
                && candidate.salary_net == vacancy.salary_net
                && !candidate.currency.is_empty()
                && candidate.currency == vacancy.currency
                && !candidate.period.is_empty()
                && candidate.period == vacancy.period
        })
        .and_then(|want| match vacancy.salary {
            Some(top) => Some(percentage(top.into(), want.into())),
            None => vacancy.salary_min.filter(|&min| min >= want).map(|_| 100),
        });
    let seniority = rank(GRADES, &candidate.seniority)
        .zip(rank(GRADES, &vacancy.seniority))
        .map(|(want, need)| match want.abs_diff(need) {
            0 => 100,
            1 => 50,
            _ => 0,
        });
    let (sum, weights) = [
        (skills, 40),
        (experience, 20),
        (language, 10),
        (location, 10),
        (salary, 10),
        (seniority, 10),
    ]
    .into_iter()
    .filter_map(|(score, weight)| Some((score? * weight, weight)))
    .fold((0u32, 0u32), |(sum, weights), (value, weight)| {
        (sum + value, weights + weight)
    });
    Assessment {
        overall: (weights > 0).then(|| (sum + weights / 2) / weights),
        skills,
        experience,
        language,
        location,
        work_location,
        salary,
        seniority,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn six_known_scores_follow_jobassist_weights_and_ranks() {
        let candidate: Conditions = serde_json::from_value(json!({"months":24,"languages":[{"code":"en","level":"b1"}],"workFormat":"Удалённо, гибрид","currency":"EUR","period":"month","salary":5000,"seniority":"middle"})).unwrap();
        let vacancy: Conditions = serde_json::from_value(json!({"months":48,"languages":[{"code":"en","level":"b2"}],"workFormat":"remote","remoteScope":{"kind":"worldwide"},"currency":"EUR","period":"month","salary":4000,"seniority":"senior"})).unwrap();
        let result = assess(&candidate, &vacancy, 1, 2);
        assert_eq!(
            [
                result.skills,
                result.experience,
                result.language,
                result.location,
                result.salary,
                result.seniority
            ],
            [Some(50), Some(50), Some(50), Some(100), Some(80), Some(50)]
        );
        assert_eq!(result.overall, Some(58));
    }

    #[test]
    fn unknown_conditions_are_visible_and_weights_renormalize() {
        let mut candidate = Conditions::default();
        let mut vacancy = Conditions::default();
        assert!(assess(&candidate, &vacancy, 0, 0).overall.is_none());
        candidate.months = Some(12);
        vacancy.months = Some(24);
        assert_eq!(assess(&candidate, &vacancy, 1, 1).overall, Some(83));
        candidate.salary = Some(100);
        vacancy.salary = Some(0);
        candidate.period = "year".into();
        vacancy.period = "year".into();
        assert_eq!(assess(&candidate, &vacancy, 0, 0).salary, None);
        candidate.currency = "USD".into();
        vacancy.currency = "EUR".into();
        assert_eq!(assess(&candidate, &vacancy, 0, 0).salary, None);
        vacancy.currency = candidate.currency.clone();
        vacancy.period = "month".into();
        assert_eq!(assess(&candidate, &vacancy, 0, 0).salary, None);
        vacancy.period = candidate.period.clone();
        assert_eq!(assess(&candidate, &vacancy, 0, 0).salary, Some(0));
        vacancy.salary_basis_unknown = true;
        assert_eq!(assess(&candidate, &vacancy, 0, 0).salary, None);
        vacancy.salary_basis_unknown = false;
        candidate.salary_net = true;
        assert_eq!(assess(&candidate, &vacancy, 0, 0).salary, None);
    }

    #[test]
    fn lower_bound_without_a_maximum_is_used_when_it_meets_the_minimum_pay() {
        let mut candidate = Conditions {
            currency: "RUB".into(),
            period: "month".into(),
            salary: Some(160_000),
            salary_net: true,
            ..Default::default()
        };
        let mut vacancy = Conditions {
            currency: "RUB".into(),
            period: "month".into(),
            salary_min: Some(150_000),
            salary_net: true,
            ..Default::default()
        };
        assert_eq!(assess(&candidate, &vacancy, 0, 0).salary, None);
        candidate.salary = Some(150_000);
        assert_eq!(assess(&candidate, &vacancy, 0, 0).salary, Some(100));
        vacancy.salary_net = false;
        assert_eq!(assess(&candidate, &vacancy, 0, 0).salary, None);
    }

    #[test]
    fn recording_evidence_cannot_reduce_overall_when_requirements_are_known() {
        let profile = Conditions {
            months: Some(12),
            ..Default::default()
        };
        let job = Conditions {
            months: Some(12),
            languages: vec![Language {
                code: "en".into(),
                level: "b2".into(),
                certificate: String::new(),
            }],
            ..Default::default()
        };
        let absent = assess(&profile, &job, 0, 4);
        let one = assess(&profile, &job, 1, 4);
        assert_eq!(absent.skills, Some(0));
        assert_eq!(absent.language, Some(0));
        assert_eq!(absent.overall, Some(29));
        assert_eq!(one.overall, Some(43));
    }

    #[test]
    fn office_location_uses_canonical_profile_and_relocation_preference() {
        let mut candidate = Conditions {
            work_format: "офис".into(),
            location: "Томск".into(),
            ..Default::default()
        };
        let mut vacancy = Conditions {
            work_format: "office".into(),
            ..Default::default()
        };
        assert_eq!(assess(&candidate, &vacancy, 0, 0).location, None);
        vacancy.location = "Новосибирск; ТОМСК, Россия".into();
        assert_eq!(assess(&candidate, &vacancy, 0, 0).location, Some(100));
        vacancy.location = "Омск".into();
        assert_eq!(assess(&candidate, &vacancy, 0, 0).location, Some(0));
        candidate.relocation = true;
        assert_eq!(assess(&candidate, &vacancy, 0, 0).location, Some(50));
        candidate.work_format = "by appointment".into();
        let result = assess(&candidate, &vacancy, 0, 0);
        assert_eq!(result.location, None);
        assert_eq!(result.work_location, WorkLocation::RelocationRequired);
        vacancy.work_format = "hybrid".into();
        candidate.location = "Омск, Россия".into();
        assert_eq!(
            work_location(&candidate, &vacancy),
            WorkLocation::CurrentLocation
        );
        candidate.location = "London, Ontario".into();
        vacancy.location = "London, UK".into();
        assert_eq!(work_location(&candidate, &vacancy), WorkLocation::Unknown);
        candidate.location = "Moscow".into();
        vacancy.location = "Москва, Россия".into();
        assert_eq!(work_location(&candidate, &vacancy), WorkLocation::Unknown);
    }

    #[test]
    fn remote_eligibility_distinguishes_worldwide_restricted_and_unspecified() {
        let mut candidate = Conditions {
            location: "Королёв, Московская область".into(),
            country: "RU".into(),
            work_format: "remote".into(),
            ..Default::default()
        };
        let mut vacancy = Conditions {
            location: "Berlin".into(),
            work_format: "remote".into(),
            ..Default::default()
        };
        let result = assess(&candidate, &vacancy, 0, 0);
        assert_eq!(result.work_location, WorkLocation::Unknown);
        assert_eq!(result.location, None);
        vacancy.remote_scope = Some(RemoteScope::Worldwide);
        assert_eq!(
            work_location(&candidate, &vacancy),
            WorkLocation::CurrentLocation
        );
        vacancy.remote_scope = Some(RemoteScope::Restricted {
            countries: vec!["DE".into()],
            cities: vec![],
            locations: vec![],
        });
        assert_eq!(
            work_location(&candidate, &vacancy),
            WorkLocation::RelocationRequired
        );
        candidate.country.clear();
        assert_eq!(work_location(&candidate, &vacancy), WorkLocation::Unknown);
        candidate.country = "DE".into();
        assert_eq!(
            work_location(&candidate, &vacancy),
            WorkLocation::CurrentLocation
        );
        vacancy.remote_scope = Some(RemoteScope::Restricted {
            countries: vec![],
            cities: vec![],
            locations: vec!["Bavaria".into()],
        });
        candidate.location = "Munich".into();
        assert_eq!(work_location(&candidate, &vacancy), WorkLocation::Unknown);
        vacancy.remote_scope = Some(RemoteScope::Restricted {
            countries: vec![],
            cities: vec!["Королев".into()],
            locations: vec![],
        });
        candidate.location = "Казань".into();
        assert_eq!(
            work_location(&candidate, &vacancy),
            WorkLocation::RelocationRequired
        );
        candidate.location = "Королёв, Московская область".into();
        assert_eq!(
            work_location(&candidate, &vacancy),
            WorkLocation::CurrentLocation
        );
    }
}
