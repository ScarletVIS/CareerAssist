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
