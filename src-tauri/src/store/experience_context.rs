use super::experience_names::{name_words as words, same_name, same_words};
use crate::store::{Result, experience_chat::Clarification};
use rusqlite::Connection;
use serde::Serialize;

const MAX_FIELD_CHARS: usize = 160;

#[derive(Default, Serialize)]
pub(crate) struct SavedContext {
    #[serde(skip)]
    pub(crate) block_unscoped_project: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) workplace: Option<SavedWorkplace>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) project: Option<SavedProject>,
}

impl SavedContext {
    fn conflict() -> Self {
        Self {
            block_unscoped_project: true,
            ..Self::default()
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SavedWorkplace {
    #[serde(skip)]
    pub(crate) id: Option<i64>,
    pub(crate) company: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) job_title: Option<String>,
}

#[derive(Serialize)]
pub(crate) struct SavedProject {
    #[serde(skip)]
    pub(crate) id: i64,
    pub(crate) title: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) role: Option<String>,
}

struct WorkplaceRow {
    id: i64,
    company: String,
    title: String,
    start: String,
    end: String,
    ongoing: bool,
}

struct ProjectRow {
    id: i64,
    title: String,
    role: String,
    owner: Option<i64>,
    start: String,
    end: String,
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

fn latest_position(words: &[String]) -> bool {
    matches!(words, [first, second, third, ..]
        if first == "на" && second == "последней" && matches!(third.as_str(), "должности" | "позиции"))
}

fn employer_suffix(words: &[String]) -> bool {
    latest_position(words)
        || matches!(words, [first, second, ..]
        if (first == "на" && second == "проекте") || (first == "над" && second == "проектом")
            || (first == "в" && is_year(second)))
}

fn is_year(word: &str) -> bool {
    word.len() == 4 && word.bytes().all(|b| b.is_ascii_digit())
}

struct UserTurn {
    words: Vec<String>,
    quoted: Vec<std::ops::Range<usize>>,
    answers_company_question: bool,
    names_employer: bool,
}

impl UserTurn {
    fn from_text(text: &str, answers_company_question: bool) -> Self {
        let mut tokens = Vec::new();
        let mut quoted = Vec::new();
        for (index, part) in text.split(['"', '«', '»', '“', '”']).enumerate() {
            let start = tokens.len();
            tokens.extend(words(part));
            if index % 2 == 1 && tokens.len() > start {
                quoted.push(start..tokens.len());
            }
        }
        // An unknown employer in “В <company> на последней должности ...” must
        // also block fallback to an unrelated project's owner.
        let explicit = tokens.windows(2).enumerate().any(|(at, pair)| {
            matches!(
                (pair[0].as_str(), pair[1].as_str()),
                ("в", "компании")
                    | ("worked", "at")
                    | ("компания" | "работодатель" | "company" | "employer", _)
            ) || pair[0] == "в"
                && !is_year(&pair[1])
                && !matches!(pair[1].as_str(), "проекте" | "проект")
                && (employer_cue(&tokens[..=at])
                    || (at + 2..=(at + 7).min(tokens.len())).any(|i| employer_suffix(&tokens[i..])))
        });
        Self {
            words: tokens,
            quoted,
            answers_company_question,
            names_employer: answers_company_question || explicit,
        }
    }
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

fn project_cue(word: &str) -> bool {
    matches!(
        word,
        "project" | "проект" | "проекта" | "проекте" | "проектом"
    )
}

fn name_mention(turns: &[UserTurn], name: &[String], kind: NameKind) -> Mention {
    if name.is_empty() {
        return Mention::Absent;
    }
    let mut incidental = false;
    for turn in turns.iter().rev() {
        for (at, phrase) in turn.words.windows(name.len()).enumerate().rev() {
            let after = &turn.words[at + name.len()..];
            if !same_words(phrase, name)
                || after
                    .first()
                    .is_some_and(|word| word.bytes().all(|b| b.is_ascii_digit()))
            {
                continue;
            }
            // An overlapping quote must be matched in full, including its boundaries.
            let range = at..at + name.len();
            let quote = turn
                .quoted
                .get(turn.quoted.partition_point(|q| q.end <= at))
                .filter(|q| q.start < range.end);
            if quote.is_some_and(|q| q != &range) {
                continue;
            }
            let before = &turn.words[..at];
            let preceding = before.iter().rev().take(6).find(|word| {
                !matches!(
                    word.as_str(),
                    "at" | "for"
                        | "in"
                        | "on"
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
                        | "над"
                        | "проект"
                        | "проекта"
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
                    employer_cue(before)
                        || before.last().is_some_and(|word| word == "в") && employer_suffix(after)
                        || turn.answers_company_question && same_words(&turn.words, name)
                }
                NameKind::Project => {
                    before.last().is_some_and(|word| project_cue(word))
                        || after.first().is_some_and(|word| word == "project")
                        || quote.is_some() && !employer_cue(before)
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
    if candidate.is_empty() || same_words(candidate, employer) {
        return false;
    }
    turns.iter().any(|turn| {
        turn.words
            .windows(employer.len() + 1 + candidate.len())
            .any(|span| {
                matches!(span[employer.len()].as_str(), "и" | "and")
                    && same_words(&span[..employer.len()], employer)
                    && same_words(&span[employer.len() + 1..], candidate)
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
        "SELECT id,company,title,start_month,end_month,ongoing FROM experience_entry WHERE kind='workplace' ORDER BY id",
    )?;
    let workplaces = workplace_rows
        .query_map([], |row| {
            Ok(WorkplaceRow {
                id: row.get(0)?,
                company: row.get(1)?,
                title: row.get(2)?,
                start: row.get(3)?,
                end: row.get(4)?,
                ongoing: row.get(5)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let mut project_rows = conn.prepare(
        "SELECT title,role,workplace_id,id,start_month,end_month FROM experience_entry WHERE kind='project' ORDER BY id",
    )?;
    let projects = project_rows
        .query_map([], |row| {
            Ok(ProjectRow {
                title: row.get(0)?,
                role: row.get(1)?,
                owner: row.get(2)?,
                id: row.get(3)?,
                start: row.get(4)?,
                end: row.get(5)?,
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
    let question = question_key(question);
    let question = if let Some((main, project)) =
        question.split_once(", на которой вы работали над проектом ")
    {
        if !same_name(project, &saved.project.as_ref()?.title) {
            return None;
        }
        main
    } else {
        &question
    };
    let refers_to_company = |rest: &str| {
        [" в компании ", " в ", " at the company ", " at "]
            .iter()
            .any(|prefix| {
                rest.strip_prefix(prefix)
                    .is_some_and(|name| same_name(name, &workplace.company))
            })
    };
    let is_title_question = [
        "как называлась ваша должность",
        "как называлась ваша последняя должность",
        "как называлась последняя должность",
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

fn latest_workplace(rows: &[(&WorkplaceRow, Vec<String>)]) -> Option<i64> {
    let current: Vec<_> = rows.iter().filter(|(row, _)| row.ongoing).collect();
    if !current.is_empty() {
        return (current.len() == 1).then_some(current[0].0.id);
    }
    let mut dates = rows
        .iter()
        .map(|(row, _)| {
            let date = if row.end.is_empty() {
                &row.start
            } else {
                &row.end
            };
            (date, row.id)
        })
        .collect::<Vec<_>>();
    dates.sort_unstable();
    let (last, id) = *dates.last()?;
    (dates.len() == 1 || (!dates[0].0.is_empty() && dates[dates.len() - 2].0 != last)).then_some(id)
}

fn resolve(
    turns: &[UserTurn],
    workplaces: &[WorkplaceRow],
    projects: &[ProjectRow],
) -> SavedContext {
    let latest_claim = turns.iter().rposition(|turn| turn.names_employer);
    let employer_turns = &turns[latest_claim.unwrap_or_default()..];
    let mut block_unscoped_project = false;
    let mut named_workplaces: Vec<_> = workplaces
        .iter()
        .filter_map(|row| {
            let company = safe_field(&row.company)?;
            let name = words(company);
            let mention = name_mention(employer_turns, &name, NameKind::Employer);
            block_unscoped_project |= mention == Mention::Negated;
            (mention == Mention::Specific).then_some((row, name))
        })
        .collect();
    if let Some((_, first_name)) = named_workplaces.first()
        && (named_workplaces.iter().any(|(_, name)| name != first_name)
            || workplaces.iter().any(|row| {
                names_another_employer(employer_turns, first_name, &words(&row.company))
            }))
    {
        // A conversation can mention separate employers. Do not supply a title for the wrong one.
        return SavedContext::conflict();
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
        return SavedContext::conflict();
    }

    let years = employer_turns
        .iter()
        .flat_map(|turn| turn.words.windows(2))
        .filter_map(|pair| {
            let year = pair[1].as_str();
            (matches!(pair[0].as_str(), "в" | "in" | "с" | "по") && is_year(year)).then_some(year)
        })
        .collect::<Vec<_>>();
    let in_period = |start: &str, end: &str| {
        years.iter().all(|year| {
            start.get(..4).is_none_or(|start| start <= *year)
                && end.get(..4).is_none_or(|end| end >= *year)
        })
    };
    let last = employer_turns.iter().any(|turn| {
        turn.words
            .windows(3)
            .enumerate()
            .any(|(at, span)| latest_position(span) && (at == 0 || turn.words[at - 1] != "не"))
    });
    let latest = last.then(|| latest_workplace(&named_workplaces)).flatten();
    let explicit_company = !named_workplaces.is_empty();
    named_workplaces
        .retain(|(row, _)| in_period(&row.start, &row.end) && latest.is_none_or(|id| row.id == id));
    if explicit_company && named_workplaces.is_empty() {
        return SavedContext::conflict();
    }
    let named_employer = named_workplaces.first();
    let owner = |project: &ProjectRow| {
        project
            .owner
            .and_then(|id| workplaces.iter().find(|row| row.id == id))
    };
    let explicit_project = turns
        .iter()
        .any(|turn| turn.words.iter().any(|word| project_cue(word)));
    let mut matching_projects = projects.iter().filter(|project| {
        let Some(title) = safe_field(&project.title) else {
            return false;
        };
        let mention = name_mention(turns, &words(title), NameKind::Project);
        block_unscoped_project |= mention == Mention::Negated;
        if !mention.is_positive() || (explicit_project && mention != Mention::Specific) {
            return false;
        }
        if !in_period(&project.start, &project.end)
            || owner(project).is_some_and(|row| !in_period(&row.start, &row.end))
        {
            block_unscoped_project = true;
            return false;
        }
        if named_employer.is_some() {
            return named_workplaces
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
        workplace_context(row, known_role(turns, &row.title), true)
    } else if let Some((row, _)) = named_employer {
        let title = known_role(turns, &row.title).filter(|title| {
            let normalized = words(title);
            named_workplaces
                .iter()
                .all(|(item, _)| words(&item.title) == normalized)
        });
        workplace_context(row, title, named_workplaces.len() == 1)
    } else {
        None
    };
    SavedContext {
        // Rejecting one namesake by date must not veto a unique remaining match.
        block_unscoped_project: workplace.as_ref().is_some_and(|row| row.id.is_none())
            || project.is_none()
                && (block_unscoped_project || explicit_project || first_project.is_some()),
        workplace,
        project: project.map(|project| SavedProject {
            id: project.id,
            title: project.title.trim().to_owned(),
            role: known_role(turns, &project.role).map(str::to_owned),
        }),
    }
}

fn workplace_context(
    row: &WorkplaceRow,
    title: Option<&str>,
    unique: bool,
) -> Option<SavedWorkplace> {
    Some(SavedWorkplace {
        id: (unique && title.is_some()).then_some(row.id),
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
    fn local_links_follow_the_named_project_and_last_role_without_exporting_ids() {
        let mut conn = db(true);
        crate::store::cv_import::apply(&mut conn, serde_json::from_value(json!({
            "workplaces":[
                {"key":"now","company":"Example","title":"Developer","startMonth":"2024-01","ongoing":true},
                {"key":"old","company":"Example","title":"Intern","startMonth":"2021-01","endMonth":"2023-01"}
            ],
            "projects":[
                {"key":"p","title":"Grill 1","workplaceKey":"now","role":"Owner"},
                {"key":"q","title":"Grill 1","workplaceKey":"old"}
            ]
        })).unwrap()).unwrap();
        let text = "В Example на последней должности на проекте гриль 1 я подключил CI";
        let saved = lookup(&conn, text, &[]).unwrap();
        let (workplace, project): (i64, i64) = conn.query_row(
            "SELECT w.id,p.id FROM experience_entry w JOIN experience_entry p ON p.workplace_id=w.id WHERE w.title='Developer'",
            [], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
        assert_eq!(saved.workplace.as_ref().unwrap().id, Some(workplace));
        assert_eq!(saved.project.as_ref().unwrap().id, project);
        assert_eq!(
            serde_json::to_value(&saved).unwrap(),
            json!({
                "workplace":{"company":"Example","jobTitle":"Developer"},
                "project":{"title":"Grill 1","role":"Owner"}
            })
        );
        let main = "Как называлась ваша последняя должность в Example";
        for suffix in ["?", ", на которой вы работали над проектом «гриль 1»?"]
        {
            assert_eq!(
                job_title_answer(&format!("{main}{suffix}"), &saved),
                Some("Developer")
            );
        }
        for suffix in [
            ", на которой вы работали над проектом «гриль 2»?",
            " и каков результат?",
        ] {
            assert_eq!(job_title_answer(&format!("{main}{suffix}"), &saved), None);
        }
        assert_eq!(
            context(
                &conn,
                "В Example в 2022 году на проекте Гриль1 я писал тесты",
                &[]
            ),
            json!({"workplace":{"company":"Example","jobTitle":"Intern"},"project":{"title":"Grill 1"}})
        );
        assert_eq!(
            context(&conn, "В Example на проекте гриль 1", &[]),
            json!({"workplace":{"company":"Example"}})
        );
        assert_eq!(
            context(
                &conn,
                "В Example на последней должности на проекте гриль 10",
                &[]
            ),
            json!({"workplace":{"company":"Example","jobTitle":"Developer"}})
        );
        assert_eq!(
            context(&conn, "В Example на последней должности в 2021 году", &[]),
            json!({})
        );
        conn.execute(
            "UPDATE experience_entry SET ongoing=0 WHERE company='Example'",
            [],
        )
        .unwrap();
        assert_eq!(
            context(&conn, text, &[])["workplace"]["jobTitle"],
            "Developer"
        );
    }

    #[test]
    fn explicit_project_prevents_incidental_links_and_partial_quoted_names() {
        let mut conn = db(true);
        crate::store::cv_import::apply(
            &mut conn,
            serde_json::from_value(json!({
                "workplaces":[{"key":"w","company":"Example","title":"Engineer"}],
                "projects":[{"key":"p","title":"Grill 1","workplaceKey":"w"},
                            {"key":"tool","title":"Docker","workplaceKey":"w"}]
            }))
            .unwrap(),
        )
        .unwrap();
        let text = "В Example на проекте гриль 1 я настроил Docker";
        assert_eq!(context(&conn, text, &[])["project"]["title"], "Grill 1");
        for text in [
            "В Example на проекте гриль 10 я настроил Docker",
            "В Example на проекте «Grill 1 Pro» я настроил Docker",
            "В Example на проекте «New Grill 1»",
            "В Example не на проекте гриль 1",
        ] {
            let saved = lookup(&conn, text, &[]).unwrap();
            assert!(
                saved.project.is_none() && saved.block_unscoped_project,
                "{text}"
            );
        }
        assert_eq!(
            context(&conn, "Я работал в «Example Studio»", &[]),
            json!({"workplace":{"company":"Example Studio","jobTitle":"Designer"}})
        );
        for text in [
            "Работал в «Example Studio Plus» на проекте гриль 1",
            "Работал в Example и Docker",
            "Работал в Альфалаб",
            "Работал в Альфалаб в 2019 году на проекте Поток 7",
            "Не в Example",
            "Не на проекте гриль 1",
            "Работал в Example, но не был Engineer",
        ] {
            let saved = lookup(&conn, text, &[]).unwrap();
            assert!(saved.block_unscoped_project, "{text}");
        }
        assert!(
            !lookup(&conn, "Настроил CI", &[])
                .unwrap()
                .block_unscoped_project
        );
    }

    #[test]
    fn translated_names_respect_owner_and_negation() {
        let conn = db(true);
        for text in [
            "В другой компании на последней должности на проекте Атлас",
            "В Unknown на последней должности на проекте Атлас",
            "Работал в Unknown. Проект Атлас.",
            "Не в Example Studio на проекте Атлас",
            "Работал не на проекте Атлас",
            "Не работал над проектом Атлас",
            "На проекте Атлас 2",
        ] {
            assert_eq!(context(&conn, text, &[]), json!({}), "{text}");
        }
        assert_eq!(
            context(&conn, "В Альфалаб на проекте Атлас", &[]),
            json!({"workplace":{"company":"Альфалаб"}})
        );
        assert_eq!(context(&conn, "Работал в Дoкер", &[]), json!({}));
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
