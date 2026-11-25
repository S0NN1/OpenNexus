use std::time::Duration;

use ureq::Agent;
use ureq::tls::TlsConfig;

pub const MAX_BODY: usize = 1 << 20;
pub const TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HttpRequest {
    pub method: String,
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

/// Any status, 4xx and 5xx included: those are answers, not an `Err`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HttpResponse {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl HttpResponse {
    pub fn ok(&self) -> bool {
        (200..300).contains(&self.status)
    }

    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }
}

#[derive(Debug)]
pub(crate) struct Client {
    safe: Agent,
    any: Agent,
}

fn agent(insecure: bool) -> Agent {
    Agent::config_builder()
        .http_status_as_error(false)
        .timeout_global(Some(TIMEOUT))
        .user_agent(concat!("OpenNexus/", env!("CARGO_PKG_VERSION")))
        .tls_config(TlsConfig::builder().disable_verification(insecure).build())
        .build()
        .into()
}

impl Client {
    pub fn new() -> Self {
        Self {
            safe: agent(false),
            any: agent(true),
        }
    }

    pub fn send(&self, req: &HttpRequest, insecure: bool) -> Result<HttpResponse, String> {
        let agent = if insecure { &self.any } else { &self.safe };
        let mut b = ureq::http::Request::builder()
            .method(req.method.as_str())
            .uri(req.url.as_str());
        for (k, v) in &req.headers {
            b = b.header(k.as_str(), v.as_str());
        }
        let resp = if req.body.is_empty() {
            agent.run(b.body(()).map_err(|e| e.to_string())?)
        } else {
            agent.run(b.body(req.body.clone()).map_err(|e| e.to_string())?)
        }
        .map_err(describe)?;
        let status = resp.status().as_u16();
        let headers = resp
            .headers()
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_str().unwrap_or("").to_string()))
            .collect();
        let body = resp
            .into_body()
            .with_config()
            .limit(MAX_BODY as u64)
            .read_to_vec()
            .map_err(|e| match e {
                ureq::Error::BodyExceedsLimit(_) => "the response is larger than 1 MB".to_string(),
                e => describe(e),
            })?;
        Ok(HttpResponse {
            status,
            headers,
            body,
        })
    }
}

fn describe(e: ureq::Error) -> String {
    match e {
        ureq::Error::Timeout(_) => "no answer within 10 seconds".into(),
        ureq::Error::HostNotFound => "host not found".into(),
        ureq::Error::ConnectionFailed => "could not connect".into(),
        ureq::Error::Io(e) => crate::ws::describe_io(&e),
        e => e.to_string(),
    }
}

pub fn join(base: &str, path: &str) -> String {
    let path = path.trim();
    if path.is_empty() {
        return base.to_string();
    }
    format!("{}/{}", base.trim_end_matches('/'), path.trim_start_matches('/'))
}

pub fn basic(user: &str, password: &str) -> String {
    use base64::Engine;
    format!(
        "Basic {}",
        base64::engine::general_purpose::STANDARD.encode(format!("{user}:{password}"))
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn joins() {
        assert_eq!(join("https://h/api/", "/x?y=1"), "https://h/api/x?y=1");
        assert_eq!(join("https://h", "x"), "https://h/x");
        assert_eq!(join("https://h/", ""), "https://h/");
        assert_eq!(basic("a", "b"), "Basic YTpi");
    }
}
