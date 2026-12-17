//! Bind automatic generation to the provider disclosed at confirmation.
//! Credentials and model settings come from the running application only.
use super::{Result, workspace};
use crate::ai::Provider;
use rusqlite::{
    Connection, ToSql,
    types::{FromSql, FromSqlError, FromSqlResult, ToSqlOutput, ValueRef},
};

impl FromSql for Provider {
    fn column_result(value: ValueRef<'_>) -> FromSqlResult<Self> {
        serde_json::from_value(serde_json::Value::String(value.as_str()?.into()))
            .map_err(|e| FromSqlError::Other(Box::new(e)))
    }
}

impl ToSql for Provider {
    fn to_sql(&self) -> rusqlite::Result<ToSqlOutput<'_>> {
        let key = match self {
            Provider::Claude => "claude",
            Provider::ClaudeCode => "claudeCode",
            Provider::Codex => "codex",
            Provider::Ollama => "ollama",
        };
        Ok(ToSqlOutput::Borrowed(ValueRef::Text(key.as_bytes())))
    }
}

pub(super) fn validate(conn: &Connection, provider: Option<Provider>) -> Result<()> {
    if provider.is_none() || !crate::apply_letter::profile_ready(&workspace::get_profile(conn)?) {
        return Err("Настройте ИИ и заполните профессиональные данные профиля. / Set up AI and add professional details to your profile.".into());
    }
    Ok(())
}
