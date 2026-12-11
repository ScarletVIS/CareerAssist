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
