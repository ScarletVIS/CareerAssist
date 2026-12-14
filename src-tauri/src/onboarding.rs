use crate::{Db, store, with_db};
use careerassist::{
    brief,
    model::{Analysis, Experience, Requirement, Source, Vacancy},
    render,
};
use rusqlite::Connection;

fn has_saved_workspace(conn: &Connection) -> store::Result<bool> {
    if store::workspace::get_profile(conn)? != store::workspace::Profile::default()
        || store::fit::profile_conditions(conn)? != store::fit::Conditions::default()
    {
        return Ok(true);
    }
    Ok(conn.query_row(
        "SELECT EXISTS(
            SELECT 1 FROM experience_entry
            UNION ALL SELECT 1 FROM document_version
            UNION ALL SELECT 1 FROM experience_chat
            UNION ALL SELECT 1 FROM vacancy_search
            UNION ALL SELECT 1 FROM linkedin_search
            UNION ALL SELECT 1 FROM telegram_channel
        )",
        [],
        |row| row.get(0),
    )?)
}

#[tauri::command]
pub(crate) fn onboarding_has_saved_workspace(db: Db<'_>) -> Result<bool, String> {
    with_db(db, |conn| has_saved_workspace(conn))
}

#[tauri::command]
pub(crate) fn onboarding_sample_report(lang: Option<String>) -> Result<String, String> {
    let english = lang.as_deref() == Some("en");
    let (title, company, case_title, context, action, result) = if english {
        (
            "Data analyst",
            "Report Orbit",
            "Automating the weekly report",
            "The sales team combined three exports by hand to prepare an order report every Monday.",
            "I wrote a SQL query to combine the orders and built an Excel template with a check for missing rows.",
            "The report took 20 minutes instead of two hours, and the team could spot missing data before sending it.",
        )
    } else {
        (
            "Аналитик данных",
            "Орбита отчётов",
            "Автоматизация еженедельного отчёта",
            "Каждый понедельник команда продаж вручную сводила три выгрузки, чтобы подготовить отчёт по заказам.",
            "Я объединил заказы одним SQL-запросом и собрал шаблон Excel с проверкой пропущенных строк.",
            "Отчёт стали готовить за 20 минут вместо двух часов, а пропуски находили до отправки.",
        )
    };
    let vacancy = Vacancy {
        title: title.into(),
        company: Some(company.into()),
        analysis: Some(Analysis {
            status: "done".into(),
            skills: [(1, "SQL"), (2, "Excel"), (3, "Python")]
                .into_iter()
                .map(|(skill_id, name)| Requirement {
                    skill_id,
                    name: Some(name.into()),
                    required: true,
                    any_of: None,
                    years: None,
                })
                .collect(),
        }),
    };
    let experience = Experience {
        skills: vec![],
        work_experiences: vec![],
        projects: vec![],
        cases: vec![Source {
            id: 1,
            title: case_title.into(),
            description: Some(context.into()),
            action: Some(action.into()),
            solution: None,
            result: Some(result.into()),
            skill_ids: vec![1, 2],
        }],
    };
    let sample = brief::build(&experience, &vacancy)?;
    Ok(render::html_localized(&sample, english))
}

#[cfg(test)]
mod tests {
    use super::{has_saved_workspace, onboarding_sample_report, store};
    use std::path::Path;

    #[test]
    fn a_profile_with_only_search_conditions_is_an_existing_workspace() {
        let conn = store::open(Path::new(":memory:")).unwrap();
        assert!(!has_saved_workspace(&conn).unwrap());
        let conditions = store::fit::Conditions {
            seniority: "senior".into(),
            ..Default::default()
        };
        store::fit::save(&conn, None, &conditions).unwrap();
        assert!(has_saved_workspace(&conn).unwrap());
    }

    #[test]
    fn sample_localizes_coverage_and_links_two_skills_to_one_case() {
        let russian = onboarding_sample_report(None).unwrap();
        assert!(russian.contains("<h1>Аналитик данных</h1>"));
        assert!(russian.contains("Примеры к обязательным требованиям • 2 из 3"));
        assert!(russian.contains("<strong>Python</strong></div><div>Нет данных"));
        assert!(russian.contains("<b>Результат</b> — Отчёт стали готовить за 20 минут"));

        let english = onboarding_sample_report(Some("en".into())).unwrap();
        assert!(english.contains("<h1>Data analyst</h1>"));
        assert!(english.contains("Required skills with examples • 2 of 3"));
        assert!(english.contains("<strong>Python</strong></div><div>No evidence recorded"));
        assert!(english.contains("<b>Result</b> — The report took 20 minutes"));

        for report in [russian, english] {
            assert_eq!(report.matches("href=\"#example-0\"").count(), 2);
            assert_eq!(report.matches("<article ").count(), 1);
        }
    }
}
