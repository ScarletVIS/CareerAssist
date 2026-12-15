use crate::{Db, browser_link, store::prepared_apply as store, with_db};
use std::time::Duration;
use tauri::{AppHandle, Manager};

#[tauri::command]
pub(crate) async fn prepared_candidates(
    db: Db<'_>,
    offset: usize,
    focus_id: Option<i64>,
    initial_id: Option<i64>,
) -> Result<store::Shortlist, String> {
    with_db(db, |conn| {
        store::candidate_page(conn, offset, focus_id, initial_id)
    })
}

#[tauri::command]
pub(crate) async fn prepared_apply(
    app: AppHandle,
    id: i64,
    url: String,
    revision: String,
    resume: String,
    letter: String,
    sources: Option<store::Sources>,
) -> Result<(), String> {
    let request = store::Request {
        id,
        url,
        revision,
        resume,
        letter,
        sources: sources.unwrap_or_default(),
    };
    tauri::async_runtime::spawn_blocking(move || {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|err| err.to_string())?;
        with_db(app.state(), |conn| {
            store::apply(conn, &request, |url| {
                runtime.block_on(async {
                    tokio::time::timeout(Duration::from_secs(5), browser_link::open(url))
                        .await
                        .map_err(
                            |_| "Истекло время открытия браузера. / Browser launch timed out.",
                        )?
                })?;
                Ok(())
            })
        })
    })
    .await
    .map_err(|err| err.to_string())?
}
