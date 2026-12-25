#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
mod ai;
mod ai_preferences;
mod apply_letter;
mod apply_review;
mod apply_target;
mod backup_files;
mod boards;
mod browser_engine;
mod browser_link;
mod browser_profiles;
mod catalog;
mod catalog_commands;
mod catalog_identity;
mod catalog_publish;
mod catalog_v3;
mod companies;
mod cv_file;
mod diagnostics;
mod experience_chat;
mod experience_commands;
mod experience_gaps;
mod external_apply;
mod external_form;
mod gmail;
mod headhunter;
mod hh_browser;
mod intake;
mod interview;
mod job_boards;
mod linkedin;
mod linkedin_browser;
mod linkedin_searches;
mod onboarding;
mod posting_page;
mod recommendations;
mod resume_options;
mod resume_pdf;
mod scheduled_sources;
mod search_limits;
mod site_alerts;
mod source_requests;
mod store;
mod telegram;
mod telegram_apply;
mod telegram_channels;
mod telegram_sender;
mod tray;
mod unified_apply;
mod updates;
mod vacancy_chat;
mod vacancy_searches;

use rusqlite::Connection;
use std::sync::Mutex;
use store::{Job, Story, WindowLibrary, vacancy_cards::dropdown};
use tauri::{Manager, State};

type Db<'a> = State<'a, Mutex<Connection>>;

fn with_db<T>(
    db: Db<'_>,
    f: impl FnOnce(&mut Connection) -> store::Result<T>,
) -> Result<T, String> {
    let mut conn = db
        .lock()
        .map_err(|_| "Перезапустите приложение, чтобы открыть базу.")?;
    f(&mut conn).map_err(|error| error.to_string())
}
#[tauri::command]
fn ai_token_usage(db: Db<'_>) -> Result<Vec<store::ai_usage::Day>, String> {
    with_db(db, |conn| store::ai_usage::week(conn))
}
#[tauri::command]
fn library(db: Db<'_>) -> Result<WindowLibrary, String> {
    with_db(db, store::window_library)
}
#[tauri::command]
fn list_cases(db: Db<'_>) -> Result<Vec<Story>, String> {
    with_db(db, store::list_cases)
}
#[tauri::command]
fn profile_summary(db: Db<'_>) -> Result<store::workspace::ProfileSummary, String> {
    with_db(db, |conn| store::workspace::profile_summary(conn))
}
#[tauri::command]
async fn skill_options(
    db: Db<'_>,
    query: String,
    before: Option<String>,
    excluded: Vec<String>,
    profile_only: bool,
) -> Result<store::skills::Page, String> {
    with_db(db, |conn| {
        store::skills::options(conn, &query, before.as_deref(), &excluded, profile_only)
    })
}
#[tauri::command]
async fn dropdown_options(
    db: Db<'_>,
    kind: dropdown::Kind,
    query: String,
    before: Option<String>,
    selected: Option<String>,
    lang: String,
) -> Result<dropdown::Page, String> {
    with_db(db, |conn| {
        dropdown::options(
            conn,
            kind,
            &query,
            before.as_deref(),
            selected.as_deref(),
            &lang,
        )
    })
}
#[tauri::command]
fn tracker_vacancies(db: Db<'_>, id: Option<i64>) -> Result<dropdown::TrackerVacancies, String> {
    with_db(db, |conn| dropdown::tracker_vacancies(conn, id))
}
#[tauri::command]
fn vacancy_job(db: Db<'_>, id: i64) -> Result<Job, String> {
    with_db(db, |conn| store::job(conn, id))
}
#[tauri::command]
fn application_vacancies(db: Db<'_>) -> Result<Vec<store::vacancy_cards::ApplicationJob>, String> {
    with_db(db, |conn| store::vacancy_cards::application_jobs(conn))
}
#[tauri::command]
async fn vacancy_page(
    db: Db<'_>,
    request: store::vacancy_cards::PageRequest,
) -> Result<store::vacancy_cards::Page, String> {
    with_db(db, |conn| store::vacancy_cards::page(conn, request))
}
#[tauri::command]
fn vacancy_cards(db: Db<'_>, id: Option<i64>) -> Result<Vec<store::vacancy_cards::Card>, String> {
    with_db(db, |conn| store::vacancy_cards::list(conn, id))
}
#[tauri::command]
fn publication_history(db: Db<'_>, id: i64) -> Result<Vec<store::publications::Event>, String> {
    with_db(db, |conn| store::publications::history(conn, Some(id)))
}
#[tauri::command]
fn save_vacancy(
    db: Db<'_>,
    item: Job,
    details: Option<store::fit::VacancyDetails>,
) -> Result<i64, String> {
    with_db(db, |conn| {
        store::save_job_with_details(conn, item, details.as_ref())
    })
}
#[tauri::command]
fn delete_vacancy(db: Db<'_>, id: i64) -> Result<(), String> {
    with_db(db, |conn| store::delete_job(conn, id))
}
#[tauri::command]
fn save_case(
    db: Db<'_>,
    item: Story,
    details: Option<store::experience::StoryDetails>,
) -> Result<i64, String> {
    with_db(db, |conn| {
        store::save_story_with_details(conn, item, details.as_ref())
    })
}
#[tauri::command]
fn report(db: Db<'_>, id: i64, lang: Option<String>) -> Result<String, String> {
    with_db(db, |conn| {
        store::report_localized(conn, id, lang.as_deref() == Some("en"))
    })
}

#[tauri::command]
fn get_profile(db: Db<'_>) -> Result<store::workspace::Profile, String> {
    with_db(db, |conn| store::workspace::get_profile(conn))
}
#[tauri::command]
fn get_profile_conditions(db: Db<'_>) -> Result<store::fit::Conditions, String> {
    with_db(db, |conn| store::fit::profile_conditions(conn))
}
#[tauri::command]
fn save_profile(
    db: Db<'_>,
    item: store::workspace::Profile,
    conditions: Option<store::fit::Conditions>,
) -> Result<(), String> {
    with_db(db, |conn| {
        store::workspace::save_profile_with_conditions(conn, item, conditions.as_ref())
    })
}
#[tauri::command]
fn list_applications(db: Db<'_>) -> Result<Vec<store::workspace::Application>, String> {
    with_db(db, |conn| store::workspace::list_applications(conn))
}
#[tauri::command]
fn save_application(db: Db<'_>, item: store::workspace::Application) -> Result<(), String> {
    with_db(db, |conn| store::workspace::save_application(conn, item))
}

#[tauri::command]
fn due_counts(db: Db<'_>) -> Result<store::Deadlines, String> {
    with_db(db, |conn| store::due_counts(conn))
}

#[tauri::command]
fn tracker_details(db: Db<'_>) -> Result<store::workspace::TrackerDetails, String> {
    with_db(db, |conn| store::workspace::tracker_details(conn))
}

#[tauri::command]
fn application_replies(db: Db<'_>) -> Result<Vec<store::application_replies::Reply>, String> {
    with_db(db, |conn| store::application_replies::list(conn))
}

#[tauri::command]
fn set_application_reply(db: Db<'_>, id: i64, replied: bool) -> Result<(), String> {
    with_db(db, |conn| {
        store::application_replies::set(conn, id, replied)
    })
}

#[tauri::command]
fn save_tracked_application(
    db: Db<'_>,
    item: store::workspace::Application,
    due_date: Option<String>,
    reply: Option<store::application_replies::Details>,
) -> Result<(), String> {
    with_db(db, |conn| {
        store::workspace::save_tracked_application(conn, item, due_date, reply)
    })
}

#[tauri::command]
fn sent_versions(db: Db<'_>) -> Result<Vec<store::documents::SentVersion>, String> {
    with_db(db, |conn| store::documents::sent_versions(conn))
}

#[tauri::command]
fn letter_case_ids(db: Db<'_>, id: i64) -> Result<Vec<i64>, String> {
    with_db(db, |conn| store::letter_cases::for_vacancy(conn, id))
}

#[tauri::command]
fn list_documents(
    db: Db<'_>,
    vacancy_id: Option<i64>,
) -> Result<Vec<store::documents::Document>, String> {
    with_db(db, |conn| store::documents::list(conn, vacancy_id))
}

#[tauri::command]
fn save_document(
    db: Db<'_>,
    item: store::documents::Draft,
) -> Result<store::documents::Document, String> {
    with_db(db, |conn| store::documents::save(conn, item))
}

#[tauri::command]
fn delete_document(db: Db<'_>, vacancy_id: Option<i64>, id: i64) -> Result<(), String> {
    with_db(db, |conn| store::documents::delete(conn, vacancy_id, id))
}

#[tauri::command]
fn mark_document_sent(
    db: Db<'_>,
    vacancy_id: i64,
    id: i64,
) -> Result<store::documents::Document, String> {
    with_db(db, |conn| store::documents::mark_sent(conn, vacancy_id, id))
}

#[tauri::command]
fn get_fit(db: Db<'_>, id: i64) -> Result<store::fit::Report, String> {
    with_db(db, |conn| store::fit::get(conn, id))
}

#[tauri::command]
fn save_fit(db: Db<'_>, id: Option<i64>, item: store::fit::Conditions) -> Result<(), String> {
    with_db(db, |conn| store::fit::save(conn, id, &item))
}

#[tauri::command]
fn preview_import(kind: store::import::Kind, json: String) -> Result<store::import::Draft, String> {
    store::import::preview(kind, &json).map_err(|e| e.to_string())
}
#[tauri::command]
fn apply_import(
    db: Db<'_>,
    draft: store::import::Draft,
) -> Result<store::import::Imported, String> {
    with_db(db, |conn| store::import::apply(conn, draft))
}

#[tauri::command]
fn apply_cv_import(
    db: Db<'_>,
    draft: store::cv_import::Draft,
) -> Result<store::cv_import::Imported, String> {
    with_db(db, |conn| store::cv_import::apply(conn, draft))
}

fn main() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .manage(updates::Updates::default())
        .manage(catalog::login::Pending::default())
        .manage(catalog_v3::Pilot::from_env())
        .manage(backup_files::Pending::default())
        .manage(interview::recording::Recordings::default())
        .manage(telegram_channels::Scans::default())
        .manage(linkedin_searches::Runs::default())
        .manage(vacancy_searches::Runs::default())
        .manage(scheduled_sources::Runs::default())
        .manage(Mutex::new(site_alerts::Alerts::default()))
        .manage(external_apply::Runner::default())
        .manage(unified_apply::Runner::default())
        .manage(telegram_apply::Runner::default())
        .on_window_event(|window, event| {
            if let tauri::WindowEvent::CloseRequested { api, .. } = event
                && window.label() == "main"
            {
                api.prevent_close();
                if window
                    .state::<interview::recording::Recordings>()
                    .voice_active()
                {
                    return;
                }
                if !tray::hide_window(window) {
                    window.app_handle().exit(0);
                }
            }
        })
        .setup(|app| {
            #[cfg(target_os = "linux")]
            if let Some(window) = app.get_webview_window("main")
                && let Err(error) = window.with_webview(|webview| {
                    use webkit2gtk::{SettingsExt, WebViewExt};
                    // WebKitGTK can keep moving in the old direction after a wheel reversal.
                    if let Some(settings) = webview.inner().settings() {
                        settings.set_enable_smooth_scrolling(false);
                    }
                })
            {
                diagnostics::background(
                    app.handle(),
                    "interface",
                    "configure_scrolling",
                    &error.to_string(),
                );
                eprintln!("Не удалось настроить прокрутку окна CareerAssist. {error}");
            }
            let path = app.path().app_local_data_dir()?;
            std::fs::create_dir_all(&path)?;
            app.manage(search_limits::Queues::load(&path));
            let conn = store::open(&path.join("careerassist.sqlite3")).inspect_err(|error| {
                diagnostics::background(
                    app.handle(),
                    "storage",
                    "open_database",
                    &error.to_string(),
                );
            })?;
            source_requests::restore(&conn).inspect_err(|error| {
                diagnostics::background(
                    app.handle(),
                    "storage",
                    "restore_request_limits",
                    &error.to_string(),
                );
            })?;
            app.manage(Mutex::new(conn));
            hh_browser::retire(app.handle().clone());
            linkedin_browser::retire(app.handle().clone());
            tauri::async_runtime::spawn(linkedin::queue::run(app.handle().clone()));
            if let Err(error) = tray::setup(app.handle()) {
                diagnostics::background(app.handle(), "app", "setup_tray", &error.to_string());
                eprintln!("Не удалось создать значок CareerAssist в трее: {error}");
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            tray::set_tray_language,
            site_alerts::listen_site_alerts,
            ai_preferences::load_ai_preferences,
            ai_preferences::save_ai_preferences,
            ai_token_usage,
            ai::ai_rewrite,
            ai::telegram_search::ai_telegram_search_filter,
            ai::cv::ai_parse_cv,
            ai::experience::ai_draft_experience,
            experience_chat::ai_chat_reply,
            experience_chat::experience_chat_list,
            experience_chat::experience_chat_get,
            experience_chat::experience_chat_resolve_saved_question,
            experience_chat::experience_chat_options,
            experience_chat::experience_chat_matches,
            experience_chat::experience_chat_save,
            experience_chat::experience_chat_apply,
            ai::vacancy::ai_analyze_vacancy,
            ai::ai_test_connection,
            ai::ai_claude_code_account,
            ai::ai_login_claude_code,
            ai::ai_logout_claude_code,
            ai::ai_codex_account,
            ai::ai_codex_models,
            ai::ai_login_codex,
            ai::ai_logout_codex,
            catalog_v3::catalog_v3_status,
            catalog_v3::catalog_v3_login,
            catalog_v3::catalog_v3_logout,
            catalog_v3::catalog_v3_automatic,
            catalog_v3::catalog_v3_sync,
            catalog_v3::catalog_v3_list,
            catalog_v3::catalog_v3_import,
            catalog_v3::catalog_v3_preview,
            catalog_v3::catalog_v3_enable,
            catalog_v3::catalog_v3_disable,
            catalog_v3::catalog_v3_share,
            catalog::session::catalog_state,
            catalog::session::catalog_synced,
            catalog_commands::catalog_list,
            catalog::login::catalog_open_login,
            catalog::login::catalog_cancel_login,
            catalog_publish::catalog_outbox,
            catalog_commands::catalog_detail,
            catalog_commands::catalog_logout,
            catalog_commands::catalog_import,
            catalog_commands::catalog_sources,
            catalog_publish::publication_preview,
            catalog_publish::publish_vacancy,
            catalog_publish::resolve_publication,
            vacancy_chat::chat_history,
            vacancy_chat::chat_send,
            vacancy_chat::chat_clear,
            interview::interview_get,
            interview::takes::interview_take_options,
            interview::takes::interview_take_get,
            interview::takes::interview_take_save,
            interview::takes::interview_take_audio,
            interview::takes::interview_take_delete,
            interview::delivery::interview_take_metrics,
            interview::delivery::interview_take_analyze,
            interview::rehearsal::rehearsal_list,
            interview::rehearsal::rehearsal_get,
            interview::rehearsal::rehearsal_send,
            interview::rehearsal::rehearsal_bookmark,
            interview::rehearsal::rehearsal_delete,
            interview::rehearsal::rehearsal_audio,
            interview::recording::voice::rehearsal_voice_start,
            interview::recording::voice::rehearsal_voice_pause,
            interview::recording::voice::rehearsal_voice_running,
            interview::recording::voice::rehearsal_voice_resume,
            interview::recording::voice::rehearsal_voice_finish,
            interview::recording::voice::rehearsal_voice_cancel,
            interview::recording::voice::rehearsal_voice_transcribe,
            interview::interview_generate,
            interview::interview_refine,
            interview::review::interview_review,
            interview::review::interview_review_follow_up,
            interview::interview_save,
            interview::screening::interview_screening_save,
            interview::screening::interview_screening_analyze,
            interview::recording::interview_recording_get,
            interview::recording::setup::interview_recording_setup,
            interview::recording::setup::interview_recording_install,
            interview::recording::interview_recording_start,
            interview::recording::interview_recording_stop,
            interview::recording::interview_recording_transcribe,
            interview::recording::interview_recording_discard,
            interview::recording::interview_recording_delete,
            interview::recording::interview_recording_export,
            interview::whisper::interview_whisper_get,
            interview::whisper::interview_whisper_install,
            interview::whisper::interview_whisper_save,
            interview::whisper::interview_whisper_choose,
            experience_gaps::experience_gaps_report,
            experience_gaps::experience_gaps_evidence,
            recommendations::recommendation_vacancies,
            boards::board_vacancies,
            posting_page::company_vacancy,
            headhunter::headhunter_vacancies,
            apply_review::apply_review_pending,
            apply_review::apply_review_edit,
            unified_apply::unified_apply_state,
            unified_apply::unified_apply_save,
            unified_apply::unified_apply_pause,
            unified_apply::unified_apply_tick,
            unified_apply::unified_apply_decide,
            unified_apply::unified_apply_open,
            unified_apply::set_apply_dry_run,
            external_apply::external_apply_state,
            external_apply::external_apply_decide,
            external_apply::external_apply_save,
            external_apply::external_apply_pause,
            external_apply::external_apply_open_hh,
            external_apply::external_apply_tick,
            job_boards::job_board_vacancies,
            job_boards::open_himalayas_job,
            telegram::telegram_vacancies,
            telegram::details::telegram_vacancy_details,
            linkedin_browser::linkedin_browser_state,
            linkedin_browser::linkedin_browser_connect,
            linkedin_browser::linkedin_browser_disconnect,
            linkedin_browser::linkedin_browser_open,
            linkedin_browser::linkedin_browser_vacancies,
            linkedin_searches::linkedin_vacancies,
            linkedin_searches::linkedin_searches,
            linkedin_searches::save_linkedin_search,
            linkedin_searches::remove_linkedin_search,
            linkedin_searches::scan_linkedin_search,
            linkedin_searches::linkedin_search_inbox,
            linkedin_searches::linkedin_search_description,
            linkedin_searches::dismiss_linkedin_posts,
            vacancy_searches::vacancy_searches,
            vacancy_searches::save_vacancy_search,
            vacancy_searches::remove_vacancy_search,
            vacancy_searches::scan_vacancy_search,
            vacancy_searches::vacancy_search_inbox,
            vacancy_searches::dismiss_vacancy_search_posts,
            scheduled_sources::scheduled_sources,
            scheduled_sources::save_scheduled_source,
            scheduled_sources::add_telegram_sources,
            scheduled_sources::set_scheduled_source_mode,
            scheduled_sources::scan_scheduled_source,
            scheduled_sources::sync_scheduled_sources,
            scheduled_sources::invalidate_search_analysis,
            search_limits::search_limits,
            search_limits::set_search_limits,
            scheduled_sources::remove_scheduled_source,
            intake::save_intake,
            intake::vacancy_analysis,
            intake::save_vacancy_analysis,
            intake::vacancy_sources,
            browser_link::open_vacancy_link,
            telegram_apply::telegram_apply_account,
            telegram_apply::telegram_apply_state,
            telegram_apply::telegram_apply_decide,
            telegram_apply::telegram_apply_save,
            telegram_apply::telegram_apply_pause,
            telegram_apply::telegram_apply_tick,
            telegram_apply::telegram_apply_open_post,
            telegram_apply::telegram_apply_export_login,
            telegram_channels::telegram_channels,
            telegram_channels::open_telegram_directory_channel,
            telegram_channels::save_telegram_channel,
            telegram_channels::remove_telegram_channel,
            telegram_channels::scan_telegram_channel,
            telegram_channels::sync_telegram_channels,
            updates::check_update,
            updates::install_update,
            library,
            vacancy_cards,
            companies::companies_page,
            dropdown_options,
            skill_options,
            list_cases,
            profile_summary,
            tracker_vacancies,
            vacancy_job,
            application_vacancies,
            vacancy_page,
            save_vacancy,
            delete_vacancy,
            save_case,
            report,
            onboarding::onboarding_sample_report,
            onboarding::onboarding_has_saved_workspace,
            experience_commands::list_experience,
            experience_commands::save_experience,
            experience_commands::delete_experience,
            get_profile,
            get_profile_conditions,
            save_profile,
            diagnostics::report_application_error,
            diagnostics::diagnostic_logs,
            diagnostics::clear_diagnostic_logs,
            hh_browser::browser_install,
            hh_browser::browser_state,
            hh_browser::browser_connect,
            hh_browser::browser_preferences,
            hh_browser::browser_sync,
            hh_browser::browser_tick,
            hh_browser::browser_disconnect,
            hh_browser::browser_open_hh,
            gmail::gmail_state,
            gmail::gmail_connect,
            gmail::gmail_sync,
            gmail::gmail_disconnect,
            list_applications,
            save_application,
            due_counts,
            tracker_details,
            application_replies,
            set_application_reply,
            save_tracked_application,
            sent_versions,
            letter_case_ids,
            list_documents,
            resume_options::resume_options,
            resume_options::resume_version,
            resume_pdf::export_resume_pdf,
            publication_history,
            save_document,
            delete_document,
            mark_document_sent,
            get_fit,
            save_fit,
            preview_import,
            apply_import,
            cv_file::read_cv_file,
            apply_cv_import,
            backup_files::export_backup,
            backup_files::choose_backup,
            backup_files::restore_backup
        ])
        .build(tauri::generate_context!())
        .expect("Не удалось запустить CareerAssist")
        .run(|app, event| match event {
            tauri::RunEvent::ExitRequested { code, api, .. }
                if code != Some(tauri::RESTART_EXIT_CODE) =>
            {
                let recordings = app.state::<interview::recording::Recordings>();
                if !app
                    .state::<updates::Updates>()
                    .allow_exit(|| recordings.try_close())
                {
                    api.prevent_exit();
                    tray::show_window(app);
                }
            }
            #[cfg(target_os = "macos")]
            tauri::RunEvent::Reopen {
                has_visible_windows: false,
                ..
            } => tray::show_window(app),
            tauri::RunEvent::Exit => app.state::<interview::recording::Recordings>().close(),
            _ => {}
        });
}
