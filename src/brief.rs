use crate::model::{Experience, Source, Vacancy};
use std::collections::BTreeSet;

#[derive(Default)]
pub struct Row {
    pub names: Vec<String>,
    pub required: bool,
    pub declared: bool,
    pub sources: BTreeSet<usize>,
}

impl Row {
    pub fn state(&self) -> &'static str {
        if !self.sources.is_empty() {
            "Есть пример"
        } else if self.declared {
            "Указано в профиле"
        } else {
            "Нет данных"
        }
    }
}

pub struct Brief<'a> {
    pub vacancy: &'a Vacancy,
    pub rows: Vec<Row>,
    pub examples: Vec<(&'static str, &'a Source)>,
}

#[derive(Eq, PartialEq)]
enum Key {
    Group(u64),
    Skill(u64),
}

pub fn build<'a>(profile: &'a Experience, vacancy: &'a Vacancy) -> Result<Brief<'a>, String> {
    let analysis = vacancy
        .analysis
        .as_ref()
        .ok_or("Вакансия ещё не разобрана. Нужен объект analysis со списком навыков.")?;
    if analysis.status != "done" {
        return Err(format!(
            "Статус анализа вакансии «{}». Нужен завершённый анализ (done).",
            analysis.status
        ));
    }
    let examples: Vec<_> = [
        ("Кейс", &profile.cases),
        ("Проект", &profile.projects),
        ("Место работы", &profile.work_experiences),
    ]
    .into_iter()
    .flat_map(|(kind, list)| list.iter().map(move |source| (kind, source)))
    .collect();
    let mut groups: Vec<(Key, Row)> = Vec::new();
    for req in &analysis.skills {
        let key = req
            .any_of
            .map(Key::Group)
            .unwrap_or(Key::Skill(req.skill_id));
        let row = match groups.iter().position(|(k, _)| *k == key) {
            Some(i) => &mut groups[i].1,
            None => {
                groups.push((key, Row::default()));
                &mut groups.last_mut().unwrap().1
            }
        };
        let skill = profile
            .skills
            .iter()
            .find(|s| s.skill.id == Some(req.skill_id));
        let mut name = req
            .name
            .as_deref()
            .or_else(|| skill.and_then(|s| s.skill.name.as_deref()))
            .map(str::to_owned)
            .unwrap_or_else(|| format!("Навык #{}", req.skill_id));
        if let Some(years) = req.years {
            let own = skill
                .and_then(|s| s.years_of_experience)
                .map(|n| n.to_string())
                .unwrap_or_else(|| "нет данных".into());
            name.push_str(&format!(" (стаж от {years} г., в профиле — {own})"));
        }
        if !row.names.contains(&name) {
            row.names.push(name);
        }
        row.required |= req.required;
        row.declared |= skill.is_some();
        row.sources.extend(
            examples
                .iter()
                .enumerate()
                .filter(|(_, (_, s))| s.skill_ids.contains(&req.skill_id))
                .map(|(i, _)| i),
        );
    }
    let mut rows: Vec<_> = groups.into_iter().map(|(_, row)| row).collect();
    rows.sort_by_key(|r| !r.required);
    Ok(Brief {
        vacancy,
        rows,
        examples,
    })
}

impl Brief<'_> {
    pub fn summary(&self) -> String {
        self.summary_localized(false)
    }
    pub fn summary_localized(&self, english: bool) -> String {
        let required = self.rows.iter().filter(|r| r.required);
        let total = required.clone().count();
        if total == 0 {
            return if english {
                "No required skills specified"
            } else {
                "Обязательные требования к навыкам не указаны"
            }
            .into();
        }
        let covered = required.filter(|r| !r.sources.is_empty()).count();
        if english {
            format!("Required skills with examples • {covered} of {total}")
        } else {
            format!("Примеры к обязательным требованиям • {covered} из {total}")
        }
    }

    pub fn relevant(&self) -> BTreeSet<usize> {
        self.rows
            .iter()
            .flat_map(|r| r.sources.iter().copied())
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{model::parse, render};

    fn profile() -> Experience {
        parse(include_bytes!("../examples/experience.json")).unwrap()
    }
    fn vacancy() -> Vacancy {
        parse(include_bytes!("../examples/vacancy.json")).unwrap()
    }

    #[test]
    fn alternatives_count_once_and_keep_declared_distinct_from_unknown() {
        let (p, v) = (profile(), vacancy());
        let b = build(&p, &v).unwrap();
        assert_eq!(b.rows.len(), 4);
        assert_eq!(b.rows[1].names, ["PostgreSQL", "MySQL"]);
        assert_eq!(b.rows[2].state(), "Указано в профиле");
        assert_eq!(b.rows[3].state(), "Нет данных");
        assert!(b.summary().ends_with("2 из 3"));
    }

    #[test]
    fn examples_are_scoped_by_type_and_not_duplicated_across_requirements() {
        let (mut p, v) = (profile(), vacancy());
        p.cases[0].skill_ids.push(20);
        let b = build(&p, &v).unwrap();
        assert_eq!(b.rows[1].sources.len(), 2);
        assert_eq!(b.relevant().len(), 2);
        let html = render::html(&b);
        assert_eq!(html.matches("<article ").count(), 2);
        assert_eq!(html.matches("href=\"#example-0\"").count(), 2);
    }

    #[test]
    fn duration_is_visible_even_if_example_exists() {
        let (mut p, v) = (profile(), vacancy());
        p.skills[0].years_of_experience = Some(0.5);
        let b = build(&p, &v).unwrap();
        assert!(b.rows[0].names[0].contains("от 2 г., в профиле — 0.5"));
    }

    #[test]
    fn no_requirements_is_a_valid_empty_report() {
        let p = profile();
        let v = parse(br#"{"title":"Role","analysis":{"status":"done","skills":[]}}"#).unwrap();
        let b = build(&p, &v).unwrap();
        assert!(b.rows.is_empty());
        assert!(b.summary().contains("не указаны"));
    }

    #[test]
    fn pending_or_absent_analysis_never_produces_coverage() {
        let (p, mut v) = (profile(), vacancy());
        v.analysis.as_mut().unwrap().status = "pending".into();
        assert!(build(&p, &v).is_err());
        v.analysis = None;
        assert!(build(&p, &v).is_err());
    }

    #[test]
    fn profile_and_vacancy_content_is_plain_text_in_html() {
        let (mut p, mut v) = (profile(), vacancy());
        v.title = "A&B".into();
        p.cases[0].title = "<test>".into();
        let html = render::html(&build(&p, &v).unwrap());
        assert!(html.contains("A&amp;B"));
        assert!(html.contains("&lt;test&gt;"));
        assert!(!html.contains("<test>"));
    }
}
