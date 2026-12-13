use crate::store::{Result, experience_chat::Clarification};
use rusqlite::Connection;
use serde::Serialize;

const MAX_FIELD_CHARS: usize = 160;

#[derive(Default, Serialize)]
pub(crate) struct SavedContext {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) workplace: Option<SavedWorkplace>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) project: Option<SavedProject>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SavedWorkplace {
    pub(crate) company: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) job_title: Option<String>,
}

#[derive(Serialize)]
pub(crate) struct SavedProject {
    pub(crate) title: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) role: Option<String>,
}

struct WorkplaceRow {
    id: i64,
    company: String,
    title: String,
}

struct ProjectRow {
    title: String,
    role: String,
    owner: Option<i64>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mention {
    Absent,
    Negated,
    Named,
    Specific,
}

impl Mention {
    fn is_positive(self) -> bool {
        matches!(self, Self::Named | Self::Specific)
    }
}

#[derive(Clone, Copy)]
enum NameKind {
    Employer,
    Project,
    Position,
}

fn words(text: &str) -> Vec<String> {
    text.split(|ch: char| !ch.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(|word| word.to_lowercase().replace('ё', "е"))
        .collect()
}

struct UserTurn {
    words: Vec<String>,
    quoted: Vec<Vec<String>>,
    answers_company_question: bool,
    names_employer: bool,
}

impl UserTurn {
    fn from_text(text: &str, answers_company_question: bool) -> Self {
        Self {
            words: words(text),
            quoted: text
                .split(['"', '«', '»', '“', '”'])
                .skip(1)
                .step_by(2)
                .map(words)
                .collect(),
            answers_company_question,
            names_employer: answers_company_question || names_employer(text),
        }
    }
}

fn names_employer(text: &str) -> bool {
    text.match_indices([':', '—', '–']).any(|(at, marker)| {
        let previous = text[..at]
            .trim_end()
            .rsplit(|ch: char| !ch.is_alphanumeric())
            .next();
        let trailing = text[at + marker.len()..].trim_start();
        !trailing.is_empty()
            && previous.is_some_and(|word| {
                matches!(
                    word.to_lowercase().as_str(),
                    "компания" | "работодатель" | "company" | "employer"
                )
            })
    })
}

fn is_company_question(question: &str) -> bool {
    let question = question.trim_start().to_lowercase();
    [
        "какая компания",
        "какой работодатель",
        "как называлась компания",
        "кто был работодателем",
        "в какой компании",
        "which company",
        "which employer",
        "what company",
        "what employer",
        "who was your employer",
    ]
    .iter()
    .any(|prefix| question.starts_with(prefix))
}

fn name_mention(turns: &[UserTurn], name: &[String], kind: NameKind) -> Mention {
    if name.is_empty() {
        return Mention::Absent;
    }
    let mut incidental = false;
    for turn in turns.iter().rev() {
        for (at, phrase) in turn.words.windows(name.len()).enumerate().rev() {
            if phrase != name {
                continue;
            }
            let before = &turn.words[..at];
            let preceding = before.iter().rev().take(6).find(|word| {
                !matches!(
                    word.as_str(),
                    "at" | "for"
                        | "in"
                        | "as"
                        | "by"
                        | "the"
                        | "project"
                        | "work"
                        | "worked"
                        | "employed"
                        | "работал"
                        | "работала"
                        | "работали"
                        | "работаю"
                        | "был"
                        | "была"
                        | "в"
                        | "у"
                        | "из"
                        | "на"
                        | "проект"
                        | "проекте"
                        | "проектом"
                        | "компания"
                        | "компании"
                        | "работодатель"
                        | "employer"
                        | "company"
                )
            });
            if preceding.is_some_and(|word| matches!(word.as_str(), "not" | "не")) {
                return Mention::Negated;
            }
            let specific = match kind {
                NameKind::Employer => {
                    employer_cue(before) || turn.answers_company_question && turn.words == name
                }
                NameKind::Project => {
                    before.last().is_some_and(|word| {
                        matches!(
                            word.as_str(),
                            "project" | "проект" | "проекта" | "проекте" | "проектом"
                        )
                    }) || turn
                        .words
                        .get(at + name.len())
                        .is_some_and(|word| word == "project")
                        || turn.quoted.iter().any(|quote| quote == name)
                }
                NameKind::Position => false,
            };
            if specific {
                return Mention::Specific;
            }
            incidental = true;
        }
    }
    if incidental {
        Mention::Named
    } else {
        Mention::Absent
    }
}

fn employer_cue(before: &[String]) -> bool {
    let mut preceding = before.iter().rev().map(String::as_str);
    matches!(
        (preceding.next(), preceding.next()),
        (
            Some(
                "at" | "company"
                    | "employer"
                    | "компания"
                    | "компании"
                    | "работодатель"
                    | "работодателя"
            ),
            _
        ) | (Some("for" | "by"), Some("work" | "worked" | "employed"))
            | (
                Some("в" | "у" | "на"),
                Some("работал" | "работала" | "работали" | "работаю")
            )
    )
}

fn names_another_employer(turns: &[UserTurn], employer: &[String], candidate: &[String]) -> bool {
    if candidate.is_empty() || candidate == employer {
        return false;
    }
    turns.iter().any(|turn| {
        turn.words
            .windows(employer.len() + 1 + candidate.len())
            .any(|span| {
                span.starts_with(employer)
                    && matches!(span[employer.len()].as_str(), "и" | "and")
                    && span.ends_with(candidate)
            })
    })
}

fn safe_field(value: &str) -> Option<&str> {
    let value = value.trim();
    (!value.is_empty()
        && value.chars().take(MAX_FIELD_CHARS + 1).count() <= MAX_FIELD_CHARS
        && !value.chars().any(char::is_control))
    .then_some(value)
}

fn known_role<'a>(turns: &[UserTurn], value: &'a str) -> Option<&'a str> {
    safe_field(value)
        .filter(|role| name_mention(turns, &words(role), NameKind::Position) != Mention::Negated)
}

pub(crate) fn lookup(
    conn: &Connection,
    text: &str,
    clarifications: &[Clarification],
) -> Result<SavedContext> {
    let turns: Vec<_> = std::iter::once(UserTurn::from_text(text, false))
        .chain(
            clarifications
                .iter()
                .filter(|entry| !entry.from_experience)
                .map(|entry| {
                    UserTurn::from_text(&entry.answer, is_company_question(&entry.question))
                }),
        )
        .filter(|turn| !turn.words.is_empty())
        .collect();
    if turns.is_empty() {
        return Ok(SavedContext::default());
    }

    // Pull only the fields needed to recognize a company, position, and project.
    let mut workplace_rows = conn.prepare(
        "SELECT id,company,title FROM experience_entry WHERE kind='workplace' ORDER BY id",
    )?;
    let workplaces = workplace_rows
        .query_map([], |row| {
            Ok(WorkplaceRow {
                id: row.get(0)?,
                company: row.get(1)?,
                title: row.get(2)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let mut project_rows = conn.prepare(
        "SELECT title,role,workplace_id FROM experience_entry WHERE kind='project' ORDER BY id",
    )?;
    let projects = project_rows
        .query_map([], |row| {
            Ok(ProjectRow {
                title: row.get(0)?,
                role: row.get(1)?,
                owner: row.get(2)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(resolve(&turns, &workplaces, &projects))
}

fn question_key(text: &str) -> String {
    text.trim()
        .trim_end_matches(['?', '？'])
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

pub(crate) fn job_title_answer<'a>(question: &str, saved: &'a SavedContext) -> Option<&'a str> {
    let workplace = saved.workplace.as_ref()?;
    let title = workplace.job_title.as_deref()?;
    let company = question_key(&workplace.company);
    let question = question_key(question);
    let refers_to_company = |rest: &str| {
        [" в компании ", " в ", " at the company ", " at "]
            .iter()
            .any(|prefix| {
                rest.strip_prefix(prefix).is_some_and(|name| {
                    name.trim_matches(['"', '«', '»', '“', '”']).trim() == company
                })
            })
    };
    let is_title_question = [
        "как называлась ваша должность",
        "как называлась должность",
        "какая у вас должность",
        "какая у вас была должность",
        "какая была ваша должность",
        "какая была должность",
        "какую должность вы занимали",
        "на какой должности вы работали",
        "what was your job title",
        "what was your position",
        "what position did you hold",
    ]
    .iter()
    .filter_map(|prefix| question.strip_prefix(prefix))
    .any(|rest| rest.is_empty() || refers_to_company(rest));
    let is_company_role_question = [
        "какая у вас была роль",
        "какая была ваша роль",
        "какую роль вы занимали",
        "what was your role",
    ]
    .iter()
    .filter_map(|prefix| question.strip_prefix(prefix))
    .any(refers_to_company);
    (is_title_question || is_company_role_question).then_some(title)
}

fn resolve(
    turns: &[UserTurn],
    workplaces: &[WorkplaceRow],
    projects: &[ProjectRow],
) -> SavedContext {
    let latest_claim = turns.iter().rposition(|turn| turn.names_employer);
    let employer_turns = &turns[latest_claim.unwrap_or_default()..];
    let named_workplaces: Vec<_> = workplaces
        .iter()
        .filter_map(|row| {
            let company = safe_field(&row.company)?;
            let name = words(company);
            (name_mention(employer_turns, &name, NameKind::Employer) == Mention::Specific)
                .then_some((row, name))
        })
        .collect();
    let named_employer = named_workplaces.first();
    if let Some((_, first_name)) = named_employer
        && (named_workplaces.iter().any(|(_, name)| name != first_name)
            || workplaces.iter().any(|row| {
                names_another_employer(employer_turns, first_name, &words(&row.company))
            }))
    {
        // A conversation can mention separate employers. Do not supply a title for the wrong one.
        return SavedContext::default();
    }
    if let Some(index) = latest_claim
        && named_workplaces.iter().all(|(_, name)| {
            name_mention(
                std::slice::from_ref(&turns[index]),
                name,
                NameKind::Employer,
            ) != Mention::Specific
        })
    {
        // The user named an employer we could not match. An earlier company or project mention
        // must not supply the role in that case.
        return SavedContext::default();
    }

    let owner = |project: &ProjectRow| {
        project
            .owner
            .and_then(|id| workplaces.iter().find(|row| row.id == id))
    };
    let mut matching_projects = projects.iter().filter(|project| {
        let Some(title) = safe_field(&project.title) else {
            return false;
        };
        let mention = name_mention(turns, &words(title), NameKind::Project);
        if named_employer.is_some() {
            return mention.is_positive()
                && named_workplaces
                    .iter()
                    .any(|(workplace, _)| Some(workplace.id) == project.owner);
        }
        mention == Mention::Specific
            && owner(project).is_none_or(|workplace| {
                name_mention(turns, &words(&workplace.company), NameKind::Employer)
                    != Mention::Negated
            })
    });
    let first_project = matching_projects.next();
    let project = first_project.filter(|_| matching_projects.next().is_none());

    let workplace = if let Some(row) = project.and_then(owner) {
        workplace_context(row, known_role(turns, &row.title))
    } else if let Some((row, _)) = named_employer {
        let title = known_role(turns, &row.title).filter(|title| {
            let normalized = words(title);
            named_workplaces
                .iter()
                .all(|(item, _)| words(&item.title) == normalized)
        });
        workplace_context(row, title)
    } else {
        None
    };
    SavedContext {
        workplace,
        project: project.map(|project| SavedProject {
            title: project.title.trim().to_owned(),
            role: known_role(turns, &project.role).map(str::to_owned),
        }),
    }
}

fn workplace_context(row: &WorkplaceRow, title: Option<&str>) -> Option<SavedWorkplace> {
    Some(SavedWorkplace {
        company: safe_field(&row.company)?.to_owned(),
        job_title: title.map(str::to_owned),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};
    use std::path::Path;

    fn db(separate_project: bool) -> Connection {
        let mut conn = crate::store::open(Path::new(":memory:")).unwrap();
        let mut projects = vec![
            json!({"key":"p1", "title":"Поток 7", "workplaceKey":"w2", "role":"Разработчик", "description":"PRIVATE PROJECT"}),
            json!({"key":"p2", "title":"Atlas", "workplaceKey":"w3"}),
            json!({"key":"p4", "title":"Личный кабинет", "workplaceKey":"w4"}),
        ];
        if !separate_project {
            projects.push(json!({"key":"p3", "title":"Поток 7", "workplaceKey":"w3"}));
        }
        crate::store::cv_import::apply(&mut conn, serde_json::from_value(json!({
            "workplaces":[
                {"key":"w1", "company":"Альфалаб", "title":"Стажёр", "description":"PRIVATE EMPLOYER", "skills":["PRIVATE SKILL"]},
                {"key":"w2", "company":"Альфалаб", "title":"Backend developer", "startMonth":"2024-11"},
                {"key":"w3", "company":"Example Studio", "title":"Designer"},
                {"key":"w4", "company":"Docker", "title":"Maintainer"}
            ],
            "projects": projects,
        })).unwrap()).unwrap();
        conn
    }

    fn context(conn: &Connection, text: &str, turns: &[(&str, &str)]) -> Value {
        let clarifications: Vec<_> = turns
            .iter()
            .map(|(question, answer)| Clarification {
                question: (*question).into(),
                answer: (*answer).into(),
                from_experience: false,
            })
            .collect();
        serde_json::to_value(lookup(conn, text, &clarifications).unwrap()).unwrap()
    }

    #[test]
    fn explicit_employer_scopes_project_and_the_project_resolves_the_position() {
        let conn = db(false);
        let found = context(
            &conn,
            "Настраивал CI/CD для «поток-7»",
            &[("Какая компания?", "проект, работодатель АЛЬФАЛАБ")],
        );
        assert_eq!(
            found,
            json!({
                "workplace":{"company":"Альфалаб", "jobTitle":"Backend developer"},
                "project":{"title":"Поток 7", "role":"Разработчик"}
            })
        );
    }

    #[test]
    fn uniquely_named_linked_project_can_resolve_the_employer_and_role() {
        let conn = db(true);
        assert_eq!(
            context(&conn, "Работал над проектом ПОТОК 7 и CI/CD", &[]),
            json!({
                "workplace":{"company":"Альфалаб", "jobTitle":"Backend developer"},
                "project":{"title":"Поток 7", "role":"Разработчик"}
            })
        );
        assert_eq!(
            context(&conn, "Работал над проектом «Atlas»", &[]),
            json!({
                "workplace":{"company":"Example Studio", "jobTitle":"Designer"},
                "project":{"title":"Atlas"}
            })
        );
        assert_eq!(
            context(
                &conn,
                "Проверил атлас. Atlas пригодился для сравнения.",
                &[]
            ),
            json!({})
        );
    }

    #[test]
    fn a_pending_title_question_uses_the_saved_position_inside_a_transaction() {
        let mut conn = db(true);
        let tx = conn.transaction().unwrap();
        let saved = lookup(&tx, "Я работала над проектом «Поток 7»", &[]).unwrap();
        for question in [
            "Как называлась ваша должность в компании «Альфалаб»?",
            "Какая у вас должность в Альфалаб?",
            "What was your job title?",
            "What was your position at Альфалаб?",
            "What was your role at Альфалаб?",
            "Какая у вас была роль в компании «Альфалаб»?",
        ] {
            assert_eq!(
                job_title_answer(question, &saved),
                Some("Backend developer")
            );
        }
        for question in [
            "Что именно вы сделали в Альфалаб?",
            "Какую роль вы выполняли в проекте?",
            "What was your role?",
            "What was your role at Example Studio?",
            "Как называлась ваша должность в другой компании?",
            "Какая была ваша должность и что вы сделали?",
        ] {
            assert_eq!(job_title_answer(question, &saved), None, "{question}");
        }

        let ambiguous = lookup(&tx, "Я работала в Альфалаб", &[]).unwrap();
        assert_eq!(
            job_title_answer("What was your job title?", &ambiguous),
            None
        );
    }

    #[test]
    fn automatic_answers_do_not_influence_saved_experience_lookup() {
        let conn = db(true);
        let saved = lookup(
            &conn,
            "Работала над проектом Поток 7",
            &[Clarification {
                question: "Как называлась ваша должность?".into(),
                answer: "Не Backend developer, компания — Example Studio".into(),
                from_experience: true,
            }],
        )
        .unwrap();
        assert_eq!(
            job_title_answer("Как называлась ваша должность в Альфалаб?", &saved),
            Some("Backend developer")
        );
    }

    #[test]
    fn ambiguous_saved_projects_and_positions_are_not_guesses() {
        let conn = db(false);
        assert_eq!(
            context(&conn, "Работал над проектом Поток 7", &[]),
            json!({})
        );
        assert_eq!(
            context(&conn, "Я работал в Альфалаб", &[]),
            json!({"workplace":{"company":"Альфалаб"}})
        );
        assert_eq!(
            context(
                &conn,
                "Я работал в Альфалаб, потом работал в компании Example Studio",
                &[]
            ),
            json!({})
        );
        assert_eq!(
            context(
                &conn,
                "Мой новый проект Поток 78 в компании АльфалабПлюс",
                &[]
            ),
            json!({})
        );
        assert_eq!(
            context(&conn, "Я работал в Альфалаб и Example Studio", &[]),
            json!({})
        );
    }

    #[test]
    fn a_recent_employer_answer_resolves_an_earlier_company_mention() {
        let conn = db(false);
        assert_eq!(
            context(
                &conn,
                "Перешёл из Example Studio и настроил CI/CD для Поток 7",
                &[("Как называлась компания?", "Альфалаб")]
            ),
            json!({
                "workplace":{"company":"Альфалаб", "jobTitle":"Backend developer"},
                "project":{"title":"Поток 7", "role":"Разработчик"}
            })
        );

        for turn in [
            ("Где?", "Компания — New Studio"),
            ("Где?", "Company: New Studio"),
            ("Who was your employer?", "New Studio"),
        ] {
            assert_eq!(
                context(&conn, "Работал в Альфалаб над проектом Поток 7", &[turn]),
                json!({})
            );
        }
    }

    #[test]
    fn incidental_technology_and_project_mentions_do_not_export_saved_roles() {
        let conn = db(true);
        for text in [
            "настроил Docker",
            "исправил личный кабинет",
            "Я не работал в Example Studio.",
            "I did not work at Example Studio. I updated project Atlas.",
            "Я не работал в Docker, только настроил Docker для проекта Личный кабинет.",
        ] {
            assert_eq!(context(&conn, text, &[]), json!({}), "{text}");
        }
        assert_eq!(
            context(&conn, "I fixed an issue in Atlas at Example Studio.", &[]),
            json!({
                "workplace":{"company":"Example Studio", "jobTitle":"Designer"},
                "project":{"title":"Atlas"}
            })
        );
    }

    #[test]
    fn only_user_turns_count_and_explicit_corrections_override_earlier_mentions() {
        let conn = db(true);
        assert_eq!(
            context(
                &conn,
                "Настраивал CI/CD",
                &[("Альфалаб, Поток 7?", "Да, на тестовом окружении.")]
            ),
            json!({})
        );
        assert_eq!(
            context(
                &conn,
                "Настраивал CI/CD для проекта Поток 7",
                &[("Где?", "Не в Альфалаб. Работодатель — Example Studio.")]
            ),
            json!({
                "workplace":{"company":"Example Studio", "jobTitle":"Designer"}
            })
        );
        assert_eq!(
            context(
                &conn,
                "Настраивал CI/CD для проекта Поток 7",
                &[("Где?", "Работодатель — New Studio.")]
            ),
            json!({})
        );
        assert_eq!(
            context(
                &conn,
                "Сначала назвал Поток 7",
                &[("Какой проект?", "Не проект Поток 7.")]
            ),
            json!({})
        );
        assert_eq!(
            context(
                &conn,
                "Настраивал CI/CD для проекта Поток 7",
                &[("Кем?", "Не был backend developer.")]
            ),
            json!({"workplace":{"company":"Альфалаб"},"project":{"title":"Поток 7", "role":"Разработчик"}})
        );
    }
}
