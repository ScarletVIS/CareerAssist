//! Local eligibility checks for scheduled applications, before reserving quota.
use super::{Result, intake::Draft};
use careerassist::fit::{Conditions, assess};
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Filters {
    pub min_match: i64,
    pub key_skills: Vec<String>,
    pub exclude: Vec<String>,
    // Existing rules approved only profile fields and the vacancy.
    #[serde(default)]
    pub include_cases: bool,
}

pub(super) fn normalize(value: &str) -> String {
    value
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

// Avoid matching Go in Mongo, Java in JavaScript, or C in C++ and C#.
fn mentions(text: &str, term: &str) -> bool {
    text.match_indices(term).any(|(start, _)| {
        !text[..start].ends_with(char::is_alphanumeric)
            && !text[start + term.len()..]
                .starts_with(|c: char| c.is_alphanumeric() || matches!(c, '+' | '#'))
    })
}

impl Filters {
    pub(crate) fn validate(&self) -> Result<()> {
        if !(0..=100).contains(&self.min_match) {
            return Err(
                "Укажите совпадение от 0 до 100%. / Set the match threshold from 0 to 100%.".into(),
            );
        }
        for terms in [&self.key_skills, &self.exclude] {
            if terms.len() > 50
                || terms.iter().any(|term| {
                    term.trim().is_empty()
                        || term.chars().count() > 100
                        || term.chars().any(char::is_control)
                })
            {
                return Err("В каждом списке допустимо до 50 непустых фраз по 100 символов. / Each list allows up to 50 nonempty phrases of up to 100 characters each.".into());
            }
        }
        Ok(())
    }

    pub(crate) fn rejection(&self, conn: &Connection, draft: &Draft) -> Result<Option<String>> {
        self.validate()?;
        if self.min_match == 0 && self.key_skills.is_empty() && self.exclude.is_empty() {
            return Ok(None);
        }

        let mut required: HashSet<_> = draft
            .skills
            .iter()
            .map(|s| normalize(s))
            .filter(|s| !s.is_empty())
            .collect();
        let (title, description) = if draft.url.starts_with("https://t.me/") {
            // The channel collector copies the first 160 characters into the
            // title. That copy may end halfway through a hidden link target.
            let title = if draft.description.starts_with(&draft.title) {
                String::new()
            } else {
                normalize(&crate::telegram::details::visible_text(&draft.title))
            };
            (
                title,
                normalize(&crate::telegram::details::visible_text(&draft.description)),
            )
        } else {
            (normalize(&draft.title), normalize(&draft.description))
        };
        let company = normalize(&draft.company);
        let in_post = |term: &str| mentions(&title, term) || mentions(&description, term);
        for phrase in &self.exclude {
            let term = normalize(phrase);
            if in_post(&term)
                || mentions(&company, &term)
                || required.iter().any(|s| mentions(s, &term))
            {
                return Ok(Some(format!(
                    "Исключённая фраза «{phrase}». / Excluded phrase “{phrase}”."
                )));
            }
        }
        for skill in &self.key_skills {
            let term = normalize(skill);
            if !required.contains(&term) && !in_post(&term) {
                return Ok(Some(format!(
                    "Нет обязательного навыка «{skill}». / Missing required skill “{skill}”."
                )));
            }
        }
        if self.min_match == 0 {
            return Ok(None);
        }

        // Telegram and some hh.ru listings have no structured requirements.
        // Include known but uncovered skills too, so the denominator isn't
        // limited to what the candidate already knows.
        if required.is_empty() {
            required.extend(self.key_skills.iter().map(|s| normalize(s)));
            let mut dictionary = conn.prepare_cached("SELECT normalized FROM skill")?;
            for row in dictionary.query_map([], |r| r.get::<_, String>(0))? {
                let skill = row?;
                if in_post(&skill) {
                    required.insert(skill);
                }
            }
        }
        if required.is_empty() {
            return Ok(Some(
                "Не удалось определить навыки вакансии. / Could not identify any required skills."
                    .into(),
            ));
        }

        // Same sources of skill coverage as fit::vacancy_inputs, including
        // cases, workplaces and projects but not standalone achievements.
        let covered: u32 = conn.query_row(
            "SELECT count(*) FROM skill s WHERE s.normalized IN (SELECT value FROM json_each(?1))
             AND (EXISTS (SELECT 1 FROM profile_skill p WHERE p.skill_id=s.id)
               OR EXISTS (SELECT 1 FROM story_skill st WHERE st.skill_id=s.id)
               OR EXISTS (SELECT 1 FROM experience_skill es JOIN experience_entry e ON e.id=es.entry_id
                          WHERE es.skill_id=s.id AND e.kind IN ('workplace','project')))",
            [serde_json::to_string(&required)?], |row| row.get(0),
        )?;
        let empty = Conditions::default();
        let score = assess(&empty, &empty, covered, required.len().try_into()?)
            .skills
            .unwrap_or(0);
        let min = self.min_match;
        Ok((i64::from(score) < min).then(|| format!(
            "Совпадение навыков {score}% ниже порога {min}%. / Skill match of {score}% is below {min}%."
        )))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::{self, workspace};
    use serde_json::json;
    use std::path::Path;

    fn draft(description: &str) -> Draft {
        serde_json::from_value(json!({
            "title": "Инженер", "company": "Example", "skills": [], "description": description,
            "url": "https://t.me/example/123"
        }))
        .unwrap()
    }

    #[test]
    fn old_rules_do_not_require_skills_and_invalid_filters_are_rejected() {
        let conn = Connection::open_in_memory().unwrap();
        let filters = serde_json::from_str::<Filters>("{}").unwrap();
        assert!(!filters.include_cases);
        assert!(filters.rejection(&conn, &draft("")).unwrap().is_none());
        for data in [
            json!({"minMatch": -1}),
            json!({"minMatch": 101}),
            json!({"keySkills": ["  "]}),
            json!({"exclude": ["a\nb"]}),
            json!({"exclude": ["я".repeat(101)]}),
            json!({"keySkills": vec!["x"; 51]}),
        ] {
            assert!(
                serde_json::from_value::<Filters>(data)
                    .unwrap()
                    .validate()
                    .is_err()
            );
        }
        assert!(serde_json::from_str::<Filters>(r#"{"minimum":60}"#).is_err());
    }

    #[test]
    fn all_keys_must_match_visible_words_and_any_exclusion_wins() {
        let conn = Connection::open_in_memory().unwrap();
        let mut filters = Filters {
            key_skills: vec!["Go".into(), "SQL".into(), "анализ данных".into()],
            exclude: vec!["Java".into(), "C".into()],
            ..Default::default()
        };
        let mut post =
            draft("Mongo, JavaScript, C++, C#, Анализ   данных ⟨https://example.org/go⟩");
        post.title = post.description.trim_end_matches('⟩').to_owned();
        post.skills.push("sql".into());
        assert!(
            filters
                .rejection(&conn, &post)
                .unwrap()
                .unwrap()
                .contains("Go")
        );
        post.title = "GO-разработчик".into();
        assert!(filters.rejection(&conn, &post).unwrap().is_none());
        filters.exclude.push("example".into());
        assert!(filters.rejection(&conn, &post).unwrap().is_some());
        filters.exclude = vec!["SQL".into()];
        assert!(filters.rejection(&conn, &post).unwrap().is_some());
    }

    #[test]
    fn coverage_uses_the_profile_and_experience_and_falls_back_to_local_vocabulary() {
        let mut conn = store::open(Path::new(":memory:")).unwrap();
        workspace::save_profile(
            &mut conn,
            workspace::Profile {
                skills: vec!["SQL".into()],
                ..Default::default()
            },
        )
        .unwrap();
        for item in [
            json!({"kind":"project","title":"Data","skills":["Rust"]}),
            json!({"kind":"achievement","title":"Practice","skills":["Python"]}),
        ] {
            store::experience::save(&mut conn, serde_json::from_value(item).unwrap()).unwrap();
        }
        let mut filters = Filters {
            min_match: 67,
            ..Default::default()
        };
        let mut post = draft("Rust + SQL, Python");
        assert!(filters.rejection(&conn, &post).unwrap().is_none());
        filters.min_match = 68;
        assert!(
            filters
                .rejection(&conn, &post)
                .unwrap()
                .unwrap()
                .contains("67%")
        );
        post.skills = vec!["Rust".into(), "rust".into(), "Unknown".into()];
        assert!(
            filters
                .rejection(&conn, &post)
                .unwrap()
                .unwrap()
                .contains("50%")
        );
        assert!(
            filters
                .rejection(&conn, &draft("No requirements"))
                .unwrap()
                .is_some()
        );
        filters.key_skills = vec!["Unknown".into()];
        assert!(
            filters
                .rejection(&conn, &draft("SQL, Unknown"))
                .unwrap()
                .unwrap()
                .contains("50%")
        );
    }
}
