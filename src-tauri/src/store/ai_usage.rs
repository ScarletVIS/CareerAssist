//! Local calendar totals only. No prompts, model names or account identifiers.
use super::Result;
use rusqlite::{Connection, params};
use serde::Serialize;

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Day {
    date: String,
    input_tokens: u64,
    output_tokens: u64,
    unreported: u64,
}

pub(crate) fn record(conn: &Connection, usage: Option<(u64, u64)>) -> Result<()> {
    // Reject implausible counts from a single response before adding them to
    // totals consumed as JavaScript numbers.
    let usage = usage.filter(|&(i, o)| u32::try_from(i).is_ok() && u32::try_from(o).is_ok());
    let (input, output) = usage.unwrap_or_default();
    conn.execute(
        "INSERT INTO ai_token_day(day, input_tokens, output_tokens, unreported)
         VALUES(date('now','localtime'), ?1, ?2, ?3)
         ON CONFLICT(day) DO UPDATE SET
           input_tokens = input_tokens + excluded.input_tokens,
           output_tokens = output_tokens + excluded.output_tokens,
           unreported = unreported + excluded.unreported",
        params![input, output, usage.is_none()],
    )?;
    Ok(())
}

pub(crate) fn week(conn: &Connection) -> Result<Vec<Day>> {
    let mut query = conn.prepare(
        "WITH RECURSIVE days(day) AS (
           SELECT date('now','localtime','-6 days')
           UNION ALL
           SELECT date(day,'+1 day') FROM days WHERE day < date('now','localtime')
         )
         SELECT day, coalesce(input_tokens,0), coalesce(output_tokens,0), coalesce(unreported,0)
         FROM days LEFT JOIN ai_token_day USING(day) ORDER BY day",
    )?;
    let days = query.query_map([], |row| {
        Ok(Day {
            date: row.get(0)?,
            input_tokens: row.get(1)?,
            output_tokens: row.get(2)?,
            unreported: row.get(3)?,
        })
    })?;
    Ok(days.collect::<rusqlite::Result<_>>()?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store;
    use std::path::Path;

    #[test]
    fn week_includes_today_and_six_local_days_with_zeroes_for_gaps() {
        let db = store::open(Path::new(":memory:")).unwrap();
        let empty = week(&db).unwrap();
        assert_eq!(empty.len(), 7);
        assert!(
            empty
                .iter()
                .all(|d| (d.input_tokens, d.output_tokens, d.unreported) == (0, 0, 0))
        );
        db.execute_batch(
            "INSERT INTO ai_token_day VALUES
               (date('now','localtime','-7 days'),99,99,1),
               (date('now','localtime','-6 days'),10,5,0),
               (date('now','localtime','-1 day'),7,3,1),
               (date('now','localtime','+1 day'),80,80,1);",
        )
        .unwrap();
        record(&db, Some((12, 8))).unwrap();
        record(&db, Some((2, 1))).unwrap();
        record(&db, None).unwrap();
        record(&db, Some((u64::MAX, 1))).unwrap();
        let days = week(&db).unwrap();
        assert_eq!(days.len(), 7);
        assert!(days.windows(2).all(|pair| pair[0].date < pair[1].date));
        assert_eq!(
            days.iter().map(|d| d.input_tokens).collect::<Vec<_>>(),
            [10, 0, 0, 0, 0, 7, 14]
        );
        let today: String = db
            .query_row("SELECT date('now','localtime')", [], |r| r.get(0))
            .unwrap();
        assert_eq!(
            serde_json::to_value(&days[6]).unwrap(),
            serde_json::json!({
                "date": today, "inputTokens": 14, "outputTokens": 9, "unreported": 2
            })
        );
    }
}
