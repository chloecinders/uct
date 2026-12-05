use std::io::Write as _;
use std::path::PathBuf;
use std::time::Duration;

use serde_json::{Value, json};
use ureq::Agent;
use ureq::http::Uri;

#[derive(Clone, Debug, PartialEq)]
pub struct Choice {
    pub value: Value,
    pub label: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Account {
    pub name: String,
    pub regions: Vec<Choice>,
    pub visibilities: Vec<Choice>,
    pub guilds: Vec<Choice>,
    pub default_region: Option<String>,
}

impl Account {
    fn from_login(login: &Value) -> Account {
        let find = |key: &str| {
            login
                .get("user")
                .and_then(|user| user.get(key))
                .or_else(|| login.get(key))
                .cloned()
                .unwrap_or(Value::Null)
        };
        let choices = |key: &str| -> Vec<Choice> {
            find(key)
                .as_array()
                .map(|items| {
                    items
                        .iter()
                        .map(|item| Choice {
                            value: item["value"].clone(),
                            label: item["label"].as_str().unwrap_or_default().to_string(),
                        })
                        .collect()
                })
                .unwrap_or_default()
        };

        let name = ["userName", "name", "displayName"]
            .iter()
            .find_map(|key| find(key).as_str().map(str::to_string))
            .unwrap_or_default();
        Account {
            name,
            regions: choices("regionOrServerSelectItems"),
            visibilities: choices("reportVisibilitySelectItems"),
            guilds: choices("guildSelectItems"),
            default_region: find("characters")
                .get(0)
                .and_then(|character| character["region"]["shortName"].as_str())
                .map(str::to_string),
        }
    }
}

pub struct Client {
    agent: Agent,
}

pub struct Parser {
    pub version: u64,
    pub script: String,
}

impl Client {
    pub fn new() -> Client {
        let agent: Agent = Agent::config_builder()
            .user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) archon/9.3.33 Chrome/138.0.7204.251 Electron/37.7.0 Safari/537.36")
            .http_status_as_error(false)
            .timeout_global(Some(Duration::from_secs(300)))
            .build()
            .into();

        let client = Client { agent };
        client.load_cookies();
        client
    }

    pub fn log_in(&self, email: &str, password: &str) -> Result<Account, String> {
        self.agent.cookie_jar_lock().clear();

        let body = json!({
            "email": email,
            "password": password,
            "version": "9.3.33",
            "clientTime": now_iso(),
        });

        let response = self.post_json("/desktop-client/log-in", &body)?;
        let account = Account::from_login(&response);
        self.save_cookies();

        save_private("account.json", response.to_string().as_bytes());
        save_private("email", email.as_bytes());
        Ok(account)
    }

    pub fn saved_account(&self) -> Option<Account> {
        if self.agent.cookie_jar_lock().iter().next().is_none() {
            return None;
        }

        let saved = load_private("account.json")?;
        let value: Value = serde_json::from_slice(&saved).ok()?;
        Some(Account::from_login(&value))
    }

    pub fn log_out(&self) {
        let _ = self.post_json("/desktop-client/log-out", &json!({}));
        self.agent.cookie_jar_lock().clear();
        let _ = std::fs::remove_file(data_dir().join("session"));
        let _ = std::fs::remove_file(data_dir().join("account.json"));
    }

    pub fn parser(&self) -> Result<Parser, String> {
        let page = self.get_text("/desktop-client/parser?id=1&ts=0&gameContentDetectionEnabled=false&metersEnabled=false&liveFightDataEnabled=false")?;
        let version = between(&page, "const parserVersion = ", ";")
            .and_then(|value| value.trim().parse::<u64>().ok())
            .ok_or("FF Logs' parser page has no parser version")?;

        let url = between(
            &page,
            "src=\"https://assets.rpglogs.com/js/log-parsers/",
            "\"",
        )
        .ok_or("FF Logs' parser page has no parser script")?;

        if !url.starts_with("parser-ff.") || url.contains(['/', '\\', '?']) {
            return Err(format!("unexpected parser script name {url}"));
        }

        let cached = data_dir().join(url);
        let script = match std::fs::read_to_string(&cached) {
            Ok(text) => text,
            Err(_) => {
                let full = format!("https://assets.rpglogs.com/js/log-parsers/{url}");
                let mut response = self
                    .agent
                    .get(&full)
                    .call()
                    .map_err(|error| error.to_string())?;

                log(&format!("GET {full} -> {}", response.status().as_u16()));

                if !response.status().is_success() {
                    return Err(format!(
                        "downloading the parser: HTTP {}",
                        response.status()
                    ));
                }

                let script = response
                    .body_mut()
                    .with_config()
                    .limit(32 << 20)
                    .read_to_string()
                    .map_err(|error| error.to_string())?;

                let _ = std::fs::create_dir_all(data_dir());
                let _ = std::fs::write(&cached, &script);
                script
            }
        };
        Ok(Parser { version, script })
    }

    pub fn create_report(&self, params: &Value) -> Result<String, String> {
        let response = self.post_json("/desktop-client/create-report", params)?;
        response["code"]
            .as_str()
            .map(str::to_string)
            .ok_or_else(|| format!("create-report returned no code: {response}"))
    }

    pub fn set_master_table(&self, code: &str, segment: u64, zip: &[u8]) -> Result<(), String> {
        let fields = [
            ("segmentId", segment.to_string()),
            ("isRealTime", "false".to_string()),
        ];

        self.post_form(
            &format!("/desktop-client/set-report-master-table/{code}"),
            &fields,
            zip,
        )
        .map(drop)
    }

    pub fn add_segment(&self, code: &str, parameters: &Value, zip: &[u8]) -> Result<u64, String> {
        let fields = [("parameters", parameters.to_string())];

        let response = self.post_form(
            &format!("/desktop-client/add-report-segment/{code}"),
            &fields,
            zip,
        )?;

        Ok(response["nextSegmentId"].as_u64().unwrap_or(0))
    }

    pub fn terminate_report(&self, code: &str) -> Result<(), String> {
        self.post_json(
            &format!("/desktop-client/terminate-report/{code}"),
            &json!({}),
        )
        .map(drop)
    }

    fn get_text(&self, path: &str) -> Result<String, String> {
        let mut response = self
            .agent
            .get(&format!("https://www.fflogs.com{path}"))
            .call()
            .map_err(|error| format!("GET {}: {error}", short_path(path)))?;

        let status = response.status().as_u16();
        let text = response
            .body_mut()
            .with_config()
            .limit(16 << 20)
            .read_to_string()
            .map_err(|error| error.to_string())?;

        log(&format!("GET {path} -> {status} {}", excerpt(&text)));

        match status {
            200..=299 => Ok(text),
            401 | 419 => Err("FF Logs logged you out. Log in again.".to_string()),
            _ => Err(format!(
                "GET {}: HTTP {status} {}",
                short_path(path),
                excerpt(&text)
            )),
        }
    }

    fn post_json(&self, path: &str, body: &Value) -> Result<Value, String> {
        retry(|| {
            let mut response = self
                .agent
                .post(&format!("https://www.fflogs.com{path}"))
                .header("Accept", "application/json")
                .send_json(body)
                .map_err(|error| Failure::Retry(format!("POST {path}: {error}")))?;
            read_response(path, &mut response)
        })
    }

    fn post_form(
        &self,
        path: &str,
        fields: &[(&str, String)],
        zip: &[u8],
    ) -> Result<Value, String> {
        let boundary = format!("----uct{:016x}", random_u64());
        let mut body = Vec::with_capacity(zip.len() + 1024);

        for (name, value) in fields {
            let _ = write!(
                body,
                "--{boundary}\r\nContent-Disposition: form-data; name=\"{name}\"\r\n\r\n{value}\r\n"
            );
        }

        let _ = write!(
            body,
            "--{boundary}\r\nContent-Disposition: form-data; name=\"logfile\"; filename=\"blob\"\r\nContent-Type: application/zip\r\n\r\n"
        );

        body.extend_from_slice(zip);
        let _ = write!(body, "\r\n--{boundary}--\r\n");

        retry(|| {
            let mut response = self
                .agent
                .post(&format!("https://www.fflogs.com{path}"))
                .header("Accept", "application/json")
                .header(
                    "Content-Type",
                    &format!("multipart/form-data; boundary={boundary}"),
                )
                .send(&body[..])
                .map_err(|error| Failure::Retry(format!("POST {path}: {error}")))?;
            read_response(path, &mut response)
        })
    }

    fn save_cookies(&self) {
        let jar = self.agent.cookie_jar_lock();
        let text: String = jar
            .iter()
            .map(|cookie| format!("{}={}\n", cookie.name(), cookie.value()))
            .collect();
        drop(jar);
        save_private("session", text.as_bytes());
    }

    fn load_cookies(&self) {
        let Some(saved) = load_private("session") else {
            return;
        };

        let Ok(uri) = "https://www.fflogs.com".parse::<Uri>() else {
            return;
        };

        let mut jar = self.agent.cookie_jar_lock();

        for line in String::from_utf8_lossy(&saved).lines() {
            if line.is_empty() {
                continue;
            }

            if let Ok(cookie) = ureq::Cookie::parse(format!("{line}; Path=/"), &uri) {
                let _ = jar.insert(cookie, &uri);
            }
        }
    }
}

enum Failure {
    Retry(String),
    Fatal(String),
}

fn retry(mut attempt: impl FnMut() -> Result<Value, Failure>) -> Result<Value, String> {
    let mut last = String::new();

    for round in 0..5 {
        if round > 0 {
            std::thread::sleep(Duration::from_secs(10));
        }

        match attempt() {
            Ok(value) => return Ok(value),
            Err(Failure::Fatal(error)) => return Err(error),
            Err(Failure::Retry(error)) => last = error,
        }
    }

    Err(last)
}

fn read_response(
    path: &str,
    response: &mut ureq::http::Response<ureq::Body>,
) -> Result<Value, Failure> {
    let status = response.status().as_u16();
    let text = response
        .body_mut()
        .with_config()
        .limit(16 << 20)
        .read_to_string()
        .unwrap_or_default();

    if path.ends_with("/log-in") {
        log(&format!("POST {path} -> {status}"));
    } else {
        log(&format!("POST {path} -> {status} {}", excerpt(&text)));
    }

    let value: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
    let message = || {
        value["message"]
            .as_str()
            .map(str::to_string)
            .unwrap_or_else(|| text.chars().take(200).collect())
    };

    match status {
        200..=299 => Ok(value),
        401 | 419 => Err(Failure::Fatal(
            "FF Logs logged you out. Log in again.".to_string(),
        )),
        500..=599 | 429 => Err(Failure::Retry(format!(
            "POST {path}: HTTP {status} {}",
            message()
        ))),
        _ => Err(Failure::Fatal(format!(
            "POST {path}: HTTP {status} {}",
            message()
        ))),
    }
}

fn short_path(path: &str) -> &str {
    path.split('?').next().unwrap_or(path)
}

fn excerpt(text: &str) -> String {
    text.chars()
        .take(300)
        .map(|character| {
            if character.is_control() {
                ' '
            } else {
                character
            }
        })
        .collect()
}

pub fn log(line: &str) {
    use std::io::Write as _;
    let _ = std::fs::create_dir_all(data_dir());
    let path = data_dir().join("upload.log");

    if std::fs::metadata(&path).is_ok_and(|metadata| metadata.len() > 1 << 20) {
        let _ = std::fs::remove_file(&path);
    }

    if let Ok(mut file) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
    {
        let _ = writeln!(file, "{} {line}", now_iso());
    }
}

fn between<'a>(text: &'a str, start: &str, end: &str) -> Option<&'a str> {
    let start_index = text.find(start)? + start.len();
    let end_index = text[start_index..].find(end)? + start_index;
    Some(&text[start_index..end_index])
}

pub fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_millis() as u64)
}

fn now_iso() -> String {
    let ms = now_ms();
    let secs = (ms / 1000) as i64;
    let (days, rem) = (secs.div_euclid(86400), secs.rem_euclid(86400));
    let shifted_days = days + 719468;
    let era = shifted_days.div_euclid(146097);
    let doe = shifted_days - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);

    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}.{:03}Z",
        rem / 3600,
        rem % 3600 / 60,
        rem % 60,
        ms % 1000
    )
}

fn random_u64() -> u64 {
    use std::hash::{BuildHasher, RandomState};
    RandomState::new().hash_one(now_ms())
}

pub fn saved_email() -> Option<String> {
    load_private("email").and_then(|email| String::from_utf8(email).ok())
}

pub fn data_dir() -> PathBuf {
    std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_default()
        .join("uct")
        .join("fflogs")
}

fn save_private(name: &str, data: &[u8]) {
    let Some(encrypted) = dpapi::protect(data) else {
        return;
    };

    let _ = std::fs::create_dir_all(data_dir());
    let _ = std::fs::write(data_dir().join(name), encrypted);
}

fn load_private(name: &str) -> Option<Vec<u8>> {
    let encrypted = std::fs::read(data_dir().join(name)).ok()?;
    dpapi::unprotect(&encrypted)
}

mod dpapi {
    use windows::Win32::Foundation::{HLOCAL, LocalFree};
    use windows::Win32::Security::Cryptography::{
        CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
    };

    pub fn protect(data: &[u8]) -> Option<Vec<u8>> {
        let input = CRYPT_INTEGER_BLOB {
            cbData: data.len() as u32,
            pbData: data.as_ptr() as *mut u8,
        };

        let mut output = CRYPT_INTEGER_BLOB::default();

        unsafe {
            CryptProtectData(
                &input,
                None,
                None,
                None,
                None,
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
            .ok()?;
            Some(take(output))
        }
    }

    pub fn unprotect(data: &[u8]) -> Option<Vec<u8>> {
        let input = CRYPT_INTEGER_BLOB {
            cbData: data.len() as u32,
            pbData: data.as_ptr() as *mut u8,
        };

        let mut output = CRYPT_INTEGER_BLOB::default();

        unsafe {
            CryptUnprotectData(
                &input,
                None,
                None,
                None,
                None,
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
            .ok()?;
            Some(take(output))
        }
    }

    unsafe fn take(blob: CRYPT_INTEGER_BLOB) -> Vec<u8> {
        let bytes =
            unsafe { std::slice::from_raw_parts(blob.pbData, blob.cbData as usize) }.to_vec();

        unsafe {
            let _ = LocalFree(Some(HLOCAL(blob.pbData.cast())));
        }

        bytes
    }
}
