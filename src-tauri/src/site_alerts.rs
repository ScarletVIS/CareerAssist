//! Only fixed event fields cross IPC or reach the diagnostic log. No URLs, page
//! text, search terms, account identifiers or raw browser exceptions.
use crate::{browser_engine::Provider, linkedin_searches::now};
use serde::Serialize;
use std::{
    collections::VecDeque,
    fs,
    io::{Seek, SeekFrom, Write},
    path::Path,
    sync::Mutex,
};
use tauri::{AppHandle, Manager, ipc::Channel};

pub(crate) fn has_captcha(doc: &dom_query::Document) -> bool {
    const HIDDEN: &str = "template,noscript,[hidden],[inert],[aria-hidden=true i],dialog:not([open]),[style*='display:none' i],[style*='display: none' i],[style*='visibility:hidden' i],[style*='visibility: hidden' i]";
    doc.select("form[action*='captcha' i], input[name='captchaText' i]:not([type=hidden i]), form#captcha-form, iframe[src*='/captcha/' i]")
        .iter()
        .any(|node| !node.is(HIDDEN) && !node.ancestors(None).is(HIDDEN))
}

#[derive(Clone, Copy, Serialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Action {
    Connect,
    Sync,
    Browse,
    Import,
    Search,
    Description,
}

#[derive(Clone, Copy, Serialize)]
pub(crate) struct Alert {
    timestamp: i64,
    provider: Provider,
    action: Action,
    event: &'static str,
}

#[derive(Default)]
pub(crate) struct Alerts {
    channel: Option<Channel<Alert>>,
    // The description worker can start before the webview is ready.
    pending: VecDeque<Alert>,
}

impl Alerts {
    fn deliver(&mut self, alert: Alert) {
        if self
            .channel
            .as_ref()
            .is_some_and(|channel| channel.send(alert).is_ok())
        {
            return;
        }
        self.channel = None;
        if self.pending.len() >= 64 {
            self.pending.pop_front();
        }
        self.pending.push_back(alert);
    }
}

#[tauri::command]
pub(crate) fn listen_site_alerts(state: tauri::State<'_, Mutex<Alerts>>, channel: Channel<Alert>) {
    let mut alerts = state.lock().unwrap_or_else(|err| err.into_inner());
    alerts.channel = Some(channel);
    for alert in std::mem::take(&mut alerts.pending) {
        alerts.deliver(alert);
    }
}

fn append(dir: &Path, alert: Alert) -> std::io::Result<()> {
    let path = dir.join("site-alerts.jsonl");
    let mut options = fs::OpenOptions::new();
    // Windows append-only handles cannot truncate a full log. Open without
    // truncating and choose the write position under the exclusive lock.
    options.create(true).write(true).truncate(false);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut line = serde_json::to_vec(&alert)?;
    line.push(b'\n');
    let mut file = options.open(path)?;
    file.try_lock()?;
    if file.metadata()?.len() >= 256 * 1024 {
        file.set_len(0)?;
    }
    file.seek(SeekFrom::End(0))?;
    file.write_all(&line)?;
    file.unlock()
}

pub(crate) fn captcha(app: &AppHandle, provider: Provider, action: Action) {
    let alert = Alert {
        timestamp: now(),
        provider,
        action,
        event: "captcha",
    };
    let state = app.state::<Mutex<Alerts>>();
    state
        .lock()
        .unwrap_or_else(|err| err.into_inner())
        .deliver(alert);
    if !app
        .path()
        .app_local_data_dir()
        .is_ok_and(|dir| append(&dir, alert).is_ok())
    {
        eprintln!("Could not write the local site alert log");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hidden_challenges_do_not_block_public_results() {
        let html = r#"<main>Jobs</main>
          <input type="hidden" name="captchaText">
          <form hidden action="/captcha"></form>
          <dialog><iframe src="/captcha/1"></iframe></dialog>
          <div style="display: none"><input name="captchaText"></div>"#;
        assert!(!has_captcha(&dom_query::Document::from(html)));
        assert!(has_captcha(&dom_query::Document::from(
            format!("{html}<input name='captchaText'>").as_str()
        )));
    }

    #[test]
    fn bounded_log_and_early_notifications_contain_only_fixed_metadata() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("site-alerts.jsonl");
        let mut alerts = Alerts::default();
        let alert = Alert {
            timestamp: 123,
            provider: Provider::Hh,
            action: Action::Sync,
            event: "captcha",
        };
        for timestamp in 0..70 {
            alerts.deliver(Alert { timestamp, ..alert });
        }
        assert_eq!(alerts.pending.len(), 64);
        assert_eq!(alerts.pending.front().unwrap().timestamp, 6);
        append(dir.path(), alert).unwrap();
        append(dir.path(), alert).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap().lines().count(), 2);
        fs::write(&path, vec![0; 256 * 1024]).unwrap();
        append(dir.path(), alert).unwrap();
        let logged: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        assert_eq!(
            logged,
            serde_json::json!({"provider":"hh","action":"sync","event":"captcha","timestamp":123})
        );
        append(
            dir.path(),
            Alert {
                timestamp: 124,
                ..alert
            },
        )
        .unwrap();
        let entries: Vec<serde_json::Value> = fs::read_to_string(path)
            .unwrap()
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0], logged);
        assert_eq!(entries[1]["timestamp"], 124);
    }
}
