use super::Result;
use rusqlite::{Transaction, params};

pub(super) enum Owner {
    Vacancy,
    Story,
    Experience,
    Profile,
}

impl Owner {
    fn queries(&self) -> (&'static str, &'static str, &'static str) {
        match self {
            Self::Vacancy => (
                "DELETE FROM vacancy_skill WHERE vacancy_id=?1",
                "INSERT OR IGNORE INTO vacancy_skill (vacancy_id,skill_id) VALUES (?1,?2)",
                "SELECT s.id,s.name FROM skill s JOIN vacancy_skill l ON s.id=l.skill_id WHERE l.vacancy_id=?1 ORDER BY s.normalized",
            ),
            Self::Profile => (
                "DELETE FROM profile_skill WHERE profile_id=?1",
                "INSERT OR IGNORE INTO profile_skill (profile_id,skill_id) VALUES (?1,?2)",
                "SELECT s.id,s.name FROM skill s JOIN profile_skill l ON s.id=l.skill_id WHERE l.profile_id=?1 ORDER BY s.normalized",
            ),
            Self::Experience => (
                "DELETE FROM experience_skill WHERE entry_id=?1",
                "INSERT OR IGNORE INTO experience_skill(entry_id,skill_id) VALUES (?1,?2)",
                "SELECT s.id,s.name FROM skill s JOIN experience_skill l ON s.id=l.skill_id WHERE l.entry_id=?1 ORDER BY s.normalized",
            ),
            Self::Story => (
                "DELETE FROM story_skill WHERE story_id=?1",
                "INSERT OR IGNORE INTO story_skill (story_id,skill_id) VALUES (?1,?2)",
                "SELECT s.id,s.name FROM skill s JOIN story_skill l ON s.id=l.skill_id WHERE l.story_id=?1 ORDER BY s.normalized",
            ),
        }
    }
    pub(super) fn skills(&self, tx: &Transaction, id: i64) -> rusqlite::Result<Vec<(u64, String)>> {
        tx.prepare_cached(self.queries().2)?
            .query_map([id], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect()
    }
    pub(super) fn replace_skills(
        &self,
        tx: &Transaction,
        id: i64,
        skills: &[String],
    ) -> Result<()> {
        let (delete, insert, _) = self.queries();
        tx.execute(delete, [id])?;
        for raw in skills {
            let name = raw.split_whitespace().collect::<Vec<_>>().join(" ");
            if name.is_empty() {
                return Err("Название навыка пустое.".into());
            }
            let key = name.to_lowercase();
            tx.execute("INSERT INTO skill(name,normalized) VALUES (?1,?2) ON CONFLICT(normalized) DO NOTHING", params![name,key])?;
            let skill_id: i64 =
                tx.query_row("SELECT id FROM skill WHERE normalized=?1", [key], |r| {
                    r.get(0)
                })?;
            tx.execute(insert, [id, skill_id])?;
        }
        Ok(())
    }
}

#[derive(serde::Serialize)]
pub(crate) struct Page {
    items: Vec<String>,
    before: Option<String>,
}

// Filter the draft selection in SQL so even a long run of excluded names
// cannot force the client to scan multiple pages to fill the first one.
pub(crate) fn options(
    conn: &rusqlite::Connection,
    query: &str,
    before: Option<&str>,
    excluded: &[String],
    profile_only: bool,
) -> Result<Page> {
    use super::vacancy_cards::dropdown::PAGE_SIZE;
    let normalize = |s: &str| {
        s.split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .to_lowercase()
    };
    let query = normalize(query);
    let excluded = serde_json::to_string(
        &excluded
            .iter()
            .map(|name| normalize(name))
            .collect::<Vec<_>>(),
    )?;
    let choices = if profile_only {
        // Prioritize an exact match, then prefixes, then other substrings.
        "SELECT name,normalized,
                CASE WHEN normalized=?1 THEN '0' WHEN instr(normalized,?1)=1 THEN '1' ELSE '2' END || normalized AS cursor
         FROM profile_skill p JOIN skill s ON s.id=p.skill_id WHERE profile_id=1
            AND length(name)<=100 AND instr(name,',')=0 AND instr(name,';')=0 AND instr(name,char(10))=0"
    } else {
        "SELECT name,normalized,normalized AS cursor FROM skill"
    };
    let filtered = format!(
        "FROM ({choices}) WHERE cursor>?3 AND (?1='' OR instr(normalized,?1)>0)
        AND normalized NOT IN (SELECT value FROM json_each(?2))"
    );
    let sql = format!("SELECT name,cursor {filtered} ORDER BY cursor LIMIT ?4");
    let mut statement = conn.prepare_cached(&sql)?;
    let mut rows = statement.query(params![
        query,
        excluded,
        before.unwrap_or_default(),
        PAGE_SIZE
    ])?;
    let mut items = Vec::new();
    let mut cursor = None;
    while let Some(row) = rows.next()? {
        items.push(row.get(0)?);
        if items.len() == PAGE_SIZE {
            let last: String = row.get(1)?;
            let more: bool = conn
                .prepare_cached(&format!("SELECT EXISTS(SELECT 1 {filtered})"))?
                .query_row(params![query, excluded, last], |row| row.get(0))?;
            cursor = more.then_some(last);
        }
    }
    Ok(Page {
        items,
        before: cursor,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn skill_options_filter_before_paging_and_skip_unrelated_profile_skills() {
        let mut db = crate::store::open(Path::new(":memory:")).unwrap();
        db.execute_batch(
            "WITH RECURSIVE n(i) AS (VALUES(1) UNION ALL SELECT i+1 FROM n WHERE i<65)
             INSERT INTO skill SELECT i,printf('Навык %02d', i),printf('навык %02d', i) FROM n;
             INSERT INTO profile_skill SELECT 1,id FROM skill WHERE id<=41;
             INSERT INTO skill VALUES(70,'A навык','a навык'),(71,'Навык','навык'),(72,'Навык, тест','навык, тест');
             INSERT INTO profile_skill SELECT 1,id FROM skill WHERE id>=70;").unwrap();
        let excluded: Vec<_> = (1..=23).map(|id| format!("НАВЫК  {id:02}")).collect();
        let first = options(&db, "", None, &excluded, false).unwrap();
        assert_eq!(first.items.len(), 20);
        assert_eq!(first.items[2], "Навык 24");
        let next = options(&db, "", first.before.as_deref(), &excluded, false).unwrap();
        assert_eq!(next.items.len(), 20);
        assert_eq!(next.items[0], "Навык 42");
        let last = options(&db, "", next.before.as_deref(), &excluded, false).unwrap();
        assert_eq!(last.items.len(), 5);
        assert!(last.before.is_none());
        assert_eq!(
            options(&db, "  НАВЫК  65", None, &[], false).unwrap().items,
            ["Навык 65"]
        );
        let exact = options(&db, "навык", None, &excluded, true).unwrap();
        assert_eq!(exact.items.len(), 20);
        assert!(exact.before.is_none());
        let profile = options(&db, "навык", None, &[], true).unwrap();
        assert_eq!(profile.items.len(), 20);
        assert_eq!(profile.items[0], "Навык");
        let second = options(&db, "навык", profile.before.as_deref(), &[], true).unwrap();
        assert_eq!(second.items[0], "Навык 20");
        let last = options(&db, "навык", second.before.as_deref(), &[], true).unwrap();
        assert_eq!(last.items, ["Навык 40", "Навык 41", "A навык"]);
        let window = crate::store::window_library(&mut db).unwrap();
        assert_eq!(window.skill_count, 68);
        let json = serde_json::to_value(window).unwrap();
        assert!(json.get("skills").is_none() && json.get("cases").is_none());
        let profile =
            serde_json::to_value(crate::store::workspace::profile_summary(&db).unwrap()).unwrap();
        assert_eq!(profile["ready"], true);
        assert!(profile.get("skills").is_none());
    }
}
