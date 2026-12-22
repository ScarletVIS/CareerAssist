//! Only fixed launch errors and a validated library name may leave the worker.
use super::{Channel, VERSION};
use crate::diagnostics;
use serde::Deserialize;
use std::{
    env::consts::{ARCH, OS},
    path::Path,
};

#[derive(Debug, Default, Deserialize)]
#[serde(tag = "code", rename_all = "snake_case")]
pub(crate) enum Diagnostic {
    Sandbox,
    MissingLibrary {
        library: Option<String>,
    },
    MissingExecutable,
    Timeout,
    Crash,
    Permission,
    Dependency,
    #[default]
    #[serde(other)]
    Unknown,
}

pub(super) fn details(code: &str) -> String {
    format!("{code}\nOS={OS} ({ARCH})\nPlaywright={VERSION}")
}

impl Diagnostic {
    pub(super) fn message(&self, channel: Channel) -> &'static str {
        match self {
            Self::Sandbox if cfg!(target_os = "linux") && channel == Channel::Chromium => {
                "Система заблокировала песочницу Chromium. В Ubuntu проверьте ограничения AppArmor для пользовательских пространств имён. / Chromium sandbox blocked. On Ubuntu, check AppArmor restrictions on user namespaces."
            }
            Self::Sandbox => {
                "Система заблокировала запуск браузера в песочнице. / The system blocked the browser sandbox."
            }
            Self::MissingLibrary { .. } => {
                "Для запуска браузера не хватает системной библиотеки. / A system library required by the browser is missing."
            }
            Self::MissingExecutable if channel == Channel::Chrome => {
                "Google Chrome не найден. Установите его или проверьте настройки песочницы Chromium. / Google Chrome was not found. Install it or check the Chromium sandbox settings."
            }
            Self::MissingExecutable => {
                "Не найден исполняемый файл Chromium. Повторите установку. / Chromium executable not found. Retry installation."
            }
            Self::Timeout => "Истекло время ожидания запуска браузера. / Browser launch timed out.",
            Self::Crash => {
                "Браузер аварийно завершил работу при запуске. / The browser crashed on startup."
            }
            Self::Permission => {
                "Система отказала в доступе при запуске браузера. / Permission denied while launching the browser."
            }
            Self::Dependency => {
                "Не удалось загрузить зависимости браузера. Проверьте Python и Playwright. / Could not load browser dependencies. Check Python and Playwright."
            }
            Self::Unknown => "Не удалось запустить браузер. / Could not start the browser.",
        }
    }

    fn technical_details(&self, channel: Channel, context: &str) -> String {
        let reason = match self {
            Self::Sandbox => "Chromium sandboxing failed!",
            Self::MissingLibrary { library } => {
                let name = library.as_deref().filter(|s| {
                    s.len() <= 96
                        && s.starts_with("lib")
                        && s.contains(".so")
                        && s.bytes()
                            .all(|b| b.is_ascii_alphanumeric() || b"._+-".contains(&b))
                });
                name.unwrap_or("missing_library")
            }
            Self::MissingExecutable => "missing_executable",
            Self::Timeout => "timeout",
            Self::Crash => "crash",
            Self::Permission => "permission_denied",
            Self::Dependency => "dependency",
            Self::Unknown => "unknown",
        };
        details(&format!(
            "{context}\nchannel={}\nsandbox=true\n{reason}",
            channel.name()
        ))
    }

    pub(super) fn log(&self, root: &Path, stage: &'static str, channel: Channel, context: &str) {
        diagnostics::record(
            root,
            stage,
            self.message(channel),
            self.technical_details(channel, context),
        );
    }

    pub(super) fn chrome_fallback(root: &Path) {
        let info = Self::Sandbox.technical_details(Channel::Chromium, "BrowserType.launch");
        diagnostics::warning(
            root,
            "probe",
            "Система заблокировала песочницу Chromium. CareerAssist успешно переключился на Google Chrome с отдельным профилем. / The system blocked the Chromium sandbox. CareerAssist successfully switched to Google Chrome with a separate profile.",
            format!("{info}\nfallback=chrome"),
        );
    }
}
