use super::{Result, experience, fit, read_cases, workspace};
use rusqlite::Connection;
use serde_json::{Value, json};

/// One consistent snapshot, without vacancies, their skills, or other conversations.
pub(crate) fn load(conn: &mut Connection) -> Result<Value> {
    let tx = conn.transaction()?;
    let profile = workspace::get_profile(&tx)?;
    let conditions = fit::assessment_profile(&tx)?;
    let experience = experience::snapshot(&tx)?;
    let cases = read_cases(&tx)?;
    tx.commit()?;
    Ok(json!({
        "profile": profile,
        "conditions": conditions,
        "experience": experience,
        "cases": cases,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::{self, Job, Story};
    use std::path::Path;

    #[test]
    fn reads_current_profile_and_linked_experience_without_vacancy_data() -> Result<()> {
        let mut db = store::open(Path::new(":memory:"))?;
        let empty = load(&mut db)?;
        assert_eq!(empty["profile"]["name"], "");
        assert_eq!(empty["experience"]["entries"], json!([]));
        assert_eq!(empty["cases"], json!([]));

        let profile = serde_json::from_value(json!({
            "name":"Sam", "role":"Analyst", "location":"Lyon", "workFormat":"remote",
            "summary":"Process improvement", "skills":["SQL"], "details":{
                "familyName":"Example", "country":"FR", "desiredSalary":3000,
                "contacts":[{"kind":"email","value":"sample@example.org"}],
                "education":[{"institution":"Example Institute"}]
            }
        }))?;
        let conditions = serde_json::from_value(json!({
            "months":65, "languages":[{"code":"en","level":"b2"}],
            "salary":2000, "currency":"EUR", "period":"month"
        }))?;
        workspace::save_profile_with_conditions(&mut db, profile, Some(&conditions))?;
        let mut add = |data| experience::save(&mut db, serde_json::from_value(data)?);
        let workplace = add(json!({
            "kind":"workplace", "company":"Example Co", "title":"Analyst", "ongoing":true
        }))?;
        let project = add(json!({
            "kind":"project", "title":"Reports", "workplaceId":workplace,
            "role":"Lead", "skills":["Python"]
        }))?;
        let achievement = add(json!({
            "kind":"achievement", "title":"Automation", "projectId":project,
            "description":"Saved ten hours per week"
        }))?;
        let case = store::save_story_with_details(
            &mut db,
            Story {
                id: None,
                title: "Faster reports".into(),
                action: "Added a cache".into(),
                result: "Halved latency".into(),
                skills: vec!["Redis".into()],
            },
            Some(&experience::StoryDetails {
                project_id: Some(project),
                lesson: "Measure first".into(),
                ..Default::default()
            }),
        )?;
        store::save_job(
            &mut db,
            Job {
                id: None,
                title: "Vacancy only".into(),
                company: "Private employer".into(),
                skills: vec!["Unrelated skill".into()],
            },
        )?;

        let snapshot = load(&mut db)?;
        let profile = &snapshot["profile"];
        assert_eq!(profile["skills"], json!(["SQL"]));
        assert_eq!(
            profile["details"]["contacts"][0]["value"],
            "sample@example.org"
        );
        assert_eq!(
            profile["details"]["education"][0]["institution"],
            "Example Institute"
        );
        assert_eq!(snapshot["conditions"]["languages"][0]["level"], "b2");
        assert_eq!(snapshot["conditions"]["salary"], 2000);
        let entries = &snapshot["experience"]["entries"];
        assert_eq!(entries[0]["company"], "Example Co");
        assert_eq!(entries[1]["workplaceId"], workplace);
        assert_eq!(entries[1]["skills"], json!(["Python"]));
        assert_eq!(entries[2]["id"], achievement);
        assert_eq!(entries[2]["projectId"], project);
        assert_eq!(entries[2]["description"], "Saved ten hours per week");
        let details = &snapshot["experience"]["caseDetails"][case.to_string()];
        assert_eq!(details["projectId"], project);
        assert_eq!(details["lesson"], "Measure first");
        assert_eq!(snapshot["cases"][0]["id"], case);
        assert_eq!(snapshot["cases"][0]["skills"], json!(["Redis"]));
        assert_eq!(snapshot["cases"][0]["result"], "Halved latency");
        let text = snapshot.to_string();
        assert!(!text.contains("Private employer"));
        assert!(!text.contains("Unrelated skill"));
        Ok(())
    }
}
