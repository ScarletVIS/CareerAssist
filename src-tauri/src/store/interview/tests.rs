use super::*;
use crate::store::{self, Job, Story};
use std::path::Path;

fn vacancy(conn: &mut Connection) -> i64 {
    store::save_job(
        conn,
        Job {
            id: None,
            title: "Platform developer".into(),
            company: "Example Studio".into(),
            skills: vec!["Rust".into()],
        },
    )
    .unwrap()
}

fn question(case_ids: Vec<i64>) -> Question {
    Question {
        question: "What did you change in the release process?".into(),
        case_ids,
        answer: "I added a staging check.".into(),
        follow_up: Some("How did you verify the check worked?".into()),
        ..Default::default()
    }
}

fn technical() -> Vec<Question> {
    [
        "indexes",
        "foreign keys",
        "isolation",
        "row locks",
        "queues",
        "replication",
    ]
    .into_iter()
    .map(|topic| Question {
        kind: QuestionKind::Technical,
        topic: topic.into(),
        question: format!("How do you use {topic}?"),
        reference_answer: format!("Explain a trade-off of using {topic}."),
        ..Default::default()
    })
    .collect()
}

#[test]
fn generated_questions_survive_restart_in_either_order_and_keep_existing_answers() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("generation.sqlite3");
    for technical_first in [true, false] {
        let mut conn = store::open(&path).unwrap();
        let id = vacancy(&mut conn);
        let source = generation_source(&conn, id).unwrap();
        let legacy = r#"[{"caseIds":[],"question":"What did you ship?","answer":"A new API."},
            {"caseIds":[],"question":"How did you test it?","answer":"Unit tests."},
            {"caseIds":[],"question":"What was the result?","answer":"Fewer incidents."}]"#;
        let experience: Vec<Question> = serde_json::from_str(legacy).unwrap();
        assert!(
            experience
                .iter()
                .all(|q| q.kind == QuestionKind::Experience)
        );
        let (first, second) = if technical_first {
            (technical(), experience)
        } else {
            (experience, technical())
        };
        let plan = append_generated(&mut conn, &source, None, first).unwrap();
        drop(conn);
        let mut conn = store::open(&path).unwrap();
        assert_eq!(get(&conn, id).unwrap().as_ref(), Some(&plan));
        let mut edited = plan.questions;
        edited[0].answer = "My saved answer".into();
        let saved = save(&mut conn, id, Some(&plan.revision), edited.clone()).unwrap();
        assert!(
            append_generated(&mut conn, &source, Some(&plan.revision), second.clone()).is_err()
        );
        let both =
            append_generated(&mut conn, &source, Some(&saved.revision), second.clone()).unwrap();
        assert!(
            append_generated(&mut conn, &source, Some(&both.revision), second.clone()).is_err()
        );
        drop(conn);
        let conn = store::open(&path).unwrap();
        assert_eq!(get(&conn, id).unwrap().unwrap(), both);
        edited.extend(second);
        assert_eq!(both.questions, edited);
        assert_eq!(
            conn.query_row(
                "SELECT count(*) FROM application_event WHERE vacancy_id=?1",
                [id],
                |row| row.get::<_, i64>(0)
            )
            .unwrap(),
            1
        );
    }
}

#[test]
fn generation_rejects_changed_vacancy_description_and_requirements() {
    let mut conn = store::open(Path::new(":memory:")).unwrap();
    let id = vacancy(&mut conn);
    let before = generation_source(&conn, id).unwrap();
    let job = store::job(&mut conn, id).unwrap();
    store::save_job_with_details(
        &mut conn,
        job,
        Some(&store::fit::VacancyDetails {
            description: "Build a payment API".into(),
            ..Default::default()
        }),
    )
    .unwrap();
    assert_eq!(
        append_generated(&mut conn, &before, None, technical())
            .unwrap_err()
            .to_string(),
        STALE_VACANCY
    );
    let updated = generation_source(&conn, id).unwrap();
    conn.execute("DELETE FROM vacancy_skill WHERE vacancy_id=?1", [id])
        .unwrap();
    assert_eq!(
        append_generated(&mut conn, &updated, None, technical())
            .unwrap_err()
            .to_string(),
        STALE_VACANCY
    );
    assert_eq!(get(&conn, id).unwrap(), None);
    assert!(workspace::list_applications(&conn).unwrap().is_empty());
}

#[test]
fn duplicate_experience_questions_in_a_legacy_backup_do_not_block_technical_practice() {
    let mut conn = store::open(Path::new(":memory:")).unwrap();
    let id = vacancy(&mut conn);
    let legacy = vec![question(vec![]), question(vec![])];
    save(&mut conn, id, None, legacy.clone()).unwrap();
    let snapshot = store::backup::export(&mut conn).unwrap();
    store::backup::restore(&mut conn, &snapshot).unwrap();
    let restored = get(&conn, id).unwrap().unwrap();
    assert_eq!(restored.questions, legacy);
    let source = generation_source(&conn, id).unwrap();
    let mut duplicate = technical();
    duplicate[0].question = legacy[0].question.to_uppercase();
    assert!(append_generated(&mut conn, &source, Some(&restored.revision), duplicate).is_err());
    let appended =
        append_generated(&mut conn, &source, Some(&restored.revision), technical()).unwrap();
    assert_eq!(appended.questions[..2], legacy);
}

#[test]
fn generated_questions_are_discarded_after_collection_restore_or_failed_write() {
    let mut conn = store::open(Path::new(":memory:")).unwrap();
    let id = vacancy(&mut conn);
    let source = generation_source(&conn, id).unwrap();
    let snapshot = store::backup::export(&mut conn).unwrap();
    store::backup::restore(&mut conn, &snapshot).unwrap();
    assert!(append_generated(&mut conn, &source, None, technical()).is_err());
    assert!(workspace::list_applications(&conn).unwrap().is_empty());
    let source = generation_source(&conn, id).unwrap();
    let plan = save(&mut conn, id, None, vec![question(vec![])]).unwrap();
    conn.execute_batch(
        "CREATE TEMP TRIGGER fail_append BEFORE UPDATE ON interview_preparation
        BEGIN SELECT RAISE(ABORT, 'Unable to append'); END;",
    )
    .unwrap();
    assert!(append_generated(&mut conn, &source, Some(&plan.revision), technical()).is_err());
    assert_eq!(get(&conn, id).unwrap(), Some(plan));
}

#[test]
fn migration_from_v16_preserves_case_links_and_opening_saved_answers() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("interview.sqlite3");
    let mut conn = store::open(&path).unwrap();
    let id = vacancy(&mut conn);
    let case = store::save_story(
        &mut conn,
        Story {
            id: None,
            title: "Release checks".into(),
            action: "Added a staging smoke test".into(),
            result: "Caught a broken build".into(),
            skills: vec!["Rust".into()],
        },
    )
    .unwrap();
    let report_before = store::report(&mut conn, id).unwrap();
    store::drop_v17_tables(&conn);
    conn.execute_batch("PRAGMA user_version=16").unwrap();
    drop(conn);

    let mut conn = store::open(&path).unwrap();
    assert_eq!(store::report(&mut conn, id).unwrap(), report_before);
    assert_eq!(get(&conn, id).unwrap(), None);
    let saved = save(&mut conn, id, None, vec![question(vec![case])]).unwrap();
    drop(conn);

    let mut conn = store::open(&path).unwrap();
    assert_eq!(store::report(&mut conn, id).unwrap(), report_before);
    assert_eq!(get(&conn, id).unwrap(), Some(saved));
    assert_eq!(
        workspace::list_applications(&conn).unwrap(),
        [workspace::Application {
            vacancy_id: id,
            status: workspace::Status::Planned,
            next_action: String::new(),
        }]
    );
    assert_eq!(
        conn.query_row(
            "SELECT count(*) FROM application_event WHERE vacancy_id=?1",
            [id],
            |row| row.get::<_, i64>(0),
        )
        .unwrap(),
        1
    );
    store::delete_job(&mut conn, id).unwrap();
    assert!(get(&conn, id).is_err());
    let tx = conn.transaction().unwrap();
    assert!(snapshot(&tx).unwrap().is_empty());
}

#[test]
fn edits_use_revision_and_leave_status_deadline_and_history_intact() {
    let mut conn = store::open(Path::new(":memory:")).unwrap();
    let id = vacancy(&mut conn);
    let application = workspace::Application {
        vacancy_id: id,
        status: workspace::Status::Interview,
        next_action: "Meet the team".into(),
    };
    workspace::save_tracked_application(
        &mut conn,
        workspace::Application {
            vacancy_id: id,
            status: application.status,
            next_action: application.next_action.clone(),
        },
        Some("2030-01-01".into()),
        None,
    )
    .unwrap();
    let tracker = serde_json::to_value(workspace::tracker_details(&conn).unwrap()).unwrap();
    let first = save(&mut conn, id, None, vec![question(vec![])]).unwrap();
    let mut edited = question(vec![]);
    edited.clarifications.push(Clarification {
        question: edited.follow_up.take().unwrap(),
        answer: "I tested a failing container health check.".into(),
    });
    edited.answer = "I added a staging check and verified it on a failing container.".into();
    let second = save(&mut conn, id, Some(&first.revision), vec![edited.clone()]).unwrap();
    assert_ne!(first.revision, second.revision);
    assert!(save(&mut conn, id, None, vec![edited.clone()]).is_err());
    assert!(save(&mut conn, id, Some(&first.revision), vec![edited]).is_err());
    assert_eq!(get(&conn, id).unwrap(), Some(second));
    assert_eq!(workspace::list_applications(&conn).unwrap(), [application]);
    assert_eq!(
        serde_json::to_value(workspace::tracker_details(&conn).unwrap()).unwrap(),
        tracker
    );
}

#[test]
fn preparation_write_failure_does_not_create_an_application_or_event() {
    let mut conn = store::open(Path::new(":memory:")).unwrap();
    let id = vacancy(&mut conn);
    conn.execute_batch(
        "CREATE TEMP TRIGGER fail_interview BEFORE INSERT ON interview_preparation
         BEGIN SELECT RAISE(ABORT, 'Unable to save preparation'); END;",
    )
    .unwrap();
    assert!(save(&mut conn, id, None, vec![question(vec![])]).is_err());
    assert_eq!(get(&conn, id).unwrap(), None);
    assert!(workspace::list_applications(&conn).unwrap().is_empty());
    assert_eq!(
        conn.query_row("SELECT count(*) FROM application_event", [], |row| {
            row.get::<_, i64>(0)
        })
        .unwrap(),
        0
    );
}

fn feedback() -> review::Review {
    serde_json::from_value(serde_json::json!({
        "mistakes":[{"quote":"always faster","explanation":"Maintaining an index can slow down writes."}],
        "omissions":["Discuss the query plan."],
        "followUps":["How would you measure the difference?"]
    })).unwrap()
}

#[test]
fn review_preserves_other_answers_survives_restart_and_backup_and_expires_on_edit() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("review.sqlite3");
    let mut conn = store::open(&path).unwrap();
    let id = vacancy(&mut conn);
    let mut items = vec![question(vec![])];
    items.extend(technical());
    let saved = save(&mut conn, id, None, items.clone()).unwrap();
    let source = generation_source(&conn, id).unwrap();
    let mut item = items[1].clone();
    item.answer = "Writes are always faster with indexes.".into();
    let reviewed = review::finish(
        &mut conn,
        &source,
        &saved.revision,
        1,
        item.clone(),
        feedback(),
    )
    .unwrap();
    item.review = Some(feedback());
    items[1] = item;
    assert_eq!(reviewed.questions, items);
    assert_ne!(reviewed.revision, saved.revision);
    drop(conn);

    let mut conn = store::open(&path).unwrap();
    assert_eq!(get(&conn, id).unwrap(), Some(reviewed));
    let copy = store::backup::export(&mut conn).unwrap();
    store::backup::restore(&mut conn, &copy).unwrap();
    let restored = get(&conn, id).unwrap().unwrap();
    assert_eq!(restored.questions, items);
    let mut broken: serde_json::Value = serde_json::from_str(&copy).unwrap();
    broken["interviewPreparations"][0]["questions"][1]["review"]["mistakes"][0]["quote"] =
        "unrelated".into();
    assert!(store::backup::restore(&mut conn, &broken.to_string()).is_err());
    assert_eq!(get(&conn, id).unwrap().as_ref(), Some(&restored));

    items[0].answer.push_str(" More evidence.");
    let edited = save(&mut conn, id, Some(&restored.revision), items.clone()).unwrap();
    assert_eq!(edited.questions[1].review, Some(feedback()));
    items[1].answer = "Writes are not always faster with indexes.".into();
    let edited = save(&mut conn, id, Some(&edited.revision), items).unwrap();
    assert!(edited.questions[1].review.is_none());
}

#[test]
fn review_rejects_wrong_question_stale_state_and_failed_writes() {
    let mut conn = store::open(Path::new(":memory:")).unwrap();
    let id = vacancy(&mut conn);
    let saved = save(&mut conn, id, None, technical()).unwrap();
    let source = generation_source(&conn, id).unwrap();
    let mut item = saved.questions[0].clone();
    assert!(review::checked_questions(&conn, id, &saved.revision, 0, &item).is_err());
    item.answer = "Writes are always faster with indexes.".into();
    assert!(review::checked_questions(&conn, id, &saved.revision, 2, &item).is_err());
    assert!(review::checked_questions(&conn, id, &saved.revision, 99, &item).is_err());
    let mut forged = item.clone();
    forged.topic = "Other topic".into();
    assert!(review::checked_questions(&conn, id, &saved.revision, 0, &forged).is_err());
    let updated = save(&mut conn, id, Some(&saved.revision), saved.questions).unwrap();
    assert!(
        review::finish(
            &mut conn,
            &source,
            &saved.revision,
            0,
            item.clone(),
            feedback()
        )
        .is_err()
    );
    conn.execute("DELETE FROM vacancy_skill WHERE vacancy_id=?1", [id])
        .unwrap();
    assert!(
        review::finish(
            &mut conn,
            &source,
            &updated.revision,
            0,
            item.clone(),
            feedback()
        )
        .is_err()
    );
    let source = generation_source(&conn, id).unwrap();
    conn.execute_batch(
        "CREATE TEMP TRIGGER fail_review BEFORE UPDATE ON interview_preparation
        BEGIN SELECT RAISE(ABORT, 'Unable to save review'); END;",
    )
    .unwrap();
    assert!(review::finish(&mut conn, &source, &updated.revision, 0, item, feedback()).is_err());
    assert_eq!(get(&conn, id).unwrap(), Some(updated));
}

fn prompts(questions: &[&str]) -> review::Review {
    serde_json::from_value(serde_json::json!({
        "mistakes": [], "omissions": [], "followUps": questions
    }))
    .unwrap()
}

fn reviewed_question(conn: &mut Connection) -> (i64, GenerationSource, Preparation) {
    let id = vacancy(conn);
    let source = generation_source(conn, id).unwrap();
    let mut item = technical().remove(0);
    item.answer = "I check the query plan.".into();
    let saved = save(conn, id, None, vec![item.clone()]).unwrap();
    let plan = review::finish(
        conn,
        &source,
        &saved.revision,
        0,
        item,
        prompts(&["Which plan?", "Why?"]),
    )
    .unwrap();
    (id, source, plan)
}

fn turn(parent: Option<usize>, follow_up_index: usize, answer: &str) -> review::FollowUp {
    review::FollowUp {
        index: 0,
        parent,
        follow_up_index,
        answer: answer.into(),
    }
}

#[test]
fn interview_branches_survive_reopen_restore_and_repeat_review_but_not_an_answer_edit() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("branches.sqlite3");
    let mut conn = store::open(&path).unwrap();
    let (id, source, plan) = reviewed_question(&mut conn);
    let first = turn(None, 0, "The estimated plan.")
        .finish(
            &mut conn,
            &source,
            &plan.revision,
            prompts(&["Why estimated?"]),
        )
        .unwrap();
    let other = turn(None, 1, "To verify the scan.")
        .finish(
            &mut conn,
            &source,
            &first.revision,
            prompts(&["Which scan?"]),
        )
        .unwrap();
    let nested = turn(Some(0), 0, "To avoid executing writes.")
        .finish(
            &mut conn,
            &source,
            &other.revision,
            prompts(&["What is the trade-off?"]),
        )
        .unwrap();
    let mut root = nested.questions[0].clone();
    root.turns.clear();
    root.review = None;
    let updated = review::finish(
        &mut conn,
        &source,
        &nested.revision,
        0,
        root,
        prompts(&["WHICH PLAN!", "A?", "B?", "C?"]),
    )
    .unwrap();
    let item = &updated.questions[0];
    assert_eq!(
        item.review,
        Some(prompts(&["Which plan?", "A?", "B?", "C?", "Why?"]))
    );
    assert_eq!(item.turns, nested.questions[0].turns);
    drop(conn);

    let mut conn = store::open(&path).unwrap();
    assert_eq!(get(&conn, id).unwrap().as_ref(), Some(&updated));
    let copy = store::backup::export(&mut conn).unwrap();
    store::backup::restore(&mut conn, &copy).unwrap();
    let restored = get(&conn, id).unwrap().unwrap();
    assert_eq!(restored.questions, updated.questions);
    for (field, value) in [
        ("parent", serde_json::json!(2)),
        ("parent", serde_json::json!(1)),
        ("question", serde_json::json!("Unknown?")),
        ("answer", serde_json::json!(" ")),
    ] {
        let mut backup: serde_json::Value = serde_json::from_str(&copy).unwrap();
        backup["interviewPreparations"][0]["questions"][0]["turns"][2][field] = value;
        assert!(store::backup::restore(&mut conn, &backup.to_string()).is_err());
    }
    let mut forged = restored.questions;
    forged[0].turns[0].answer = "Tampered answer".into();
    let saved = save(&mut conn, id, Some(&restored.revision), forged).unwrap();
    assert_eq!(saved.questions, updated.questions);
    let mut edited = saved.questions;
    edited[0].answer = "Revised answer.".into();
    let saved = save(&mut conn, id, Some(&saved.revision), edited).unwrap();
    assert_eq!(saved.questions[0].review, None);
    assert!(saved.questions[0].turns.is_empty());
}

#[test]
fn invalid_stale_or_aborted_follow_up_never_changes_the_saved_branch() {
    let mut conn = store::open(Path::new(":memory:")).unwrap();
    let (id, source, plan) = reviewed_question(&mut conn);
    for request in [
        turn(None, 0, " "),
        turn(None, 0, &"я".repeat(2001)),
        turn(Some(0), 0, "ok"),
        turn(None, 2, "ok"),
    ] {
        assert!(request.context(&conn, id, &plan.revision).is_err());
    }
    // Stopping after preparation (cancelled model request) leaves no pending turn.
    turn(None, 0, "Sample")
        .context(&conn, id, &plan.revision)
        .unwrap();
    assert_eq!(get(&conn, id).unwrap().as_ref(), Some(&plan));
    assert!(
        turn(None, 0, "Sample")
            .finish(&mut conn, &source, &plan.revision, feedback())
            .is_err()
    );
    let next = turn(None, 0, "Sample")
        .finish(&mut conn, &source, &plan.revision, prompts(&["Elaborate?"]))
        .unwrap();
    assert!(
        turn(None, 0, "Again")
            .context(&conn, id, &next.revision)
            .is_err()
    );
    assert!(
        turn(None, 1, "Answer")
            .finish(&mut conn, &source, &plan.revision, prompts(&["Different?"]))
            .is_err()
    );
    assert!(
        turn(Some(0), 0, "More")
            .finish(
                &mut conn,
                &source,
                &next.revision,
                prompts(&["WHICH PLAN?"])
            )
            .is_err()
    );
    conn.execute_batch(
        "CREATE TEMP TRIGGER abort_follow_up BEFORE UPDATE ON interview_preparation
        BEGIN SELECT RAISE(ABORT, 'Storage unavailable'); END;",
    )
    .unwrap();
    assert!(
        turn(None, 1, "Answer")
            .finish(&mut conn, &source, &next.revision, prompts(&["Different?"]))
            .is_err()
    );
    conn.execute_batch("DROP TRIGGER abort_follow_up").unwrap();
    conn.execute("DELETE FROM vacancy_skill WHERE vacancy_id=?1", [id])
        .unwrap();
    assert!(
        turn(None, 1, "Answer")
            .finish(&mut conn, &source, &next.revision, prompts(&["Different?"]))
            .is_err()
    );
    assert_eq!(get(&conn, id).unwrap(), Some(next));
}

#[test]
fn all_32_follow_up_answers_can_belong_to_one_branch() {
    let mut conn = store::open(Path::new(":memory:")).unwrap();
    let (id, source, mut plan) = reviewed_question(&mut conn);
    for i in 0usize..32 {
        let next = turn(i.checked_sub(1), 0, "This is my answer.");
        let (_, _, history) = next.context(&conn, id, &plan.revision).unwrap();
        assert_eq!(history.len(), i + 1);
        plan = next
            .finish(
                &mut conn,
                &source,
                &plan.revision,
                prompts(&[&format!("Probe {i}?")]),
            )
            .unwrap();
    }
    assert!(
        turn(Some(31), 0, "More")
            .context(&conn, id, &plan.revision)
            .is_err()
    );
    assert!(
        turn(None, 1, "A sibling")
            .context(&conn, id, &plan.revision)
            .is_err()
    );
    assert_eq!(plan.questions[0].turns.len(), 32);
}

#[test]
fn answer_takes_reopen_newest_first_and_are_scoped_to_one_vacancy_and_prompt() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("takes.sqlite3");
    let mut conn = store::open(&path).unwrap();
    let (id, _, plan) = reviewed_question(&mut conn);
    let other = vacancy(&mut conn);
    let wav = vec![1; 32046];
    let first = takes::save(&mut conn, id, &plan.revision, 0, &[], "First attempt", &wav).unwrap();
    let second = takes::save(
        &mut conn,
        id,
        &plan.revision,
        0,
        &[],
        "Second attempt",
        &[2; 46],
    )
    .unwrap();
    assert_eq!(get(&conn, id).unwrap().as_ref(), Some(&plan));
    assert!(takes::list(&conn, other).unwrap().is_empty());
    assert!(takes::audio(&conn, other, first.recording_id).is_err());
    assert!(takes::delete(&conn, other, first.recording_id).is_err());
    let mut edited = plan.questions.clone();
    edited[0].question = "Something else?".into();
    assert!(save(&mut conn, id, Some(&plan.revision), edited).is_err());
    let mut edited = plan.questions;
    edited[0].answer = "A polished written answer.".into();
    save(&mut conn, id, Some(&plan.revision), edited).unwrap();
    drop(conn);
    let mut conn = store::open(&path).unwrap();
    let history = takes::list(&conn, id).unwrap();
    assert_eq!(serde_json::to_value(&history[1]).unwrap()["seconds"], 2);
    assert_eq!(takes::audio(&conn, id, first.recording_id).unwrap(), wav);
    takes::delete(&conn, id, second.recording_id).unwrap();
    assert!(takes::audio(&conn, id, second.recording_id).is_err());
    assert_eq!(history, [second, first]);
    assert_eq!(takes::list(&conn, id).unwrap(), history[1..]);
    store::delete_job(&mut conn, id).unwrap();
    assert!(takes::list(&conn, id).unwrap().is_empty());
}

#[test]
fn answer_takes_validate_the_full_follow_up_path_and_rollback_failed_writes() {
    let mut conn = store::open(Path::new(":memory:")).unwrap();
    let (id, source, plan) = reviewed_question(&mut conn);
    let next = turn(None, 0, "The estimated plan.")
        .finish(
            &mut conn,
            &source,
            &plan.revision,
            prompts(&["Why estimated?"]),
        )
        .unwrap();
    let revision = &next.revision;
    let wav = [1; 46];
    let path = ["Which plan?".into(), "Why estimated?".into()];
    let wrong = ["Why?".into(), "Why estimated?".into()];
    assert!(takes::save(&mut conn, id, &plan.revision, 0, &[], "Stale", &wav).is_err());
    assert!(takes::save(&mut conn, id, revision, 1, &[], "Wrong", &wav).is_err());
    assert!(takes::save(&mut conn, id, revision, 0, &wrong, "Wrong", &wav).is_err());
    assert!(takes::save(&mut conn, id, revision, 0, &path[1..], "Wrong", &wav).is_err());
    assert!(takes::save(&mut conn, id, revision, 0, &path, " ", &wav).is_err());
    let take = takes::save(
        &mut conn,
        id,
        revision,
        0,
        &path,
        "Private transcript",
        &wav,
    )
    .unwrap();
    conn.execute_batch(
        "CREATE TEMP TRIGGER fail_take AFTER INSERT ON interview_take
         BEGIN SELECT RAISE(ABORT, 'Unable to save recording'); END;",
    )
    .unwrap();
    assert!(takes::save(&mut conn, id, revision, 0, &[], "Failed", &wav).is_err());
    assert_eq!(takes::list(&conn, id).unwrap(), [take]);
    assert_eq!(get(&conn, id).unwrap().as_ref(), Some(&next));
    let backup = store::backup::export(&mut conn).unwrap();
    assert!(!backup.contains("Private transcript"));
    store::backup::restore(&mut conn, &backup).unwrap();
    assert!(takes::list(&conn, id).unwrap().is_empty());
}

#[test]
fn speech_delivery_is_scoped_to_the_recording_and_survives_failed_reanalysis() {
    let mut conn = store::open(Path::new(":memory:")).unwrap();
    let (id, _, plan) = reviewed_question(&mut conn);
    let other = vacancy(&mut conn);
    let add = |db: &mut Connection, text| {
        takes::save(db, id, &plan.revision, 0, &[], text, &[1; 46])
            .unwrap()
            .recording_id
    };
    let first = add(&mut conn, "One");
    let second = add(&mut conn, "Two");
    let delivery = serde_json::json!({"feedback":{"pace":"Private advice"}});
    assert!(takes::speech_input(&conn, other, first).is_err());
    assert!(takes::save_delivery(&conn, other, first, &delivery).is_err());
    takes::save_delivery(&conn, id, first, &delivery).unwrap();
    let rows = takes::list(&conn, id).unwrap();
    assert_eq!(rows[0].recording_id, second);
    assert!(
        serde_json::to_value(&rows[0])
            .unwrap()
            .get("delivery")
            .is_none()
    );
    assert_eq!(
        serde_json::to_value(&rows[1]).unwrap()["delivery"],
        delivery
    );
    assert!(
        !store::backup::export(&mut conn)
            .unwrap()
            .contains("Private advice")
    );
    conn.execute_batch(
        "CREATE TEMP TRIGGER fail_delivery AFTER UPDATE OF delivery ON interview_take
         BEGIN SELECT RAISE(ABORT, 'Write failed'); END;",
    )
    .unwrap();
    assert!(takes::save_delivery(&conn, id, first, &serde_json::json!({})).is_err());
    assert_eq!(takes::list(&conn, id).unwrap(), rows);
    assert_eq!(get(&conn, id).unwrap().as_ref(), Some(&plan));
    conn.execute_batch("DROP TRIGGER fail_delivery").unwrap();
    takes::delete(&conn, id, first).unwrap();
    let third = add(&mut conn, "Three");
    assert_ne!(first, third);
    assert!(takes::speech_input(&conn, id, first).is_err());
    assert!(takes::save_delivery(&conn, id, first, &delivery).is_err());
    let remaining = takes::list(&conn, id).unwrap();
    assert_eq!(remaining.len(), 2);
    assert!(
        remaining
            .iter()
            .all(|row| serde_json::to_value(row).unwrap().get("delivery").is_none())
    );
}

#[test]
fn answer_takes_page_the_full_branch_and_load_only_selected_details() {
    let mut conn = store::open(Path::new(":memory:")).unwrap();
    let (id, _, plan) = reviewed_question(&mut conn);
    let other = vacancy(&mut conn);
    let main = takes::save(&mut conn, id, &plan.revision, 0, &[], "Private", &[1; 46]).unwrap();
    let branch = ["Почему?".to_owned(), "Какая БД?".to_owned()];
    let sibling = ["Когда?".to_owned(), "Какая БД?".to_owned()];
    for index in 1..=43 {
        let path = if index == 2 { &sibling } else { &branch };
        conn.execute(
            "INSERT INTO interview_take(vacancy_id,question_index,path,transcript,wav)
             VALUES (?1,0,?2,'Private',zeroblob(46))",
            params![id, serde_json::to_string(path).unwrap()],
        )
        .unwrap();
    }
    assert_eq!(takes::counts(&conn, id, 2).unwrap(), [44, 0]);
    assert_eq!(takes::counts(&conn, other, 2).unwrap(), [0, 0]);
    assert_eq!(takes::get(&conn, id, main.recording_id).unwrap(), main);
    assert!(takes::get(&conn, other, main.recording_id).is_err());
    let page = |index, path: &[String], query: &str, before, selected| {
        let page = takes::options(&conn, id, index, path, "ru", query, before, selected).unwrap();
        let output = serde_json::to_value(page).unwrap();
        assert!(!output.to_string().contains("Private"));
        assert!(output["items"].as_array().unwrap().len() <= 20);
        output
    };
    assert_eq!(page(1, &[], "", None, None)["items"], serde_json::json!([]));
    let first = page(0, &[], "", None, None);
    assert_eq!(first["selected"], main.recording_id);
    assert_eq!(first["items"].as_array().unwrap().len(), 20);
    assert_eq!(first["more"], true);
    let collect = |path: &[String], query: &str, selected| {
        let mut seen = HashSet::new();
        let mut cursor = None;
        let mut pinned = selected;
        loop {
            let next = page(0, path, query, cursor, pinned);
            if cursor.is_none() {
                pinned = next["selected"].as_i64();
            }
            for choice in next["items"].as_array().unwrap() {
                assert!(seen.insert(choice["value"].as_str().unwrap().to_owned()));
            }
            cursor = next["before"].as_i64();
            if cursor.is_none() {
                break;
            }
        }
        seen
    };
    assert_eq!(collect(&[], "", None).len(), 44);
    assert_eq!(collect(&branch, "", None).len(), 42);
    assert_eq!(collect(&sibling, "", None).len(), 1);
    assert_eq!(collect(&[], "кАКая   бд", None).len(), 43);
    let number = page(0, &[], "УТОЧНЕНИЕ 22 ·", None, None);
    let chosen = number["items"][0]["value"]
        .as_str()
        .unwrap()
        .parse()
        .unwrap();
    assert_eq!(number["items"].as_array().unwrap().len(), 1);
    assert_eq!(page(0, &[], "", None, Some(chosen))["selected"], chosen);
    assert_eq!(collect(&[], "", Some(chosen)).len(), 44);
    takes::delete(&conn, id, chosen).unwrap();
    assert_eq!(
        page(0, &[], "", None, Some(chosen))["selected"],
        main.recording_id
    );
    assert_eq!(takes::counts(&conn, id, 1).unwrap(), [43]);
}
