//! Select evidence locally for both the document editor and automatic applications.
use super::{Result, Story, apply_filters::normalize};
use rusqlite::Connection;
use std::collections::{HashMap, HashSet};

pub(crate) fn for_vacancy(conn: &mut Connection, id: i64) -> Result<Vec<i64>> {
    let tx = conn.transaction()?;
    let job = super::read_jobs(&tx, Some(id))?
        .pop()
        .ok_or("Vacancy not found")?;
    let description = crate::intake::sources(&tx, id)?
        .into_iter()
        .map(|source| source.description)
        .collect::<Vec<_>>()
        .join("\n");
    let cases = select(
        &tx,
        &job.title,
        &description,
        &job.skills,
        crate::apply_letter::usable_case,
    )?;
    tx.commit()?;
    Ok(cases.into_iter().filter_map(|story| story.id).collect())
}

// Same word boundaries as mentionsSkill in the document editor.
fn mentions(text: &str, skill: &str) -> bool {
    let part = |c: char| c.is_alphanumeric() || matches!(c, '_' | '+' | '#');
    text.match_indices(skill).any(|(start, _)| {
        !text[..start].ends_with(part) && !text[start + skill.len()..].starts_with(part)
    })
}

/// Return only matching skills. Unrelated tags must stay out of the AI request.
pub(crate) fn select(
    conn: &Connection,
    title: &str,
    description: &str,
    skills: &[String],
    usable: impl Fn(&Story) -> bool,
) -> Result<Vec<Story>> {
    let required: HashSet<_> = skills.iter().map(|s| normalize(s)).collect();
    // A contact handle or URL path is not a job requirement.
    let context =
        crate::apply_letter::clean(&format!("{title} {description}"), usize::MAX).to_lowercase();
    let mut weights = HashMap::new();
    let mut candidates = Vec::new();
    let mut stmt = conn.prepare(
        "SELECT st.id,st.title,st.action,st.result,json_group_array(s.name ORDER BY s.normalized)
         FROM story st JOIN story_skill ss ON ss.story_id=st.id JOIN skill s ON s.id=ss.skill_id
         WHERE st.action<>'' OR st.result<>'' GROUP BY st.id ORDER BY st.id DESC",
    )?;
    let mut rows = stmt.query([])?;
    while let Some(row) = rows.next()? {
        let mut tags: Vec<String> = serde_json::from_str(&row.get::<_, String>(4)?)?;
        tags.retain(|tag| {
            let weight = weights.entry(tag.clone()).or_insert_with(|| {
                let key = normalize(tag);
                if required.contains(&key) {
                    2
                } else {
                    usize::from(mentions(&context, &key))
                }
            });
            *weight != 0
        });
        if !tags.is_empty() {
            let story = Story {
                id: row.get(0)?,
                title: row.get(1)?,
                action: row.get(2)?,
                result: row.get(3)?,
                skills: tags,
            };
            if usable(&story) {
                candidates.push(story);
            }
        }
    }

    // Greedily cover new requirements, then prefer stronger matches with outcomes.
    let mut covered = HashSet::new();
    let mut selected = Vec::new();
    while selected.len() < 3 && !candidates.is_empty() {
        let (index, _) = candidates
            .iter()
            .enumerate()
            .max_by_key(|(_, story)| {
                let total: usize = story.skills.iter().map(|s| weights[s]).sum();
                let new: usize = story
                    .skills
                    .iter()
                    .filter(|s| !covered.contains(*s))
                    .map(|s| weights[s])
                    .sum();
                (
                    new,
                    total,
                    !story.result.trim().is_empty(),
                    !story.action.trim().is_empty(),
                    story.id,
                )
            })
            .unwrap();
        let best = candidates.swap_remove(index);
        covered.extend(best.skills.iter().cloned());
        let action = normalize(&best.action);
        let result = normalize(&best.result);
        candidates.retain(|other| {
            normalize(&other.action) != action || normalize(&other.result) != result
        });
        selected.push(best);
    }
    Ok(selected)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::{self, Job};
    use std::path::Path;

    fn add(db: &mut Connection, tags: &[&str], action: &str, result: &str) -> i64 {
        store::save_story(
            db,
            Story {
                id: None,
                title: format!("Case {action}"),
                action: action.into(),
                result: result.into(),
                skills: tags.iter().map(|s| s.to_string()).collect(),
            },
        )
        .unwrap()
    }

    #[test]
    fn covers_different_requirements_and_uses_only_relevant_tags() {
        let mut db = store::open(Path::new(":memory:")).unwrap();
        let best = add(
            &mut db,
            &["SQL", "Rust", "Private"],
            "Tune queries",
            "Faster",
        );
        add(&mut db, &["SQL", "Rust"], "Second service", "");
        add(&mut db, &["SQL", "Rust"], "Third service", "");
        let queue = add(&mut db, &["Kafka"], "Publish events", "Shipped");
        let cache = add(&mut db, &["Redis"], "Cache reports", "");
        add(&mut db, &["Rust", "SQL", "Kafka"], "", "");
        let id = store::save_job(
            &mut db,
            Job {
                id: None,
                title: "Redis developer".into(),
                company: "Private".into(),
                skills: vec!["Rust".into(), "SQL".into()],
            },
        )
        .unwrap();
        db.execute(
            "INSERT INTO vacancy_intake(vacancy_id,title,company,skills,description,url)
            VALUES(?1,'Developer','','[]','Experience with Kafka.','')",
            [id],
        )
        .unwrap();
        assert_eq!(for_vacancy(&mut db, id).unwrap(), [best, queue, cache]);
        let cases = select(&db, "", "", &[" sql ".into(), "RUST".into()], |_| true).unwrap();
        assert_eq!(cases.len(), 3);
        assert_eq!(cases[0].skills, ["Rust", "SQL"]);
        assert!(for_vacancy(&mut db, id + 1).is_err());
    }

    #[test]
    fn sparse_matches_never_pad_with_unrelated_or_duplicate_examples() {
        let mut db = store::open(Path::new(":memory:")).unwrap();
        add(&mut db, &["Go", "Java", "C"], "Wrong", "Wrong");
        add(&mut db, &["C++"], "Built library", "Faster");
        let copy = add(&mut db, &["C++"], "built   LIBRARY", "faster");
        let one = select(&db, "JavaScript", "Google, C#, C++", &[], |_| true).unwrap();
        assert_eq!(one.len(), 1);
        assert_eq!(one[0].id, Some(copy));
        assert!(
            select(
                &db,
                "Mongo",
                "C# and JavaScript ⟨https://example.org/Go⟩ @Java",
                &[],
                |_| true
            )
            .unwrap()
            .is_empty()
        );
        let other = select(&db, "Go developer", "", &[], |_| true).unwrap();
        assert_eq!(other[0].skills, ["Go"]);
    }
}
