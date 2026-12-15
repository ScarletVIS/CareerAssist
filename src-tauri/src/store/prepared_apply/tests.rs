use super::*;
use crate::store::{self, backup, intake, workspace};
use std::path::Path;

const LINK: &str = "https://spb.hh.ru/vacancy/242?from=search";
const APPLY: &str = "https://hh.ru/applicant/vacancy_response?vacancyId=242";

fn setup(path: &Path) -> (Connection, Request) {
    let mut db = store::open(path).unwrap();
    let id = intake::save(
        &mut db,
        &intake::Draft {
            title: "Engineer".into(),
            company: "Example".into(),
            url: LINK.into(),
            description: "Fixture description".into(),
            skills: vec!["Rust".into()],
            application_url: None,
            published_at: None,
            metadata: None,
        },
    )
    .unwrap()
    .id;
    let list = candidates(&mut db).unwrap();
    let card = serde_json::to_value(&list.cards[0]).unwrap();
    assert_eq!(card["url"], APPLY);
    assert_eq!(card["id"], id);
    assert_eq!(card["applied"], false);
    (
        db,
        Request {
            id,
            url: APPLY.into(),
            revision: list.revision,
            resume: "My CV".into(),
            letter: "My Letter".into(),
            sources: Sources::default(),
        },
    )
}

#[test]
fn browser_handoff_commits_a_single_event_both_versions_and_source_links() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("profile.db");
    let (mut db, mut request) = setup(&path);
    workspace::save_tracked_application(
        &mut db,
        workspace::Application {
            vacancy_id: request.id,
            status: workspace::Status::Planned,
            next_action: "Follow up".into(),
        },
        Some("2030-01-01".into()),
    )
    .unwrap();
    db.execute(
        "INSERT INTO story(id,title,action,result) VALUES(3,'Migration','Built','Deployed')",
        [],
    )
    .unwrap();
    request.sources.case_ids.push(3);
    apply(&mut db, &request, |url| {
        assert_eq!(url, APPLY);
        Ok(())
    })
    .unwrap();
    drop(db);
    let mut db = store::open(&path).unwrap();
    assert!(candidates(&mut db).unwrap().cards.is_empty());
    assert!(apply(&mut db, &request, |_| panic!("duplicate launch")).is_err());
    assert!(tracker_blocks_source(&db, "https://hh.ru/vacancy/242").unwrap());
    let app = workspace::list_applications(&db).unwrap().pop().unwrap();
    assert_eq!(app.status, workspace::Status::Applied);
    assert_eq!(app.next_action, "Follow up");
    let docs = documents::list(&db, Some(request.id)).unwrap();
    assert_eq!(docs.len(), 2);
    assert_eq!(docs[0].body, request.letter);
    assert!(docs[0].sources.is_empty());
    assert_eq!(docs[1].body, request.resume);
    assert_eq!(docs[1].sources[0].title, "Migration");
    assert!(docs.iter().all(|v| v.sent_at.is_some()));
    let copy = backup::export(&mut db).unwrap();
    backup::restore(&mut db, &copy).unwrap();
    assert_eq!(docs, documents::list(&db, Some(request.id)).unwrap());
}

#[test]
fn rejected_launch_and_invalid_second_document_roll_back_entire_click() {
    let (mut db, mut request) = setup(Path::new(":memory:"));
    assert!(apply(&mut db, &request, |_| Err("test launch failed".into())).is_err());
    assert_eq!(candidates(&mut db).unwrap().cards.len(), 1);
    request.sources.letter_case_ids.push(999);
    assert!(apply(&mut db, &request, |_| panic!("stale case")).is_err());
    assert!(documents::all(&db).unwrap().is_empty());
    assert!(workspace::list_applications(&db).unwrap().is_empty());
}

#[test]
fn stale_click_cannot_open_a_different_destination_or_a_restored_collection() {
    let (mut db, mut request) = setup(Path::new(":memory:"));
    request.url = "https://elsewhere.example/job".into();
    assert!(apply(&mut db, &request, |_| panic!("untrusted redirect")).is_err());
    request.url = APPLY.into();
    let copy = backup::export(&mut db).unwrap();
    backup::restore(&mut db, &copy).unwrap();
    assert!(apply(&mut db, &request, |_| panic!("stale snapshot")).is_err());
    assert!(documents::all(&db).unwrap().is_empty());
}

#[test]
fn a_reservation_by_either_sender_hides_the_origin_and_blocks_late_clicks() {
    let (mut db, request) = setup(Path::new(":memory:"));
    db.execute(
        "INSERT INTO external_apply_job(hh_url,search_id,draft,status)
        VALUES('https://hh.ru/vacancy/242',1,'{}','pending')",
        [],
    )
    .unwrap();
    assert!(candidates(&mut db).unwrap().cards.is_empty());
    assert!(apply(&mut db, &request, |_| panic!("reserved")).is_err());
    db.execute("UPDATE external_apply_job SET status='skipped'", [])
        .unwrap();
    assert_eq!(candidates(&mut db).unwrap().cards.len(), 1);
    db.execute(
        "INSERT INTO vacancy_intake_key(vacancy_id,kind,value)
        VALUES(?1,'telegram','https://t.me/job_channel/2')",
        [request.id],
    )
    .unwrap();
    db.execute(
        "INSERT INTO telegram_apply_job(post_url,channel_id,title,description,status)
        VALUES('https://t.me/job_channel/2',1,'Engineer','Fixture','uncertain')",
        [],
    )
    .unwrap();
    assert!(candidates(&mut db).unwrap().cards.is_empty());
}

#[test]
fn only_valid_https_sources_are_opened() {
    for url in [
        "http://jobs.example",
        "file:///tmp/x",
        "https://u:p@example.com",
        "javascript:alert(1)",
    ] {
        assert!(destination(url).is_none());
    }
    let other = "https://not-hh.ru/vacancy/44";
    assert_eq!(destination(other).as_deref(), Some(other));
}

#[test]
fn manual_handoff_wins_over_a_form_already_being_inspected() {
    use crate::store::external_apply;
    let (mut db, request) = setup(Path::new(":memory:"));
    db.execute_batch(
        "INSERT INTO vacancy_search(id,provider,input,contact,interval_minutes,result_limit,enabled,next_at)
           VALUES(1,'hh','Engineer','',60,5,1,0);
         INSERT INTO document_version(id,kind,body) VALUES(20,'resume','Base résumé');
         UPDATE external_apply_rule SET enabled=1,search_id=1,resume_id=20;"
    ).unwrap();
    let draft = intake::Draft {
        title: "Engineer".into(),
        company: "Example".into(),
        url: "https://hh.ru/vacancy/242".into(),
        description: "Short copy".into(),
        skills: vec![],
        application_url: None,
        published_at: None,
        metadata: None,
    };
    db.execute(
        "INSERT INTO vacancy_search_post(search_id,url,draft) VALUES(1,?1,?2)",
        rusqlite::params![draft.url, serde_json::to_string(&draft).unwrap()],
    )
    .unwrap();
    let work = external_apply::next(&mut db).unwrap().unwrap();
    apply(&mut db, &request, |_| Ok(())).unwrap();
    assert!(!external_apply::reserve(&mut db, &work, "https://example.org/jobs/242").unwrap());
}

#[test]
fn hidden_closed_and_url_less_jobs_cannot_launch_a_browser() {
    let (mut db, request) = setup(Path::new(":memory:"));
    db.execute(
        "INSERT INTO vacancy_inbox(vacancy_id,provider,status) VALUES(?,'hh','hidden')",
        [request.id],
    )
    .unwrap();
    assert!(candidates(&mut db).unwrap().cards.is_empty());
    db.execute("DELETE FROM vacancy_inbox", []).unwrap();
    db.execute(
        "INSERT INTO application(vacancy_id,status,next_action) VALUES(?,'closed','')",
        [request.id],
    )
    .unwrap();
    assert!(candidates(&mut db).unwrap().cards.is_empty());
    db.execute("DELETE FROM application", []).unwrap();
    db.execute("UPDATE vacancy_intake SET reviewed_url=''", [])
        .unwrap();
    assert_eq!(candidates(&mut db).unwrap().cards[0].url, "");
    assert!(apply(&mut db, &request, |_| panic!("removed link")).is_err());
}

#[test]
fn ranks_all_eligible_ids_before_paging_and_honors_archive_only_for_an_explicit_job() {
    let (mut db, request) = setup(Path::new(":memory:"));
    db.execute_batch(
        "WITH RECURSIVE seq(n) AS (SELECT 2 UNION ALL SELECT n+1 FROM seq WHERE n<46)
         INSERT INTO vacancy(id,title,company) SELECT n,'Role '||n,'Example' FROM seq;
         INSERT INTO skill(name,normalized) VALUES('SQL','sql'),('Kotlin','kotlin');
         INSERT INTO profile_skill SELECT 1,id FROM skill WHERE normalized IN ('rust','sql');
         INSERT INTO vacancy_skill SELECT 2,id FROM skill WHERE normalized IN ('rust','sql');
         INSERT INTO vacancy_skill SELECT 3,id FROM skill WHERE normalized='rust';
         INSERT INTO vacancy_skill SELECT 4,id FROM skill WHERE normalized='kotlin';
         INSERT INTO vacancy_inbox(vacancy_id,provider,status) VALUES(46,'hh','hidden');
         UPDATE vacancy_age SET added_at=unixepoch()-32*86400 WHERE vacancy_id=1;",
    )
    .unwrap();
    let first = candidate_page(&mut db, 0, None, None).unwrap();
    assert_eq!(first.total, 44);
    assert_eq!(first.cards.len(), PAGE_SIZE);
    assert_eq!(first.cards[0].card.id, 2); // Same 100% fit, more matched skills
    assert_eq!(first.cards[1].card.id, 3);
    assert_eq!(first.cards[2].card.id, 4); // Zero fit is ahead of unscored vacancies
    assert_eq!(first.cards[3].card.id, 45);
    let last = candidate_page(&mut db, usize::MAX, None, None).unwrap();
    assert_eq!((last.total, last.offset, last.cards.len()), (44, 40, 4));
    assert_eq!(last.cards.last().unwrap().card.id, 5);
    let focus = candidate_page(&mut db, 0, Some(5), Some(5)).unwrap();
    assert_eq!(focus.offset, 40);
    assert_eq!(focus.cards.last().unwrap().card.id, 5);
    let hidden = candidate_page(&mut db, 0, Some(46), Some(46)).unwrap();
    assert_eq!(hidden.total, 44);
    let deep = candidate_page(&mut db, 40, Some(request.id), Some(request.id)).unwrap();
    assert_eq!((deep.total, deep.offset), (45, 0));
    assert_eq!(deep.cards[2].card.id, request.id);
    assert_eq!(deep.cards[2].url, APPLY);
    let following = candidate_page(&mut db, 20, None, Some(request.id)).unwrap();
    assert_eq!((following.total, following.offset), (45, 20));
    assert_eq!(
        following.cards[0].card.id,
        deep.cards.last().unwrap().card.id - 1
    );
    apply(&mut db, &request, |_| Ok(())).unwrap();
    let stale = candidate_page(&mut db, 0, Some(request.id), Some(request.id)).unwrap();
    assert_eq!(stale.total, 44);
    assert!(stale.cards.iter().all(|item| item.card.id != request.id));
}
