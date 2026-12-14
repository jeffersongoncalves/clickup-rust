//! ClickUp REST client (API v2 for the hierarchy, tasks and comments, v3 for
//! Docs), the stored credentials, and date helpers.

use serde_json::{Map, Value, json};
use std::path::PathBuf;

/// Message shown when a command needs a token and none is saved.
pub const NOT_AUTHENTICATED: &str =
    "Not authenticated. Run \"clickup auth:save\" first (or set CLICKUP_TOKEN).";

const API_URL: &str = "https://api.clickup.com/api";

/// HOME, then USERPROFILE, then HOMEDRIVE+HOMEPATH, then `~`.
fn home() -> String {
    let var = |k: &str| std::env::var(k).ok().filter(|v| !v.is_empty());
    var("HOME")
        .or_else(|| var("USERPROFILE"))
        .or_else(|| Some(format!("{}{}", var("HOMEDRIVE")?, var("HOMEPATH")?)))
        .unwrap_or_else(|| "~".into())
}

/// `~/.clickup/config.json`.
pub fn config_path() -> PathBuf {
    let sep = std::path::MAIN_SEPARATOR;
    PathBuf::from(format!("{}{sep}.clickup{sep}config.json", home()))
}

fn env(key: &str) -> Option<String> {
    std::env::var(key).ok().filter(|v| !v.is_empty())
}

#[derive(Default)]
pub struct Credentials {
    pub token: String,
    pub workspace: Option<String>,
}

impl Credentials {
    /// The saved file, without the environment overrides.
    pub fn saved() -> Option<Self> {
        let data: Value =
            serde_json::from_str(&std::fs::read_to_string(config_path()).ok()?).ok()?;
        let field = |k: &str| {
            data.get(k)
                .and_then(Value::as_str)
                .filter(|v| !v.is_empty())
                .map(str::to_string)
        };
        Some(Self {
            token: field("token").unwrap_or_default(),
            workspace: field("workspace_id"),
        })
    }

    /// CLICKUP_TOKEN / CLICKUP_WORKSPACE win over the saved file. None
    /// without a token.
    pub fn load() -> Option<Self> {
        let saved = Self::saved().unwrap_or_default();
        let credentials = Self {
            token: env("CLICKUP_TOKEN").unwrap_or(saved.token),
            workspace: env("CLICKUP_WORKSPACE").or(saved.workspace),
        };
        (!credentials.token.is_empty()).then_some(credentials)
    }

    pub fn save(&self) -> std::io::Result<()> {
        let path = config_path();
        if let Some(dir) = path.parent().filter(|d| !d.is_dir()) {
            let mut builder = std::fs::DirBuilder::new();
            builder.recursive(true);
            #[cfg(unix)]
            std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
            builder.create(dir)?;
        }
        let data = json!({"token": self.token, "workspace_id": self.workspace});
        std::fs::write(
            &path,
            serde_json::to_string_pretty(&data).unwrap_or_default(),
        )?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));
        }
        Ok(())
    }
}

/// Readable message from a ClickUp error body: v2 sends `{"err", "ECODE"}`,
/// v3 `{"message"}` or `{"err"}`.
pub fn error_message(status: u16, body: &Value) -> String {
    if status == 401 {
        return "Authentication failed (HTTP 401). Check your token.".into();
    }
    if status == 429 {
        return "Rate limited by ClickUp (HTTP 429). Try again in a minute.".into();
    }
    let field = |k: &str| {
        body.get(k)
            .and_then(Value::as_str)
            .filter(|v| !v.is_empty())
    };
    match (field("err").or_else(|| field("message")), field("ECODE")) {
        (Some(message), Some(code)) => format!("{message} ({code})"),
        (Some(message), None) => message.to_string(),
        _ => format!("HTTP {status}"),
    }
}

pub struct Client {
    base: String,
    agent: ureq::Agent,
    token: String,
    pub workspace: Option<String>,
}

pub type Query<'a> = [(&'a str, String)];

impl Client {
    pub fn new() -> Result<Self, String> {
        let credentials = Credentials::load().ok_or(NOT_AUTHENTICATED)?;
        Ok(Self::with_token(credentials.token, credentials.workspace))
    }

    pub fn with_token(token: String, workspace: Option<String>) -> Self {
        let config = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .build();
        Self {
            base: env("CLICKUP_API_URL")
                .unwrap_or_else(|| API_URL.into())
                .trim_end_matches('/')
                .to_string(),
            agent: config.into(),
            token,
            workspace,
        }
    }

    /// The workspace (team) id every workspace-scoped call needs.
    pub fn workspace(&self) -> Result<&str, String> {
        self.workspace.as_deref().ok_or_else(|| {
            "No workspace set. Run \"clickup auth:save\" or pass --workspace.".to_string()
        })
    }

    fn prepare<B>(
        &self,
        request: ureq::RequestBuilder<B>,
        query: &Query,
    ) -> ureq::RequestBuilder<B> {
        request
            .header("Accept", "application/json")
            .header("Content-Type", "application/json")
            // Personal tokens (pk_...) go in as is, no "Bearer".
            .header("Authorization", &self.token)
            .query_pairs(query.iter().map(|(k, v)| (*k, v.as_str())))
    }

    fn request(
        &self,
        method: &str,
        path: &str,
        query: &Query,
        body: Option<&Value>,
    ) -> Result<Value, String> {
        let url = format!("{}{path}", self.base);
        let body = body.map(Value::to_string).unwrap_or_default();
        let response = match method {
            "POST" => self.prepare(self.agent.post(&url), query).send(body),
            "PUT" => self.prepare(self.agent.put(&url), query).send(body),
            "DELETE" => self.prepare(self.agent.delete(&url), query).call(),
            _ => self.prepare(self.agent.get(&url), query).call(),
        };
        let mut response = response.map_err(|e| format!("HTTP request failed: {e}"))?;
        let status = response.status().as_u16();
        let text = response
            .body_mut()
            .with_config()
            .limit(256 * 1024 * 1024)
            .read_to_string()
            .map_err(|e| format!("HTTP request failed: {e}"))?;
        let decoded = match serde_json::from_str(&text) {
            Ok(v @ (Value::Object(_) | Value::Array(_))) => v,
            _ => Value::Object(Map::new()),
        };
        if status >= 400 {
            return Err(error_message(status, &decoded));
        }
        Ok(decoded)
    }

    pub fn get(&self, path: &str, query: &Query) -> Result<Value, String> {
        self.request("GET", path, query, None)
    }

    pub fn post(&self, path: &str, query: &Query, body: &Value) -> Result<Value, String> {
        self.request("POST", path, query, Some(body))
    }

    pub fn put(&self, path: &str, query: &Query, body: &Value) -> Result<Value, String> {
        self.request("PUT", path, query, Some(body))
    }

    pub fn delete(&self, path: &str, query: &Query) -> Result<Value, String> {
        self.request("DELETE", path, query, None)
    }

    /// Query that lets task endpoints take a custom task id (`DEV-123`):
    /// ClickUp needs `custom_task_ids=true` plus the workspace id.
    pub fn task_query(&self, id: &str) -> Result<Vec<(&'static str, String)>, String> {
        if is_custom_id(id) {
            Ok(vec![
                ("custom_task_ids", "true".into()),
                ("team_id", self.workspace()?.to_string()),
            ])
        } else {
            Ok(Vec::new())
        }
    }
}

/// Native task ids are alphanumeric (`86b0x1y2z`); custom ids carry a prefix
/// and a dash (`DEV-123`).
pub fn is_custom_id(id: &str) -> bool {
    id.contains('-')
}

// --- Dates --------------------------------------------------------------------

/// Days since 1970-01-01 for a civil date (Howard Hinnant's algorithm).
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (
        if m <= 2 {
            yoe + era * 400 + 1
        } else {
            yoe + era * 400
        },
        m,
        d,
    )
}

/// `YYYY-MM-DD` (UTC midnight) to Unix milliseconds, as ClickUp dates are.
pub fn date_to_ms(date: &str) -> Result<i64, String> {
    let invalid = || format!("Invalid date \"{date}\". Use YYYY-MM-DD.");
    let parts: Vec<&str> = date.split('-').collect();
    let [y, m, d] = parts.as_slice() else {
        return Err(invalid());
    };
    let (y, m, d): (i64, i64, i64) = (
        y.parse().map_err(|_| invalid())?,
        m.parse().map_err(|_| invalid())?,
        d.parse().map_err(|_| invalid())?,
    );
    if y.to_string().len() != 4 || !(1..=12).contains(&m) || !(1..=31).contains(&d) {
        return Err(invalid());
    }
    Ok(days_from_civil(y, m, d) * 86_400_000)
}

/// Unix milliseconds (number or numeric string) to `YYYY-MM-DD`, "-" when
/// missing.
pub fn ms_to_date(value: Option<&Value>) -> String {
    let ms = match value {
        Some(Value::String(s)) => s.parse::<i64>().ok(),
        Some(Value::Number(n)) => n.as_i64(),
        _ => None,
    };
    ms.map_or_else(
        || "-".into(),
        |ms| {
            let (y, m, d) = civil_from_days(ms.div_euclid(86_400_000));
            format!("{y:04}-{m:02}-{d:02}")
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_dates_both_ways() {
        assert_eq!(date_to_ms("1970-01-01"), Ok(0));
        assert_eq!(date_to_ms("2026-12-14"), Ok(1_797_206_400_000));
        assert_eq!(ms_to_date(Some(&json!("1797206400000"))), "2026-12-14");
        assert_eq!(ms_to_date(Some(&json!(951_782_400_000_i64))), "2000-02-29");
        assert_eq!(ms_to_date(Some(&Value::Null)), "-");
        assert!(date_to_ms("14/12/2026").is_err());
        assert!(date_to_ms("2026-13-01").is_err());
    }

    #[test]
    fn reads_v2_and_v3_errors() {
        assert_eq!(
            error_message(400, &json!({"err": "Task not found", "ECODE": "ITEM_013"})),
            "Task not found (ITEM_013)"
        );
        assert_eq!(
            error_message(400, &json!({"message": "Bad doc"})),
            "Bad doc"
        );
        assert_eq!(error_message(500, &json!({})), "HTTP 500");
        assert!(error_message(401, &json!({})).contains("Check your token"));
    }

    #[test]
    fn detects_custom_task_ids() {
        assert!(is_custom_id("DEV-123"));
        assert!(!is_custom_id("86b0x1y2z"));
    }
}
