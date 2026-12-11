use super::{Result, validate_date};
use careerassist::fit::GRADES;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct ProfileDetails {
    pub(in crate::store) family_name: String,
    pub(in crate::store) country: String,
    writing_form: String,
    employment: Vec<String>,
    search_countries: Vec<String>,
    visa_status: String,
    desired_salary: Option<u32>,
    pub(in crate::store) positions: Vec<Position>,
    pub(in crate::store) contacts: Vec<Contact>,
    pub(in crate::store) education: Vec<Education>,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(in crate::store) struct Position {
    pub(in crate::store) title: String,
    #[serde(default)]
    pub(in crate::store) level: String,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(in crate::store) struct Contact {
    pub(in crate::store) kind: String,
    pub(in crate::store) value: String,
    #[serde(default)]
    pub(in crate::store) primary: bool,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(in crate::store) struct Education {
    institution: String,
    #[serde(default)]
    degree: String,
    #[serde(default)]
    specialty: String,
    #[serde(default)]
    start_date: String,
    #[serde(default)]
    end_date: String,
}

fn country_code(value: &str) -> bool {
    value.len() == 2 && value.bytes().all(|c| c.is_ascii_uppercase())
}

impl ProfileDetails {
    pub(in crate::store) fn is_empty(&self) -> bool {
        self == &Self::default()
    }

    pub(crate) fn validate(&self) -> Result<()> {
        if !self.country.is_empty() && !country_code(&self.country) {
            return Err(
                "Введите двухбуквенный код страны / Enter a two-letter country code.".into(),
            );
        }
        let mut seen = HashSet::new();
        if self
            .search_countries
            .iter()
            .any(|code| !country_code(code) || !seen.insert(code))
        {
            return Err("Проверьте коды стран поиска / Check the search country codes.".into());
        }
        if !matches!(
            self.writing_form.as_str(),
            "" | "masculine" | "feminine" | "neutral"
        ) {
            return Err("Проверьте форму обращения / Check the writing preference.".into());
        }
        let mut seen = HashSet::new();
        for kind in &self.employment {
            if !matches!(
                kind.as_str(),
                "fullTime" | "partTime" | "contract" | "freelance" | "internship"
            ) || !seen.insert(kind)
            {
                return Err("Проверьте виды занятости / Check employment types.".into());
            }
        }
        for role in &self.positions {
            if role.title.trim().is_empty()
                || (!role.level.is_empty() && !GRADES.contains(&role.level.as_str()))
            {
                return Err(
                    "Проверьте название и уровень должности / Check the position title and level."
                        .into(),
                );
            }
        }
        for contact in &self.contacts {
            if contact.value.trim().is_empty()
                || !matches!(
                    contact.kind.as_str(),
                    "telegram" | "linkedin" | "github" | "email" | "phone" | "website" | "other"
                )
            {
                return Err(
                    "Укажите тип и значение контакта / Enter a contact type and value.".into(),
                );
            }
        }
        if self.contacts.iter().filter(|c| c.primary).count() > 1 {
            return Err("Выберите один основной контакт / Choose one primary contact.".into());
        }
        for school in &self.education {
            if school.institution.trim().is_empty() {
                return Err("Введите учебное заведение / Enter the institution name.".into());
            }
            for date in [&school.start_date, &school.end_date] {
                if !date.is_empty() {
                    validate_date(date)?;
                }
            }
            if !school.end_date.is_empty() && school.end_date < school.start_date {
                return Err(
                    "Учёба заканчивается раньше начала / End date precedes start date.".into(),
                );
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::{self, backup, fit, workspace};
    use serde_json::json;
    use std::path::Path;

    #[test]
    fn rich_profile_and_fit_share_one_save_and_survive_restore() {
        let mut db = store::open(Path::new(":memory:")).unwrap();
        let profile: workspace::Profile = serde_json::from_value(json!({
            "name":"Sam", "role":"Analyst", "location":"Lyon", "workFormat":"remote",
            "summary":"Research", "skills":["SQL"], "details":{
                "familyName":"Example", "country":"FR", "writingForm":"neutral",
                "employment":["fullTime","contract"], "searchCountries":["DE","NL"],
                "visaStatus":"Example permit", "desiredSalary":3000,
                "positions":[{"title":"Analyst","level":"middle"},{"title":"Researcher","level":""}],
                "contacts":[{"kind":"email","value":"sample@example.org","primary":true}],
                "education":[{"institution":"Example Institute","degree":"BA","specialty":"History",
                              "startDate":"2010-09-01","endDate":"2014-06-01"}]
            }
        })).unwrap();
        let conditions: fit::Conditions = serde_json::from_value(json!({
            "months":65, "languages":[{"code":"en","level":"b2","certificate":"Example certificate"}],
            "salary":2000, "currency":"EUR", "period":"month", "salaryNet":true, "relocation":true
        })).unwrap();
        workspace::save_profile_with_conditions(&mut db, profile, Some(&conditions)).unwrap();
        let profile = workspace::get_profile(&db).unwrap();
        let copy = backup::export(&mut db).unwrap();
        let mut restored = store::open(Path::new(":memory:")).unwrap();
        backup::restore(&mut restored, &copy).unwrap();
        assert_eq!(workspace::get_profile(&restored).unwrap(), profile);
        assert_eq!(fit::profile_conditions(&restored).unwrap(), conditions);

        let mut invalid = workspace::get_profile(&restored).unwrap();
        invalid.name = "Changed".into();
        let invalid_currency = fit::Conditions {
            currency: "X".into(),
            ..conditions.clone()
        };
        assert!(
            workspace::save_profile_with_conditions(
                &mut restored,
                invalid,
                Some(&invalid_currency)
            )
            .is_err()
        );
        assert_eq!(workspace::get_profile(&restored).unwrap(), profile);
        assert_eq!(fit::profile_conditions(&restored).unwrap(), conditions);
    }

    #[test]
    fn legacy_edits_preserve_details_and_an_explicit_empty_object_clears_them() {
        let mut db = store::open(Path::new(":memory:")).unwrap();
        let mut item = json!({"name":"Sam","role":"","location":"","workFormat":"","summary":"","skills":[],
            "details":{"familyName":"Example"}});
        workspace::save_profile(&mut db, serde_json::from_value(item.clone()).unwrap()).unwrap();
        item.as_object_mut().unwrap().remove("details");
        item["name"] = json!("Updated");
        workspace::save_profile(&mut db, serde_json::from_value(item.clone()).unwrap()).unwrap();
        let updated = workspace::get_profile(&db).unwrap();
        assert_eq!(updated.name, "Updated");
        assert_eq!(updated.details.unwrap().family_name, "Example");
        item["details"] = json!({});
        workspace::save_profile(&mut db, serde_json::from_value(item).unwrap()).unwrap();
        assert!(workspace::get_profile(&db).unwrap().details.is_none());
    }

    #[test]
    fn incomplete_rows_and_invalid_codes_or_dates_are_rejected() {
        for invalid in [
            json!({"contacts":[{"kind":"email","value":" ","primary":false}]}),
            json!({"contacts":[{"kind":"email","value":"a","primary":true},{"kind":"phone","value":"b","primary":true}]}),
            json!({"education":[{"institution":"College","degree":"","specialty":"","startDate":"2018-02-30","endDate":""}]}),
            json!({"education":[{"institution":"College","degree":"","specialty":"","startDate":"2019-01-01","endDate":"2018-01-01"}]}),
            json!({"positions":[{"title":"","level":"middle"}]}),
            json!({"country":"123"}),
            json!({"searchCountries":["DE","DE"]}),
        ] {
            assert!(
                serde_json::from_value::<ProfileDetails>(invalid)
                    .unwrap()
                    .validate()
                    .is_err()
            );
        }
    }
}
