use super::*;
use crate::store::{self, Story, backup};
use serde_json::{Value, json};

fn entry(value: Value) -> Entry {
    serde_json::from_value(value).unwrap()
}

#[test]
fn restores_workplace_project_achievement_and_case_after_reopening() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("experience.sqlite");
    let mut db = store::open(&path).unwrap();
    let workplace = save(
        &mut db,
        entry(json!({
            "kind":"workplace","title":"Разработчик","company":"Пример","startMonth":"2024-02",
            "ongoing":true,"skills":[" SQL "],"employment":"contract","workFormat":"remote"
        })),
    )
    .unwrap();
    let project = save(
        &mut db,
        entry(json!({
            "kind":"project","title":"Учёт заявок","workplaceId":workplace,"role":"Инженер",
            "description":"Приём и назначение заявок","teamSize":3,"skills":["sql"]
        })),
    )
    .unwrap();
    let achievement = save(
        &mut db,
        entry(json!({
            "kind":"achievement","title":"Меньше ошибок","projectId":project,"skills":["Rust"]
        })),
    )
    .unwrap();
    let story = store::save_story_with_details(
        &mut db,
        Story {
            id: None,
            title: "Разбор ошибок".into(),
            action: "Добавил проверку".into(),
            result: "Время сократилось вдвое".into(),
            skills: vec!["Rust".into()],
        },
        Some(&StoryDetails {
            workplace_id: Some(workplace),
            project_id: Some(project),
            kind: "feature".into(),
            importance: Some(3),
            problem: "Дубли".into(),
            mistake: "Первый вариант пропускал строки".into(),
            lesson: "Проверять на архиве".into(),
        }),
    )
    .unwrap();
    let exported = backup::export(&mut db).unwrap();
    drop(db);
    let mut db = store::open(&path).unwrap();
    let tx = db.transaction().unwrap();
    let first = snapshot(&tx).unwrap();
    assert_eq!(first.entries.len(), 3);
    assert_eq!(first.entries[1].skills, ["SQL"]);
    assert_eq!(first.case_details[&story].workplace_id, None);
    drop(tx);

    delete(&mut db, project).unwrap();
    let tx = db.transaction().unwrap();
    let unlinked = snapshot(&tx).unwrap();
    assert_eq!(unlinked.case_details[&story].project_id, None);
    assert_eq!(
        unlinked
            .entries
            .iter()
            .find(|item| item.id == Some(achievement))
            .unwrap()
            .project_id,
        None
    );
    drop(tx);
    backup::restore(&mut db, &exported).unwrap();
    assert_eq!(exported, backup::export(&mut db).unwrap());

    let mut broken: Value = serde_json::from_str(&exported).unwrap();
    broken["experience"]["entries"][1]["workplaceId"] = json!(achievement);
    assert!(backup::inspect(&broken.to_string()).is_err());
    assert!(backup::restore(&mut db, &broken.to_string()).is_err());
    assert_eq!(exported, backup::export(&mut db).unwrap());
}

#[test]
fn invalid_edit_rolls_back_card_and_skill_catalog() {
    let mut db = store::open(std::path::Path::new(":memory:")).unwrap();
    let id = save(
        &mut db,
        entry(json!({
            "kind":"project","title":"Портал","skills":["SQL"]
        })),
    )
    .unwrap();
    assert!(
        save(
            &mut db,
            entry(json!({
                "kind":"project","id":id,"title":"Изменён","skills":["Python"," "]
            }))
        )
        .is_err()
    );
    for attrs in [
        json!({"title":"   "}),
        json!({"teamSize":0}),
        json!({"startMonth":"2026-13"}),
        json!({"startMonth":"2026-03","endMonth":"2026-01"}),
        json!({"workplaceId":id}),
        json!({"kind":"achievement","id":id}),
    ] {
        let mut base = json!({"kind":"project","id":id,"title":"Редакция"});
        base.as_object_mut()
            .unwrap()
            .extend(attrs.as_object().unwrap().clone());
        assert!(save(&mut db, entry(base)).is_err());
    }
    assert_eq!(store::library(&mut db).unwrap().skills, ["SQL"]);
    let tx = db.transaction().unwrap();
    let state = snapshot(&tx).unwrap();
    assert_eq!(state.entries[0].skills, ["SQL"]);
    assert_eq!(state.entries[0].title, "Портал");
}

#[test]
fn sections_return_only_visible_cards_and_their_labels() {
    let mut db = store::open(std::path::Path::new(":memory:")).unwrap();
    let mut add = |value| save(&mut db, entry(value)).unwrap();
    let employer = add(
        json!({"kind":"workplace","title":"Developer","company":"One",
        "description":"Role details","skills":["Rust"]}),
    );
    let second = add(json!({"kind":"workplace","title":"Analyst","company":"Two"}));
    let unused = add(json!({"kind":"workplace","title":"Manager","company":"Three"}));
    let project = add(
        json!({"kind":"project","title":"Portal","workplaceId":employer,
        "description":"Portal details","skills":["SQL"]}),
    );
    let another = add(json!({"kind":"project","title":"Billing","workplaceId":second}));
    let achievement = add(json!({"kind":"achievement","title":"Fast reports","projectId":project}));
    let story = store::save_story_with_details(
        &mut db,
        Story {
            id: None,
            title: "Latency".into(),
            action: "Added cache".into(),
            result: "Faster".into(),
            skills: vec!["SQL".into()],
        },
        Some(&StoryDetails {
            project_id: Some(project),
            problem: "I/O".into(),
            ..Default::default()
        }),
    )
    .unwrap();
    let tx = db.transaction().unwrap();
    let section = |kind| section_snapshot(&tx, Some(kind)).unwrap();
    let ids = |data: &Snapshot| {
        data.entries
            .iter()
            .map(|row| row.id.unwrap())
            .collect::<Vec<_>>()
    };

    let cases = section(Section::Cases);
    assert_eq!(ids(&cases), [employer, project]);
    assert_eq!(cases.case_details[&story].problem, "I/O");
    assert_eq!(cases.entries[1].workplace_id, Some(employer));
    assert!(
        cases
            .entries
            .iter()
            .all(|item| item.skills.is_empty() && item.description.is_empty())
    );
    let projects = section(Section::Projects);
    assert_eq!(ids(&projects), [employer, second, project, another]);
    assert_eq!(projects.entries[2].skills, ["SQL"]);
    assert_eq!(projects.entries[2].description, "Portal details");
    assert_eq!(projects.case_details[&story].project_id, Some(project));
    let workplaces = section(Section::Workplaces);
    assert_eq!(ids(&workplaces), [employer, second, unused]);
    assert!(workplaces.case_details.is_empty());
    assert_eq!(ids(&section(Section::Achievements)), [project, achievement]);
    let skills = section(Section::Skills);
    assert_eq!(ids(&skills), [employer, project]);
    assert_eq!(skills.entries[0].skills, ["Rust"]);
    assert_eq!(snapshot(&tx).unwrap().entries.len(), 6);
}
