//! Cross-source lookups. Keys narrow the search, but only a complete source
//! snapshot (or an exact site + remote ID) can establish a match.
use super::super::{Result, intake::Draft};
use crate::{catalog::normalized_site, catalog_identity};
use rusqlite::{Connection, OptionalExtension, Transaction, params};

type Posting<'a> = (&'a str, &'a str, &'a str, Option<&'a str>);

fn keys(description: &str, url: Option<&str>) -> impl Iterator<Item = (&'static str, String)> {
    [
        url.and_then(catalog_identity::url_key)
            .map(|key| ("url", key)),
        catalog_identity::telegram_link(url, description).map(|key| ("url", key)),
        catalog_identity::description_key(description).map(|key| ("description", key)),
    ]
    .into_iter()
    .flatten()
}

pub(super) fn index_source(
    tx: &Transaction<'_>,
    id: i64,
    description: &str,
    url: Option<&str>,
) -> Result<()> {
    let mut insert = tx.prepare_cached(
        "INSERT INTO vacancy_exchange_key(kind,value,vacancy_id) VALUES(?1,?2,?3)
         ON CONFLICT DO NOTHING",
    )?;
    for (kind, value) in keys(description, url) {
        insert.execute(params![kind, value, id])?;
    }
    Ok(())
}

pub(in crate::store) fn backfill_exchange_keys(tx: &Transaction<'_>) -> Result<()> {
    let mut ids = tx.prepare(
        "SELECT vacancy_id FROM catalog_vacancy UNION SELECT vacancy_id FROM vacancy_intake",
    )?;
    for id in ids.query_map([], |r| r.get(0))? {
        reindex(tx, id?)?;
    }
    Ok(())
}

pub(in crate::store) fn backfill_linked_keys(tx: &Transaction<'_>) -> Result<()> {
    // Collect IDs before changing the same index. An existing duplicate pair may
    // have user edits or applications on both cards, so never merge persisted IDs.
    let ids = tx
        .prepare(
            "SELECT DISTINCT vacancy_id FROM vacancy_exchange_key WHERE kind='url' AND
         (value GLOB 'https://t.me/*' OR value GLOB '*://talanto.work/jobs/*'
          OR value GLOB '*://www.talanto.work/jobs/*')",
        )?
        .query_map([], |r| r.get(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for id in ids {
        reindex(tx, id)?;
        if let Some(post) = crate::store::intake::source(tx, id)?
            && let Some(key) = catalog_identity::telegram_link(Some(&post.url), &post.description)
        {
            crate::store::intake::attach_queued_board(tx, id, &key)?;
        }
    }
    Ok(())
}

pub(in crate::store) fn reindex(tx: &Transaction<'_>, id: i64) -> Result<()> {
    tx.execute("DELETE FROM vacancy_exchange_key WHERE vacancy_id=?1", [id])?;
    let mut sources = tx.prepare_cached(
        "SELECT description,url FROM catalog_vacancy WHERE vacancy_id=?1
         UNION ALL SELECT description,url FROM vacancy_intake WHERE vacancy_id=?1
         UNION ALL SELECT COALESCE(reviewed_description,description),COALESCE(reviewed_url,url) FROM vacancy_intake
                   WHERE vacancy_id=?1 AND (reviewed_description IS NOT NULL OR reviewed_url IS NOT NULL)",
    )?;
    let mut rows = sources.query([id])?;
    while let Some(row) = rows.next()? {
        let description: Option<String> = row.get(0)?;
        let url: Option<String> = row.get(1)?;
        index_source(tx, id, description.as_deref().unwrap_or(""), url.as_deref())?;
    }
    Ok(())
}

enum Lookup<'a> {
    Import,
    Published(&'a str),
}

fn lookup(conn: &Connection, posting: Posting<'_>, scope: Lookup<'_>) -> Result<Option<i64>> {
    let mut candidates = conn.prepare_cached(
        "SELECT k.vacancy_id FROM vacancy_exchange_key k
         WHERE k.kind=?1 AND k.value=?2 AND (?3 OR EXISTS (
             SELECT 1 FROM catalog_vacancy c WHERE c.vacancy_id=k.vacancy_id
                 AND (?4 IS NULL OR c.site=?4)
         )) ORDER BY k.vacancy_id",
    )?;
    let mut sources = conn.prepare_cached(
        "SELECT v.title,v.company,c.description,c.url,c.remote_id
         FROM catalog_vacancy c JOIN vacancy v ON v.id=c.vacancy_id
         WHERE c.vacancy_id=?1 AND (?2 IS NULL OR c.site=?2)
         UNION ALL
         SELECT title,company,description,url,NULL FROM vacancy_intake WHERE ?3 AND vacancy_id=?1
         UNION ALL
         SELECT v.title,v.company,COALESCE(i.reviewed_description,i.description),
                COALESCE(i.reviewed_url,i.url),NULL
         FROM vacancy_intake i JOIN vacancy v ON v.id=i.vacancy_id
         WHERE ?3 AND i.vacancy_id=?1",
    )?;
    let site = match scope {
        Lookup::Published(site) => Some(site),
        _ => None,
    };
    let include_intake = matches!(scope, Lookup::Import);
    // A repost may have a new source ID and then change its text. Only
    // unambiguous, stable posting IDs can act as aliases of an earlier match.
    for key in [
        posting.3.and_then(catalog_identity::url_key),
        catalog_identity::telegram_link(posting.3, posting.2),
    ]
    .into_iter()
    .flatten()
    .filter(|key| catalog_identity::stable_id(key))
    {
        if let Some(id) = conn
            .query_row(
                "SELECT CASE WHEN ?1 IS NULL THEN MIN(h.vacancy_id) ELSE MIN(c.remote_id) END
             FROM vacancy_publication h LEFT JOIN catalog_vacancy c
                  ON c.vacancy_id=h.vacancy_id AND c.site=?1
             WHERE h.source=?2 HAVING MIN(h.vacancy_id)=MAX(h.vacancy_id)",
                params![site, key],
                |row| row.get::<_, Option<i64>>(0),
            )
            .optional()?
            .flatten()
        {
            return Ok(Some(id));
        }
    }
    for (kind, key) in keys(posting.2, posting.3) {
        let mut ids = candidates.query(params![kind, key, include_intake, site])?;
        while let Some(candidate) = ids.next()? {
            let id: i64 = candidate.get(0)?;
            let mut rows = sources.query(params![id, site, include_intake])?;
            while let Some(row) = rows.next()? {
                let title: String = row.get(0)?;
                let company: String = row.get(1)?;
                let description: String = row.get(2)?;
                let url: Option<String> = row.get(3)?;
                if catalog_identity::matches(
                    posting,
                    (&title, &company, &description, url.as_deref()),
                ) {
                    return Ok(Some(if site.is_some() { row.get(4)? } else { id }));
                }
            }
        }
    }
    Ok(None)
}

pub(in crate::store) fn matching_posting(conn: &Connection, draft: &Draft) -> Result<Option<i64>> {
    lookup(
        conn,
        (
            &draft.title,
            &draft.company,
            &draft.description,
            Some(&draft.url),
        ),
        Lookup::Import,
    )
}

pub(crate) fn shared_id(
    conn: &Connection,
    site: &str,
    title: &str,
    company: &str,
    description: &str,
    url: Option<&str>,
) -> Result<Option<i64>> {
    lookup(
        conn,
        (title, company, description, url),
        Lookup::Published(&normalized_site(site)?),
    )
}

pub(crate) fn existing_id(
    conn: &Connection,
    site: &str,
    remote_id: i64,
    title: &str,
    company: &str,
    description: &str,
    url: Option<&str>,
) -> Result<Option<i64>> {
    let site = normalized_site(site)?;
    let exact = conn
        .query_row(
            "SELECT vacancy_id FROM catalog_vacancy WHERE site=?1 AND remote_id=?2",
            params![site, remote_id],
            |row| row.get(0),
        )
        .optional()?;
    if exact.is_some() {
        return Ok(exact);
    }
    let posting = (title, company, description, url);
    if let Some(id) = lookup(conn, posting, Lookup::Import)? {
        return Ok(Some(id));
    }
    pending_id(conn, &site, posting, None)
}

pub(crate) fn pending_id(
    conn: &Connection,
    site: &str,
    posting: Posting<'_>,
    except: Option<i64>,
) -> Result<Option<i64>> {
    let site = normalized_site(site)?;
    // A lost POST response may leave a manual vacancy with no other source.
    // Recovering a claim still requires the separate publication verification.
    let mut stmt = conn.prepare_cached(
        "SELECT v.id,v.title,v.company,p.description
         FROM publication_pending p JOIN vacancy v ON v.id=p.vacancy_id
         WHERE p.site=?1 AND (?2 IS NULL OR v.id<>?2) ORDER BY v.id",
    )?;
    let mut rows = stmt.query(params![site, except])?;
    while let Some(row) = rows.next()? {
        let title: String = row.get(1)?;
        let company: String = row.get(2)?;
        let description: String = row.get(3)?;
        let id = row.get(0)?;
        let url = crate::intake::publication_source(conn, id)?.and_then(|source| source.url);
        if catalog_identity::matches(posting, (&title, &company, &description, url.as_deref())) {
            return Ok(Some(id));
        }
    }
    Ok(None)
}
