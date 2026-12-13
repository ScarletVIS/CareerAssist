use super::*;
use crate::store::{self, intake};
use std::path::Path;

const LONG: &str = "Rust engineer for a distributed infrastructure team. Build observable services, review system designs, and maintain reliable deployment pipelines with a small platform team.";

fn listing(channel: &str, post_id: i64, description: &str) -> Draft {
    Draft {
        title: description.lines().next().unwrap().to_owned(),
        description: description.into(),
        url: format!("https://t.me/{channel}/{post_id}"),
        company: String::new(),
        skills: Vec::new(),
        metadata: None,
    }
}

fn open() -> Connection {
    store::open(Path::new(":memory:")).unwrap()
}

#[test]
fn scheduled_channel_retry_leaves_a_post_pending_and_yields_to_untried_posts() {
    let mut conn = open();
    save(&conn, "@engineering_jobs", 5, "", true).unwrap();
    let check = begin(&conn, "engineering_jobs", 1_000, true)
        .unwrap()
        .unwrap();
    let first = listing("engineering_jobs", 11, "Build infrastructure in Rust.");
    let second = listing("engineering_jobs", 12, "Design media software with C++.");
    complete(
        &mut conn,
        &check,
        1_000,
        Ok(&[second.clone(), first.clone()]),
    )
    .unwrap();
    assert_eq!(
        pending_for_source(&conn, &check, 1).unwrap(),
        std::slice::from_ref(&first)
    );

    mark_schedule_attempt(&conn, &check, &first.url, 1_001).unwrap();
    assert_eq!(
        pending_for_source(&conn, &check, 1).unwrap(),
        std::slice::from_ref(&second)
    );
    assert!(is_pending(&conn, &check, &first.url).unwrap());
}

#[test]
fn channels_reopen_with_their_filter_status_and_pending_items() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("channels.sqlite3");
    let mut conn = store::open(&path).unwrap();
    let channel = save(&conn, "https://t.me/s/Engineering_Jobs/", 5, " Rust ", true).unwrap();
    assert_eq!(channel.channel, "engineering_jobs");
    assert_eq!(channel.filter, "Rust");
    assert_eq!(due(&conn, 50).unwrap(), ["engineering_jobs"]);
    assert!(save(&conn, "@engineering_jobs", 4, "", true).is_err());
    let check = begin(&conn, &channel.channel, 50, false).unwrap().unwrap();
    let post = listing(
        &channel.channel,
        100,
        "Senior RUST engineer\nBuild services.",
    );
    let excluded = listing(&channel.channel, 101, "Office manager");
    let counts = complete(&mut conn, &check, 51, Ok(&[post.clone(), excluded])).unwrap();
    assert_eq!(
        counts,
        ScanResult {
            added: 1,
            existing: 0
        }
    );
    drop(conn);

    let mut conn = store::open(&path).unwrap();
    let [channel]: [Channel; 1] = list(&conn).unwrap().try_into().unwrap();
    assert_eq!(channel.pending, 1);
    assert_eq!(channel.last_checked, Some(51));
    assert!(channel.last_error.is_none());
    assert!(due(&conn, 350).unwrap().is_empty());
    assert_eq!(due(&conn, 351).unwrap(), ["engineering_jobs"]);
    assert_eq!(
        pending(&conn, &channel.channel).unwrap(),
        std::slice::from_ref(&post)
    );
    assert!(matches!(
        finish_post(&mut conn, &check, &post, None).unwrap(),
        PostResult::Skipped
    ));
    let check = begin(&conn, &channel.channel, 351, false).unwrap().unwrap();
    let repeated = complete(&mut conn, &check, 352, Ok(&[post])).unwrap();
    assert_eq!(
        repeated,
        ScanResult {
            added: 0,
            existing: 1
        }
    );
    assert!(pending(&conn, &channel.channel).unwrap().is_empty());
}

#[test]
fn one_copy_enters_the_inbox_across_channels_and_manual_import_resolves_it() {
    let mut conn = open();
    save(&conn, "@engineering_jobs", 5, "", true).unwrap();
    save(&conn, "@platform_jobs", 5, "", true).unwrap();
    let original = listing("engineering_jobs", 12, LONG);
    let mirror = listing("platform_jobs", 20, &LONG.to_uppercase());
    let unrelated = listing("platform_jobs", 21, "Different employer and work.");
    let first = begin(&conn, "engineering_jobs", 90, true).unwrap().unwrap();
    assert_eq!(
        complete(&mut conn, &first, 91, Ok(std::slice::from_ref(&original)))
            .unwrap()
            .added,
        1
    );
    let copy = begin(&conn, "platform_jobs", 90, true).unwrap().unwrap();
    let outcome = complete(
        &mut conn,
        &copy,
        91,
        Ok(&[mirror.clone(), unrelated.clone()]),
    )
    .unwrap();
    assert_eq!(
        outcome,
        ScanResult {
            added: 1,
            existing: 1
        }
    );
    assert_eq!(pending(&conn, "platform_jobs").unwrap(), [unrelated]);
    let import = intake::save(&mut conn, &mirror).unwrap();
    assert!(!import.existing);
    assert!(pending(&conn, "engineering_jobs").unwrap().is_empty());
    assert_eq!(list(&conn).unwrap()[0].pending, 0);
    assert!(intake::save(&mut conn, &original).unwrap().existing);
    let fifth = listing("engineering_jobs", 13, LONG);
    assert_eq!(
        complete(&mut conn, &first, 97, Ok(std::slice::from_ref(&fifth)))
            .unwrap()
            .existing,
        1
    );
    let mut edited = fifth;
    edited.description = "A new version of the published job description.".into();
    assert_eq!(
        intake::find_duplicate(&conn, &edited).unwrap(),
        Some(import.id)
    );
    let json = store::backup::export(&mut conn).unwrap();
    let mut restored = open();
    store::backup::restore(&mut restored, &json).unwrap();
    assert_eq!(
        intake::find_duplicate(&restored, &edited).unwrap(),
        Some(import.id)
    );
}

#[test]
fn pause_error_and_stale_checks_do_not_lose_data_or_submit_old_results() {
    let mut conn = open();
    let channel = "engineering_jobs";
    save(&conn, channel, 10, "", false).unwrap();
    let entry = listing(channel, 12, "Engineer in the platform team");
    assert!(due(&conn, 50).unwrap().is_empty());
    let paused = begin(&conn, channel, 50, true).unwrap().unwrap();
    let result = complete(&mut conn, &paused, 51, Err("Network unavailable")).unwrap();
    assert_eq!(result, ScanResult::default());
    let status = &list(&conn).unwrap()[0];
    assert_eq!(status.last_checked, Some(51));
    assert_eq!(status.last_error.as_deref(), Some("Network unavailable"));
    save(&conn, channel, 5, "Engineer", true).unwrap();
    assert!(complete(&mut conn, &paused, 52, Ok(std::slice::from_ref(&entry))).is_err());
    let current = begin(&conn, channel, 53, false).unwrap().unwrap();
    let before = snapshot(&conn).unwrap();
    validate(&before, true).unwrap();
    let tx = conn.transaction().unwrap();
    restore(&tx, &before).unwrap();
    tx.commit().unwrap();
    assert!(complete(&mut conn, &current, 54, Ok(std::slice::from_ref(&entry))).is_err());
    assert_eq!(due(&conn, 54).unwrap(), [channel]);
    remove(&conn, channel).unwrap();
    save(&conn, channel, 10, "", true).unwrap();
    assert!(complete(&mut conn, &current, 55, Ok(&[entry])).is_err());
    assert!(pending(&conn, channel).unwrap().is_empty());
}

#[test]
fn malformed_fetched_batch_is_rolled_back_together() {
    let mut conn = open();
    let channel = "engineering_jobs";
    save(&conn, channel, 5, "", true).unwrap();
    let check = begin(&conn, channel, 23, true).unwrap().unwrap();
    let first = listing(channel, 12, "Platform engineer");
    let wrong = listing("design_jobs", 21, "Design work");
    assert!(complete(&mut conn, &check, 24, Ok(&[first.clone(), wrong.clone()])).is_err());
    assert_eq!(list(&conn).unwrap()[0].last_checked, None);
    assert!(pending(&conn, channel).unwrap().is_empty());
    complete(&mut conn, &check, 25, Ok(std::slice::from_ref(&first))).unwrap();
    assert_eq!(pending(&conn, channel).unwrap(), [first]);
}

#[test]
fn backup_preserves_pending_and_dismissed_url_markers() {
    let mut conn = open();
    let channel = "engineering_jobs";
    save(&conn, channel, 5, "", true).unwrap();
    let check = begin(&conn, channel, 23, true).unwrap().unwrap();
    let kept = listing(channel, 13, LONG);
    let dismissed = listing(channel, 12, "Platform intern");
    let copy = listing(channel, 14, LONG);
    let drafts = [kept.clone(), dismissed.clone(), copy];
    complete(&mut conn, &check, 25, Ok(&drafts)).unwrap();
    assert!(matches!(
        finish_post(&mut conn, &check, &dismissed, None).unwrap(),
        PostResult::Skipped
    ));
    let json = store::backup::export(&mut conn).unwrap();
    remove(&conn, channel).unwrap();
    assert!(snapshot(&conn).unwrap().is_empty());
    store::backup::restore(&mut conn, &json).unwrap();
    assert_eq!(pending(&conn, channel).unwrap(), [kept]);
    let check = begin(&conn, channel, 40, true).unwrap().unwrap();
    assert_eq!(
        complete(&mut conn, &check, 41, Ok(&drafts)).unwrap(),
        ScanResult {
            added: 0,
            existing: 3
        },
    );
}

#[test]
fn automatic_post_outcomes_persist_and_only_unfinished_posts_retry() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("channels.sqlite3");
    let mut conn = store::open(&path).unwrap();
    let channel = "engineering_jobs";
    save(&conn, channel, 5, "", true).unwrap();
    let check = begin(&conn, channel, 25, true).unwrap().unwrap();
    let posting = listing(channel, 21, LONG);
    let unrelated = listing(channel, 22, "Join Friday's discussion about code reviews.");
    let unfinished = listing(channel, 20, "Developer for a desktop application.");
    let posts = [posting.clone(), unrelated.clone(), unfinished.clone()];
    complete(&mut conn, &check, 26, Ok(&posts)).unwrap();
    let reviewed = Draft {
        title: "Infrastructure engineer".into(),
        company: "Example Studio".into(),
        skills: vec!["Rust".into()],
        ..posting.clone()
    };
    let analysis = "Build observable services with Rust.";
    assert!(matches!(
        finish_post(
            &mut conn,
            &check,
            &posting,
            Some((
                &reviewed,
                Review {
                    analysis: Some(analysis),
                    ..Review::default()
                }
            ))
        )
        .unwrap(),
        PostResult::Imported
    ));
    assert!(matches!(
        finish_post(&mut conn, &check, &unrelated, None).unwrap(),
        PostResult::Skipped
    ));
    assert!(matches!(
        finish_post(&mut conn, &check, &posting, None).unwrap(),
        PostResult::Existing
    ));
    record_check(&conn, &check, 27, Some("Model unavailable")).unwrap();
    drop(conn);

    let mut conn = store::open(&path).unwrap();
    let saved = &store::library(&mut conn).unwrap().vacancies[0];
    assert_eq!(saved.title, "Infrastructure engineer");
    assert_eq!(saved.company, "Example Studio");
    assert_eq!(saved.skills, ["Rust"]);
    let source = intake::source(&conn, saved.id.unwrap()).unwrap().unwrap();
    assert_eq!(source.description, posting.description);
    assert_eq!(source.url, posting.url);
    assert_eq!(source.analysis.as_deref(), Some(analysis));
    assert_eq!(
        list(&conn).unwrap()[0].last_error.as_deref(),
        Some("Model unavailable")
    );
    let retry = begin(&conn, channel, 28, true).unwrap().unwrap();
    assert_eq!(
        complete(&mut conn, &retry, 29, Ok(&posts))
            .unwrap()
            .existing,
        3
    );
    assert_eq!(
        pending(&conn, channel).unwrap(),
        std::slice::from_ref(&unfinished)
    );
    save(&conn, channel, 15, "", true).unwrap();
    assert!(finish_post(&mut conn, &retry, &unfinished, None).is_err());
    assert_eq!(pending(&conn, channel).unwrap(), [unfinished]);
}
