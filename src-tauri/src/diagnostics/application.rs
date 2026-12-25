//! The webview can report failures, but cannot supply a log message, section or free-form details.
use super::record;
use std::path::Path;

const MESSAGES: &[&str] = include!(concat!(env!("OUT_DIR"), "/diagnostic_messages.rs"));

// New commands use a safe fallback until assigned to a section. Never log
// an arbitrary operation string received over IPC.
fn section(operation: &str) -> Option<&'static str> {
    Some(match operation {
        "set_tray_language"
        | "load_ai_preferences"
        | "save_ai_preferences"
        | "search_limits"
        | "set_search_limits" => "settings",
        "listen_site_alerts" | "onboarding_sample_report" | "onboarding_has_saved_workspace" => {
            "app"
        }
        "ai_token_usage"
        | "ai_rewrite"
        | "ai_telegram_search_filter"
        | "ai_parse_cv"
        | "ai_draft_experience"
        | "ai_chat_reply"
        | "experience_chat_list"
        | "experience_chat_get"
        | "experience_chat_resolve_saved_question"
        | "experience_chat_options"
        | "experience_chat_matches"
        | "experience_chat_save"
        | "experience_chat_apply"
        | "ai_analyze_vacancy"
        | "ai_test_connection"
        | "ai_claude_code_account"
        | "ai_login_claude_code"
        | "ai_logout_claude_code"
        | "ai_codex_account"
        | "ai_codex_models"
        | "ai_login_codex"
        | "ai_logout_codex"
        | "chat_history"
        | "chat_send"
        | "chat_clear" => "ai",
        "catalog_state"
        | "catalog_v3_status"
        | "catalog_v3_login"
        | "catalog_v3_logout"
        | "catalog_v3_automatic"
        | "catalog_v3_sync"
        | "catalog_v3_list"
        | "catalog_v3_import"
        | "catalog_v3_preview"
        | "catalog_v3_enable"
        | "catalog_v3_disable"
        | "catalog_v3_share"
        | "catalog_synced"
        | "catalog_list"
        | "catalog_open_login"
        | "catalog_cancel_login"
        | "catalog_outbox"
        | "catalog_detail"
        | "catalog_logout"
        | "catalog_import"
        | "catalog_sources"
        | "publication_preview"
        | "publish_vacancy"
        | "resolve_publication" => "catalog",
        "interview_get"
        | "interview_take_options"
        | "interview_take_get"
        | "interview_take_save"
        | "interview_take_audio"
        | "interview_take_delete"
        | "interview_take_metrics"
        | "interview_take_analyze"
        | "rehearsal_list"
        | "rehearsal_get"
        | "rehearsal_send"
        | "rehearsal_bookmark"
        | "rehearsal_delete"
        | "rehearsal_audio"
        | "rehearsal_voice_start"
        | "rehearsal_voice_pause"
        | "rehearsal_voice_running"
        | "rehearsal_voice_resume"
        | "rehearsal_voice_finish"
        | "rehearsal_voice_cancel"
        | "rehearsal_voice_transcribe"
        | "interview_generate"
        | "interview_refine"
        | "interview_review"
        | "interview_review_follow_up"
        | "interview_save"
        | "interview_screening_save"
        | "interview_screening_analyze"
        | "interview_recording_get"
        | "interview_recording_setup"
        | "interview_recording_install"
        | "interview_recording_start"
        | "interview_recording_stop"
        | "interview_recording_transcribe"
        | "interview_recording_discard"
        | "interview_recording_delete"
        | "interview_recording_export"
        | "interview_whisper_get"
        | "interview_whisper_install"
        | "interview_whisper_save"
        | "interview_whisper_choose" => "interview",
        "experience_gaps_report"
        | "experience_gaps_evidence"
        | "recommendation_vacancies"
        | "save_case"
        | "list_experience"
        | "save_experience"
        | "delete_experience"
        | "skill_options"
        | "list_cases"
        | "profile_summary"
        | "get_profile"
        | "get_profile_conditions"
        | "save_profile" => "profile",
        "save_intake"
        | "vacancy_analysis"
        | "save_vacancy_analysis"
        | "vacancy_sources"
        | "open_vacancy_link"
        | "vacancy_cards"
        | "companies_page"
        | "dropdown_options"
        | "vacancy_job"
        | "vacancy_page"
        | "save_vacancy"
        | "delete_vacancy"
        | "report"
        | "publication_history"
        | "get_fit"
        | "save_fit" => "vacancies",
        "company_vacancy"
        | "board_vacancies"
        | "job_board_vacancies"
        | "open_himalayas_job"
        | "vacancy_searches"
        | "save_vacancy_search"
        | "remove_vacancy_search"
        | "scan_vacancy_search"
        | "vacancy_search_inbox"
        | "dismiss_vacancy_search_posts"
        | "scheduled_sources"
        | "save_scheduled_source"
        | "set_scheduled_source_mode"
        | "scan_scheduled_source"
        | "sync_scheduled_sources"
        | "invalidate_search_analysis"
        | "remove_scheduled_source" => "search",
        "headhunter_vacancies"
        | "external_apply_open_hh"
        | "browser_state"
        | "browser_connect"
        | "browser_preferences"
        | "browser_sync"
        | "browser_tick"
        | "browser_disconnect"
        | "browser_open_hh" => "hh",
        "apply_review_pending"
        | "apply_review_edit"
        | "unified_apply_state"
        | "unified_apply_save"
        | "unified_apply_pause"
        | "unified_apply_tick"
        | "unified_apply_decide"
        | "unified_apply_open"
        | "set_apply_dry_run"
        | "external_apply_decide"
        | "external_apply_state"
        | "external_apply_save"
        | "external_apply_pause"
        | "external_apply_tick"
        | "application_vacancies"
        | "list_applications"
        | "save_application"
        | "due_counts"
        | "tracker_details"
        | "tracker_vacancies"
        | "application_replies"
        | "set_application_reply"
        | "save_tracked_application" => "applications",
        "telegram_vacancies"
        | "telegram_vacancy_details"
        | "add_telegram_sources"
        | "telegram_apply_account"
        | "telegram_apply_decide"
        | "telegram_apply_state"
        | "telegram_apply_save"
        | "telegram_apply_pause"
        | "telegram_apply_tick"
        | "telegram_apply_open_post"
        | "telegram_apply_export_login"
        | "telegram_channels"
        | "open_telegram_directory_channel"
        | "save_telegram_channel"
        | "remove_telegram_channel"
        | "scan_telegram_channel"
        | "sync_telegram_channels" => "telegram",
        "linkedin_browser_state"
        | "linkedin_browser_connect"
        | "linkedin_browser_disconnect"
        | "linkedin_browser_open"
        | "linkedin_browser_vacancies"
        | "linkedin_vacancies"
        | "linkedin_searches"
        | "save_linkedin_search"
        | "remove_linkedin_search"
        | "scan_linkedin_search"
        | "linkedin_search_inbox"
        | "linkedin_search_description"
        | "dismiss_linkedin_posts" => "linkedin",
        "check_update" | "install_update" => "updates",
        "library" => "storage",
        "gmail_state" | "gmail_connect" | "gmail_sync" | "gmail_disconnect" => "gmail",
        "sent_versions" | "letter_case_ids" | "list_documents" | "resume_options"
        | "resume_version" | "save_document" | "delete_document" | "mark_document_sent"
        | "export_resume_pdf" => "documents",
        "preview_import" | "apply_import" | "read_cv_file" | "apply_cv_import" => "import",
        "export_backup" | "choose_backup" | "restore_backup" => "backup",
        "window_error" | "unhandled_rejection" | "render_page" => "interface",
        _ => return None,
    })
}

fn http_status(reason: &str) -> Option<u16> {
    let (_, suffix) = reason.split_once("HTTP ")?;
    let digits = suffix.split(|c: char| !c.is_ascii_digit()).next()?;
    let value = digits.parse().ok()?;
    (digits.len() == 3 && (400..=599).contains(&value)).then_some(value)
}

// A message can contain a file path, a URL, a provider response or part of
// a CV. Unknown strings are classified, never persisted or interpolated.
fn classify(reason: &str) -> (&'static str, &'static str) {
    if let Ok(index) = MESSAGES.binary_search(&reason) {
        return ("application_error", MESSAGES[index]);
    }
    if http_status(reason).is_some() {
        return (
            "http_error",
            "Сервис отклонил запрос. / The service rejected the request.",
        );
    }
    let lower = reason.to_lowercase();
    let contains = |terms: &[&str]| terms.iter().any(|term| lower.contains(term));
    if contains(&["database is locked", "database table is locked"]) {
        (
            "database_locked",
            "База данных занята. Повторите попытку позже. / The database is busy. Try again later.",
        )
    } else if contains(&["disk is full", "no space left", "os error 28"]) {
        (
            "disk_full",
            "На диске недостаточно места. / Not enough disk space.",
        )
    } else if contains(&[
        "permission denied",
        "access is denied",
        "read-only",
        "readonly database",
    ]) {
        (
            "permission_denied",
            "Недостаточно прав для доступа к данным. / Permission to access the data was denied.",
        )
    } else if contains(&["no such file", "file not found", "cannot find the file"]) {
        ("file_not_found", "Файл не найден. / File not found.")
    } else if contains(&[
        "sqlite",
        "database",
        "constraint failed",
        "no such table",
        "версия базы",
    ]) {
        (
            "database_error",
            "Не удалось выполнить операцию с базой данных. / The database operation failed.",
        )
    } else if contains(&["неподдерживаемая версия резервной копии"])
    {
        (
            "backup_version",
            "Версия резервной копии не поддерживается. / Unsupported backup version.",
        )
    } else if contains(&[
        "at line ",
        "invalid type:",
        "missing field",
        "формат резервной копии",
        "структуры резервной копии",
        "invalid args",
    ]) {
        (
            "invalid_data",
            "Не удалось прочитать данные. Проверьте их формат. / Could not read the data. Check the format.",
        )
    } else if contains(&["timed out", "timeout", "время ожидания"]) {
        (
            "timeout",
            "Истекло время ожидания ответа. / The request timed out.",
        )
    } else if contains(&["certificate", "tls error"]) {
        (
            "tls_error",
            "Не удалось проверить защищённое соединение. / Could not verify the secure connection.",
        )
    } else if contains(&[
        "connection",
        "network",
        "dns error",
        "sending request",
        "подключени",
    ]) {
        (
            "network",
            "Не удалось подключиться к сервису. / Could not connect to the service.",
        )
    } else if contains(&["signature", "цифровой подписи"]) {
        (
            "signature",
            "Не удалось проверить подпись. / Signature verification failed.",
        )
    } else {
        (
            "unknown",
            "Операция завершилась ошибкой. Исходный текст скрыт для защиты личных данных. / The operation failed. The original error is hidden to protect personal data.",
        )
    }
}

pub(super) fn write(dir: &Path, stage: &'static str, operation: &str, reason: &str) {
    if crate::browser_engine::already_reported(reason)
        || matches!(
            reason,
            crate::catalog::login::CANCELLED
                | "Вход через Google отменён. / Google sign-in cancelled."
                | "Загрузка из LinkedIn отменена. / LinkedIn import cancelled."
        )
    {
        return;
    }
    let (code, message) = if matches!(
        operation,
        "window_error" | "unhandled_rejection" | "render_page"
    ) {
        let kind = match reason {
            "TypeError" | "ReferenceError" | "SyntaxError" | "RangeError"
            | "QuotaExceededError" => reason,
            _ => "Error",
        };
        (
            kind,
            "Ошибка в интерфейсе приложения. / An error occurred in the application interface.",
        )
    } else {
        classify(reason)
    };
    let mut details = format!(
        "operation={operation}\n{code}\nCareerAssist={}\nOS={} ({})",
        env!("CARGO_PKG_VERSION"),
        std::env::consts::OS,
        std::env::consts::ARCH
    );
    if let Some(status) = http_status(reason) {
        details.push_str(&format!("\nHTTP {status}"));
    }
    record(dir, stage, message, details);
}

pub(super) fn command(dir: &Path, operation: &str, reason: &str) {
    match operation {
        "report_application_error"
        | "diagnostic_logs"
        | "clear_diagnostic_logs"
        | "browser_install" => (),
        _ => match section(operation) {
            Some(stage) => write(dir, stage, operation, reason),
            None => write(dir, "app", "unknown_command", reason),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::diagnostics::read;

    #[test]
    fn all_registered_commands_have_a_section_or_a_dedicated_handler() {
        let handlers = include_str!("../main.rs")
            .split_once("tauri::generate_handler![")
            .unwrap()
            .1
            .split_once(']')
            .unwrap()
            .0;
        for path in handlers.split(',').map(str::trim).filter(|s| !s.is_empty()) {
            let name = path.rsplit("::").next().unwrap();
            if !matches!(
                name,
                "browser_install"
                    | "diagnostic_logs"
                    | "clear_diagnostic_logs"
                    | "report_application_error"
            ) {
                assert!(section(name).is_some(), "Missing log section for {name}");
            }
        }
    }

    #[test]
    fn mixed_history_preserves_known_errors_and_filters_private_data() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        record(dir, "probe", "Browser", "sandbox".into());
        let offline = "Не удалось подключиться к Ollama. Проверьте, что локальный сервер запущен. / Could not reach Ollama. Check that the local server is running.";
        command(dir, "ai_test_connection", offline);
        command(dir, "save_vacancy", "Введите название вакансии.");
        command(
            dir,
            "restore_backup",
            "Ошибка структуры резервной копии: private@example.org",
        );
        write(
            dir,
            "linkedin",
            "linkedin_description_queue",
            "HTTP 429 https://private.example/?token=private",
        );
        command(
            dir,
            "private_input",
            "Текст private. / Untrusted private translation.",
        );
        command(dir, "window_error", "private");
        command(dir, "browser_tick", crate::browser_engine::LAUNCH_FAILED);
        command(dir, "diagnostic_logs", "failure");
        command(dir, "catalog_open_login", crate::catalog::login::CANCELLED);
        command(
            dir,
            "gmail_connect",
            "Вход через Google отменён. / Google sign-in cancelled.",
        );
        let entries = read(dir).unwrap();
        assert_eq!(
            entries
                .iter()
                .map(|entry| entry.stage.as_str())
                .collect::<Vec<_>>(),
            [
                "interface",
                "app",
                "linkedin",
                "backup",
                "vacancies",
                "ai",
                "probe"
            ]
        );
        assert!(entries[2].details.contains("HTTP 429"));
        assert!(entries[3].details.contains("invalid_data"));
        assert_eq!(entries[4].message, "Введите название вакансии.");
        assert_eq!(entries[5].message, offline);
        assert!(!serde_json::to_string(&entries).unwrap().contains("private"));
    }

    #[test]
    fn error_categories_do_not_echo_system_messages_or_fake_status_codes() {
        assert_eq!(classify("database is locked").0, "database_locked");
        assert_eq!(
            classify("Permission denied: /home/user/secret").0,
            "permission_denied"
        );
        assert_eq!(classify("HTTP 503 Service Unavailable").0, "http_error");
        assert_eq!(http_status("HTTP 123456"), None);
        assert_eq!(http_status("HTTP 200"), None);
    }
}
