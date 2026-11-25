//! "Report a problem": a zip of redacted logs and facts, saved locally, and a link to a prefilled
//! GitHub issue. Nothing is sent anywhere: the person attaches the zip, since a link can't carry files.

#![forbid(unsafe_code)]

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

pub const REPO: &str = env!("CARGO_PKG_REPOSITORY");
pub const TEMPLATE: &str = "bug_report.yml";
const LINK_LOG_LINES: usize = 50;
/// GitHub answers longer links with "414 URI Too Long":
/// https://docs.github.com/en/issues/tracking-your-work-with-issues/using-issues/creating-an-issue
const MAX_URL: usize = 7_500;
const MAX_LOG: usize = 2 << 20;

#[derive(Debug, Clone, Default)]
pub struct Facts {
    pub from: String,
    pub version: String,
    pub daemon_version: Option<String>,
    pub device: Option<String>,
    pub device_error: Option<String>,
    pub plugins: Vec<String>,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct Options {
    /// Adds `opennexus.toml` too; no images.
    pub include_profiles: bool,
}

#[derive(Debug, Clone)]
pub struct Report {
    pub zip: PathBuf,
    pub issue_url: String,
}

pub fn reports_dir() -> Option<PathBuf> {
    opennexus_core::paths::log_dir().and_then(|l| l.parent().map(|p| p.join("reports")))
}

#[derive(Debug, Clone)]
pub struct Redactor {
    home: Option<String>,
    user: Option<String>,
}

impl Redactor {
    pub fn current() -> Self {
        let home = directories::BaseDirs::new().map(|d| d.home_dir().display().to_string());
        let user = std::env::var("USER").or_else(|_| std::env::var("USERNAME")).ok();
        Self::new(home, user)
    }

    pub fn new(home: Option<String>, user: Option<String>) -> Self {
        Self {
            // A home of "/" or "C:\" would erase every path separator.
            home: home.filter(|h| h.trim_end_matches(['/', '\\']).len() > 3),
            // Very short names would match inside ordinary words.
            user: user.filter(|u| u.chars().count() >= 3),
        }
    }

    pub fn apply(&self, text: &str) -> String {
        let mut out = text.to_string();
        if let Some(h) = &self.home {
            let h = h.trim_end_matches(['/', '\\']);
            out = out.replace(h, "~");
            if h.contains('\\') {
                out = out.replace(&h.replace('\\', "/"), "~");
            }
        }
        if let Some(u) = &self.user {
            out = replace_word(&out, u, "<user>");
        }
        hide_url_secrets(&out)
    }
}

/// Connection secrets live in the keychain, but people paste URLs with credentials in them.
fn hide_url_secrets(text: &str) -> String {
    let stop = |c: char| c.is_whitespace() || matches!(c, '"' | '\'' | '<' | '>' | ')' | ']' | '}' | ',');
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(i) = rest.find("://") {
        let (head, tail) = rest.split_at(i + 3);
        out.push_str(head);
        let end = tail.find(stop).unwrap_or(tail.len());
        let (url, after) = tail.split_at(end);
        let auth_end = url.find(['/', '?', '#']).unwrap_or(url.len());
        let url = match url[..auth_end].rfind('@') {
            Some(at) => format!("<redacted>{}", &url[at..]),
            None => url.to_string(),
        };
        out.push_str(&hide_query_secrets(&url));
        rest = after;
    }
    out.push_str(rest);
    out
}

fn hide_query_secrets(url: &str) -> String {
    const KEYS: [&str; 7] = [
        "token",
        "key",
        "apikey",
        "api_key",
        "access_token",
        "password",
        "secret",
    ];
    let Some((path, query)) = url.split_once('?') else {
        return url.to_string();
    };
    let query: Vec<String> = query
        .split('&')
        .map(|kv| match kv.split_once('=') {
            Some((k, _)) if KEYS.iter().any(|s| k.eq_ignore_ascii_case(s)) => format!("{k}=<redacted>"),
            _ => kv.to_string(),
        })
        .collect();
    format!("{path}?{}", query.join("&"))
}

/// Case-insensitive, since Windows paths often change the case.
fn replace_word(text: &str, word: &str, with: &str) -> String {
    let lower = text.to_lowercase();
    let w = word.to_lowercase();
    // Lowercasing can change byte lengths outside ASCII; then fall back to exact matches.
    let (hay, needle) = if lower.len() == text.len() && w.len() == word.len() {
        (lower.as_str(), w.as_str())
    } else {
        (text, word)
    };
    let part = |c: Option<char>| c.is_some_and(|c| c.is_alphanumeric() || matches!(c, '_' | '-' | '.'));
    let mut out = String::with_capacity(text.len());
    let mut last = 0;
    let mut from = 0;
    while let Some(i) = hay[from..].find(needle).map(|i| i + from) {
        let end = i + needle.len();
        let before = text[..i].chars().next_back();
        let after = text[end..].chars().next();
        if !part(before) && !part(after) {
            out.push_str(&text[last..i]);
            out.push_str(with);
            last = end;
        }
        from = end;
    }
    out.push_str(&text[last..]);
    out
}

pub fn os_description() -> String {
    let version = os_version();
    let os = std::env::consts::OS;
    let arch = std::env::consts::ARCH;
    match version {
        Some(v) => format!("{os} {v} ({arch})"),
        None => format!("{os} ({arch})"),
    }
}

fn os_version() -> Option<String> {
    if cfg!(target_os = "linux") {
        let text = std::fs::read_to_string("/etc/os-release").ok()?;
        text.lines()
            .find_map(|l| l.strip_prefix("PRETTY_NAME="))
            .map(|v| v.trim_matches('"').to_string())
    } else if cfg!(target_os = "macos") {
        let out = std::process::Command::new("sw_vers")
            .arg("-productVersion")
            .output()
            .ok()?;
        Some(String::from_utf8_lossy(&out.stdout).trim().to_string()).filter(|s| !s.is_empty())
    } else if cfg!(windows) {
        let mut cmd = std::process::Command::new("cmd");
        cmd.args(["/C", "ver"]);
        // The release builds have no console, so Windows would flash one up for `cmd`.
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            cmd.creation_flags(CREATE_NO_WINDOW);
        }
        let out = cmd.output().ok()?;
        Some(String::from_utf8_lossy(&out.stdout).trim().to_string()).filter(|s| !s.is_empty())
    } else {
        None
    }
}

fn log_files() -> Vec<(String, PathBuf)> {
    let Some(dir) = opennexus_core::paths::log_dir() else {
        return Vec::new();
    };
    [
        "opennexusd.log",
        "opennexusd.old.log",
        "opennexus-studio.log",
        "opennexus-studio.old.log",
    ]
    .iter()
    .map(|n| (format!("logs/{n}"), dir.join(n)))
    .filter(|(_, p)| p.is_file())
    .collect()
}

fn tail(path: &Path, max: usize) -> String {
    let Ok(bytes) = std::fs::read(path) else {
        return String::new();
    };
    let start = bytes.len().saturating_sub(max);
    let text = String::from_utf8_lossy(&bytes[start..]);
    match (start > 0, text.find('\n')) {
        (true, Some(i)) => text[i + 1..].to_string(),
        _ => text.into_owned(),
    }
}

pub fn summary(facts: &Facts, app: Option<&opennexus_core::AppConfig>, profiles: usize) -> String {
    let mut s = String::new();
    let _ = writeln!(s, "# OpenNexus problem report\n");
    let _ = writeln!(s, "- Made by: {}", facts.from);
    let _ = writeln!(s, "- Version: {}", facts.version);
    if let Some(d) = &facts.daemon_version {
        let _ = writeln!(s, "- Service version: {d}");
    }
    let _ = writeln!(s, "- OS: {}", os_description());
    let _ = writeln!(s, "- Strip: {}", device_line(facts));
    if let Some(a) = app {
        let _ = writeln!(s, "- Theme: {}", a.appearance.as_str());
        let _ = writeln!(s, "- Reduce motion: {:?}", a.reduce_motion);
        let _ = writeln!(s, "- Max fps: {}", a.max_fps);
        let _ = writeln!(s, "- Profiles: {profiles}");
        let _ = writeln!(s, "- Auto-switch rules: {}", a.auto_switch.len());
    }
    let _ = writeln!(s, "\n## Plugins\n");
    if facts.plugins.is_empty() {
        let _ = writeln!(s, "(none found)");
    }
    for p in &facts.plugins {
        let _ = writeln!(s, "- {p}");
    }
    s
}

fn device_line(facts: &Facts) -> String {
    match (&facts.device, &facts.device_error) {
        (Some(d), _) => format!("connected: {d}"),
        (None, Some(e)) => format!("not connected: {e}"),
        (None, None) => "unknown (is the OpenNexus service running?)".into(),
    }
}

fn encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len() * 3);
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            let _ = write!(out, "%{b:02X}");
        }
    }
    out
}

pub fn issue_url(facts: &Facts, log_tail: &str) -> String {
    let base = format!("{REPO}/issues/new?template={TEMPLATE}");
    let version = match &facts.daemon_version {
        Some(d) if *d != facts.version => format!("{} (service {d})", facts.version),
        _ => facts.version.clone(),
    };
    let fields = format!(
        "{base}&version={}&os={}&device={}",
        encode(&version),
        encode(&os_description()),
        encode(&device_line(facts)),
    );
    let mut lines: Vec<&str> = log_tail.lines().collect();
    let skip = lines.len().saturating_sub(LINK_LOG_LINES);
    lines.drain(..skip);
    loop {
        let url = format!("{fields}&logs={}", encode(&lines.join("\n")));
        if url.len() <= MAX_URL || lines.is_empty() {
            return url;
        }
        lines.remove(0);
    }
}

pub fn create(config: &Path, facts: &Facts, opts: Options, stamp: &str) -> Result<Report, String> {
    let dir = reports_dir().ok_or("no folder for reports (no home folder?)")?;
    create_in(
        &dir,
        config,
        facts,
        opts,
        stamp,
        &log_files(),
        &Redactor::current(),
    )
}

fn create_in(
    dir: &Path,
    config: &Path,
    facts: &Facts,
    opts: Options,
    stamp: &str,
    logs: &[(String, PathBuf)],
    redact: &Redactor,
) -> Result<Report, String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let lib = opennexus_core::Library::load(config);
    let (app, profiles) = match &lib {
        Ok(l) => (Some(&l.app), l.profiles.len()),
        Err(_) => (None, 0),
    };
    let mut entries: Vec<(String, Vec<u8>)> = Vec::new();
    let mut summary = summary(facts, app, profiles);
    if let Err(e) = &lib {
        let _ = writeln!(summary, "\nThe settings could not be read: {e}");
    }
    entries.push(("report.md".into(), redact.apply(&summary).into_bytes()));
    let mut daemon_tail = String::new();
    for (name, path) in logs {
        let text = redact.apply(&tail(path, MAX_LOG));
        if name.ends_with("/opennexusd.log") {
            daemon_tail.clone_from(&text);
        }
        entries.push((name.clone(), text.into_bytes()));
    }
    if daemon_tail.is_empty()
        && let Some((_, first)) = entries.iter().find(|(n, _)| n.starts_with("logs/"))
    {
        daemon_tail = String::from_utf8_lossy(first).into_owned();
    }
    if opts.include_profiles {
        let app_toml = config.join("opennexus.toml");
        if let Ok(t) = std::fs::read_to_string(&app_toml) {
            entries.push(("config/opennexus.toml".into(), redact.apply(&t).into_bytes()));
        }
        if let Ok(l) = &lib {
            for p in &l.profiles {
                let folder = p
                    .dir
                    .file_name()
                    .map_or_else(|| p.name.clone(), |n| n.to_string_lossy().into_owned());
                if let Ok(t) = std::fs::read_to_string(p.dir.join("profile.toml")) {
                    entries.push((
                        format!("config/profiles/{folder}/profile.toml"),
                        redact.apply(&t).into_bytes(),
                    ));
                }
            }
        }
    }
    let zip = dir.join(format!("opennexus-report-{stamp}.zip"));
    opennexus_pack::write_zip(&zip, entries.iter().map(|(n, b)| (n.as_str(), b.as_slice())))?;
    Ok(Report {
        zip,
        issue_url: issue_url(facts, &daemon_tail),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redaction_removes_credentials_in_urls() {
        let r = Redactor::new(None, None);
        assert_eq!(
            r.apply(r#"url = "mqtts://strip:hunter2@broker.lan:8883""#),
            r#"url = "mqtts://<redacted>@broker.lan:8883""#
        );
        assert_eq!(
            r.apply("GET https://api.x.io/v1?city=Milan&apikey=abc123&units=metric failed"),
            "GET https://api.x.io/v1?city=Milan&apikey=<redacted>&units=metric failed"
        );
        assert_eq!(
            r.apply("ws://localhost:4455 refused"),
            "ws://localhost:4455 refused"
        );
        assert_eq!(r.apply("no urls here"), "no urls here");
    }

    #[test]
    fn redaction_removes_home_and_account_name() {
        let r = Redactor::new(Some("/Users/sam".into()), Some("sam".into()));
        assert_eq!(
            r.apply("config: /Users/sam/Library/Application Support/OpenNexus"),
            "config: ~/Library/Application Support/OpenNexus"
        );
        assert_eq!(r.apply("user SAM logged in"), "user <user> logged in");
        assert_eq!(
            r.apply("samsung sample sam-2 sam.txt"),
            "samsung sample sam-2 sam.txt"
        );
        let w = Redactor::new(Some(r"C:\Users\Sam".into()), Some("Sam".into()));
        assert_eq!(
            w.apply(r"C:\Users\Sam\AppData and C:/Users/Sam/x"),
            r"~\AppData and ~/x"
        );
        let t = Redactor::new(Some("/".into()), Some("al".into()));
        assert_eq!(t.apply("/usr al"), "/usr al");
    }

    #[test]
    fn the_issue_form_has_the_fields_the_link_fills() {
        let form = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../.github/ISSUE_TEMPLATE")
            .join(TEMPLATE);
        let form = std::fs::read_to_string(form).unwrap();
        for id in ["version", "os", "device", "logs"] {
            assert!(form.lines().any(|l| l.trim() == format!("id: {id}")), "{id}");
        }
    }

    #[test]
    fn issue_link_is_filled_and_fits() {
        let facts = Facts {
            from: "studio".into(),
            version: "1.0.0".into(),
            daemon_version: Some("1.0.0".into()),
            device: Some("iCUE Nexus fw 1.2".into()),
            ..Default::default()
        };
        let log: String = (0..400)
            .map(|i| format!("[INFO] line {i} {}\n", "x".repeat(60)))
            .collect();
        let url = issue_url(&facts, &log);
        assert!(url.starts_with(&format!("{REPO}/issues/new?template=bug_report.yml")));
        assert!(url.contains("&version=1.0.0&"), "{url}");
        assert!(url.contains("&device=connected%3A%20iCUE%20Nexus%20fw%201.2"));
        assert!(url.len() <= MAX_URL);
        assert!(url.contains("line%20399"), "the newest lines are kept");
        assert!(!url.contains("line%20349%20"), "only the last 50 lines at most");
        assert_eq!(encode("a b&c/é"), "a%20b%26c%2F%C3%A9");
    }

    #[test]
    fn report_zip_has_logs_and_summary_and_profiles_only_when_asked() {
        let root = std::env::temp_dir().join(format!("opennexus-report-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let (config, out, logs) = (root.join("config"), root.join("out"), root.join("logs"));
        opennexus_core::config::ensure_seeded(&config).unwrap();
        std::fs::create_dir_all(&logs).unwrap();
        let log = logs.join("opennexusd.log");
        std::fs::write(
            &log,
            "[INFO] config: /home/sam/.config/opennexus\n[WARN] device lost\n",
        )
        .unwrap();
        let logs = vec![("logs/opennexusd.log".to_string(), log)];
        let redact = Redactor::new(Some("/home/sam".into()), Some("sam".into()));
        let facts = Facts {
            from: "daemon (tray)".into(),
            version: "1.0.0".into(),
            device_error: Some("no device".into()),
            plugins: vec!["clock 0.1.0 (built-in, widget)".into()],
            ..Default::default()
        };
        let unpack = |opts, tag: &str| {
            let r = create_in(&out, &config, &facts, opts, tag, &logs, &redact).unwrap();
            let dest = root.join(format!("unpacked-{tag}"));
            opennexus_pack::extract(&r.zip, &dest).unwrap();
            (r, dest)
        };
        let (r, d) = unpack(Options::default(), "plain");
        let log = std::fs::read_to_string(d.join("logs/opennexusd.log")).unwrap();
        assert_eq!(log, "[INFO] config: ~/.config/opennexus\n[WARN] device lost\n");
        let md = std::fs::read_to_string(d.join("report.md")).unwrap();
        assert!(
            md.contains("not connected: no device") && md.contains("clock 0.1.0"),
            "{md}"
        );
        assert!(!d.join("config").exists(), "no profiles unless asked");
        assert!(r.issue_url.contains("device%20lost"));
        assert!(!r.issue_url.contains("sam"), "redacted in the link too");
        let (_, d) = unpack(
            Options {
                include_profiles: true,
            },
            "full",
        );
        assert!(d.join("config/opennexus.toml").is_file());
        assert!(d.join("config/profiles/Default/profile.toml").is_file());
        std::fs::remove_dir_all(root).ok();
    }
}
