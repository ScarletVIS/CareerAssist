//! One delivery per reserved application. Only send to the reviewed recipient;
//! a missing or unreadable acknowledgement must never trigger another POST.
use super::{Account, MAIL, MessageId, account, current_revision, oauth, parse, path, profile};
use crate::{
    external_apply::resume_docx, external_form::Outcome, store::external_apply::valid_email,
};
use base64::prelude::{BASE64_STANDARD, BASE64_URL_SAFE_NO_PAD, Engine};
use std::time::SystemTime;
use tauri::{AppHandle, Manager};

const CHANGED: &str =
    "Аккаунт Gmail изменился. Проверьте правило. / Gmail account changed. Check the rule.";
const INVALID: &str =
    "Проверьте адреса, тему, письмо и резюме. / Check the addresses, subject, letter and résumé.";
const UNCERTAIN: &str = "Gmail не подтвердил отправку. Проверьте папку «Отправленные». / Gmail did not confirm delivery. Check Sent mail.";

fn sending_account(app: &AppHandle) -> Result<Account, String> {
    account(app)?
        .filter(|account| account.can_send && mailbox(&account.email))
        .ok_or_else(|| oauth::SEND_PERMISSION.into())
}

fn check_rule(
    db: &rusqlite::Connection,
    expected_sender: &str,
    revision: i64,
) -> crate::store::Result<()> {
    crate::store::apply_claim::check_mode(db, false)?;
    let active: bool = db.query_row(
        "SELECT EXISTS(SELECT 1 FROM unified_apply_rule
         WHERE enabled=1 AND revision=?1 AND resume_id IS NOT NULL
         AND json_extract(config,'$.gmail')=1 AND json_extract(config,'$.sender')=?2)",
        rusqlite::params![revision, expected_sender],
        |row| row.get(0),
    )?;
    if !active {
        return Err(
            "Правило изменилось. Письмо не отправлено. / Rule changed. Email not sent.".into(),
        );
    }
    Ok(())
}

pub(crate) fn sender(app: &AppHandle) -> Result<String, String> {
    Ok(sending_account(app)?.email)
}

fn mailbox(address: &str) -> bool {
    address.len() <= 254
        && valid_email(address)
        && address.split_once('@').is_some_and(|(local, _)| {
            local.len() <= 64
                && !local.starts_with('.')
                && !local.ends_with('.')
                && !local.contains("..")
        })
}

// Fold only between RFC 2047 encoded words, never inside a UTF-8 character.
fn subject(mut text: &str) -> String {
    let mut words = vec![];
    while !text.is_empty() {
        let mut end = text.len().min(42);
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        words.push(format!(
            "=?UTF-8?B?{}?=",
            BASE64_STANDARD.encode(&text[..end])
        ));
        text = &text[end..];
    }
    words.join("\r\n ")
}

fn append_part(message: &mut String, bytes: &[u8]) {
    // 57 input bytes yield 76 base64 characters per MIME line.
    for chunk in bytes.chunks(57) {
        BASE64_STANDARD.encode_string(chunk, message);
        message.push_str("\r\n");
    }
}

fn raw_message(
    from: &str,
    to: &str,
    title: &str,
    letter: &str,
    resume: &str,
) -> Result<String, String> {
    if !mailbox(from)
        || !mailbox(to)
        || from.eq_ignore_ascii_case(to)
        || title.trim().is_empty()
        || title.chars().any(char::is_control)
        || title.len() > 4096
        || letter.trim().is_empty()
        || resume.trim().is_empty()
    {
        return Err(INVALID.into());
    }
    let docx = resume_docx(resume)?;
    let date = httpdate::fmt_http_date(SystemTime::now()).replace("GMT", "+0000");
    // This boundary cannot occur in a standard base64 encoded part.
    let mut message = format!(
        "Date: {date}\r\nFrom: {from}\r\nTo: {to}\r\nSubject: {}\r\n\
         MIME-Version: 1.0\r\nContent-Type: multipart/mixed; boundary=\"careerassist_docx\"\r\n\r\n\
         --careerassist_docx\r\nContent-Type: text/plain; charset=UTF-8\r\n\
         Content-Transfer-Encoding: base64\r\n\r\n",
        subject(title)
    );
    let text = letter
        .replace("\r\n", "\n")
        .replace('\r', "\n")
        .replace('\n', "\r\n");
    append_part(&mut message, text.as_bytes());
    message.push_str(
        "--careerassist_docx\r\n\
         Content-Type: application/vnd.openxmlformats-officedocument.wordprocessingml.document\r\n\
         Content-Disposition: attachment; filename=\"resume.docx\"\r\n\
         Content-Transfer-Encoding: base64\r\n\r\n",
    );
    append_part(&mut message, &docx);
    message.push_str("--careerassist_docx--\r\n");
    Ok(BASE64_URL_SAFE_NO_PAD.encode(message))
}

async fn prepare(
    app: &AppHandle,
    expected_sender: &str,
    raw: String,
) -> Result<reqwest::RequestBuilder, String> {
    let mut account = sending_account(app)?;
    if account.email != expected_sender {
        return Err(CHANGED.into());
    }
    let client = oauth::client()?;
    let token = account
        .credentials
        .refresh(&client, &account.refresh_token)
        .await?;
    token.check_send_refresh()?;
    let identity = profile(&client, &token.access_token).await?;
    if identity.email != expected_sender || current_revision(app)? != account.collection {
        return Err(CHANGED.into());
    }
    if let Some(refresh) = token.refresh_token {
        account.refresh_token = refresh;
        account.save(&path(app)?)?;
    }
    Ok(client
        .post(format!("{MAIL}/messages/send?fields=id"))
        .bearer_auth(token.access_token)
        .json(&serde_json::json!({"raw":raw})))
}

pub(crate) async fn send_application(
    app: &AppHandle,
    expected_sender: &str,
    recipient: &str,
    title: &str,
    letter: &str,
    resume: &str,
    revision: i64,
) -> Outcome {
    let raw = match raw_message(expected_sender, recipient, title, letter, resume) {
        Ok(raw) => raw,
        Err(reason) => return Outcome::Skipped(reason),
    };
    // Serialize against OAuth, disconnect and reply sync until we have an
    // acknowledgement. Redirects and automatic retries are disabled in oauth.
    let _session = super::SESSION.lock().await;
    let request = match prepare(app, expected_sender, raw).await {
        Ok(request) => request,
        Err(reason) => return Outcome::Skipped(reason),
    };
    // The user might have paused dispatch or entered test mode while Gmail
    // was syncing or refreshing the session. Check again just before POST.
    if let Err(reason) = crate::with_db(app.state(), |db| check_rule(db, expected_sender, revision))
    {
        return Outcome::Skipped(reason);
    }
    let Ok(response) = request.send().await else {
        return Outcome::Uncertain(UNCERTAIN.into());
    };
    delivery_result(response).await
}

async fn delivery_result(response: reqwest::Response) -> Outcome {
    let status = response.status();
    if status.is_client_error() && status != reqwest::StatusCode::REQUEST_TIMEOUT {
        if matches!(status.as_u16(), 401 | 403) {
            return Outcome::Skipped(oauth::SEND_PERMISSION.into());
        }
        return Outcome::Skipped(format!(
            "HTTP {}. Gmail отклонил письмо. / Gmail rejected the email.",
            status.as_u16()
        ));
    }
    match parse::<MessageId>(response).await {
        Ok(message) if !message.id.trim().is_empty() => Outcome::Sent,
        _ => Outcome::Uncertain(UNCERTAIN.into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FROM: &str = "applicant@example.org";
    const TO: &str = "team+jobs@example.com";

    #[test]
    fn rechecks_send_mode_and_rule_after_oauth() {
        let db = crate::store::open(std::path::Path::new(":memory:")).unwrap();
        assert!(check_rule(&db, FROM, 0).is_err());
        db.execute_batch(
            r#"INSERT INTO document_version(id,kind,body) VALUES(2,'resume','CV');
            UPDATE unified_apply_rule SET enabled=1,revision=4,resume_id=2,
              config='{"gmail":true,"sender":"applicant@example.org"}';"#,
        )
        .unwrap();
        check_rule(&db, FROM, 4).unwrap();
        assert!(check_rule(&db, TO, 4).is_err());
        db.execute_batch("UPDATE unified_apply_rule SET dry_run=1")
            .unwrap();
        assert!(check_rule(&db, FROM, 4).is_err());
        db.execute_batch("UPDATE unified_apply_rule SET dry_run=0,revision=5")
            .unwrap();
        assert!(check_rule(&db, FROM, 4).is_err());
        db.execute_batch("UPDATE unified_apply_rule SET enabled=0")
            .unwrap();
        assert!(check_rule(&db, FROM, 5).is_err());
    }

    #[tokio::test]
    async fn requires_success_with_message_id() {
        let response = |status: u16, body: &'static str| {
            tauri::http::Response::builder()
                .status(status)
                .body(body)
                .unwrap()
                .into()
        };
        let sent = r#"{"id":"test-message-id"}"#;
        assert!(matches!(
            delivery_result(response(200, sent)).await,
            Outcome::Sent
        ));
        for (status, body) in [
            (200, "{}"),
            (200, r#"{"id":""}"#),
            (302, ""),
            (408, ""),
            (503, sent),
        ] {
            assert!(matches!(
                delivery_result(response(status, body)).await,
                Outcome::Uncertain(_)
            ));
        }
        for status in [400, 401, 403, 429] {
            assert!(matches!(
                delivery_result(response(status, "")).await,
                Outcome::Skipped(_)
            ));
        }
    }

    #[test]
    fn rejects_header_injection_multiple_recipients_and_empty_content() {
        for to in [
            FROM,
            "x@example.org,other@example.org",
            "x@example.org\r\nBcc: y@example.org",
            "x..a@example.org",
            "a <a@example.org>",
        ] {
            assert!(raw_message(FROM, to, "Role", "Letter", "CV").is_err());
        }
        for title in ["", "a\nBcc: x@example.org", "a\rCC: test@example.org"] {
            assert!(raw_message(FROM, TO, title, "Letter", "CV").is_err());
        }
        assert!(raw_message(FROM, TO, "Role", " ", "CV").is_err());
        assert!(raw_message(FROM, TO, "Role", "Letter", "").is_err());
    }

    #[test]
    fn sends_one_plain_text_part_and_selected_docx_with_encoded_subject() {
        use std::io::{Cursor, Read};
        let title = "Инженер Rust / разработчик 🎓".repeat(4);
        let letter = "Добрый день!\n--careerassist_docx\nBcc: other@example.org";
        let raw = raw_message(FROM, TO, &title, letter, "Тест CV").unwrap();
        let message = String::from_utf8(BASE64_URL_SAFE_NO_PAD.decode(raw).unwrap()).unwrap();
        let parts: Vec<_> = message.split("--careerassist_docx").collect();
        assert_eq!(parts.len(), 4);
        assert!(parts[0].contains(&format!("From: {FROM}\r\nTo: {TO}\r\n")));
        assert!(!message.contains("Bcc:"));
        let subject = parts[0]
            .split_once("Subject: ")
            .unwrap()
            .1
            .split_once("\r\nMIME-Version")
            .unwrap()
            .0;
        let decoded: String = subject
            .split("\r\n ")
            .map(|word| {
                assert!(word.len() <= 75);
                let base64 = word
                    .strip_prefix("=?UTF-8?B?")
                    .unwrap()
                    .strip_suffix("?=")
                    .unwrap();
                String::from_utf8(BASE64_STANDARD.decode(base64).unwrap()).unwrap()
            })
            .collect();
        assert_eq!(decoded, title);
        let body = |part: &str| {
            let data = part.split_once("\r\n\r\n").unwrap().1;
            assert!(data.lines().all(|line| line.len() <= 76));
            BASE64_STANDARD.decode(data.replace("\r\n", "")).unwrap()
        };
        assert_eq!(body(parts[1]), letter.replace('\n', "\r\n").as_bytes());
        assert!(parts[2].contains("filename=\"resume.docx\""));
        let mut zip = zip::ZipArchive::new(Cursor::new(body(parts[2]))).unwrap();
        let mut xml = String::new();
        zip.by_name("word/document.xml")
            .unwrap()
            .read_to_string(&mut xml)
            .unwrap();
        assert!(xml.contains("Тест CV"));
    }
}
