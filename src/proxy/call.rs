//! 도구 호출 하나. 도구 찾기, 인자 검사, 토큰 읽기, 호출 수 확인, 상류 호출, 유출 검사, 자르기, 기록.

use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant, SystemTime};

use serde::Deserialize;
use serde_json::{Map, Value};

use super::allow;
use super::config::{Config, Tool, Upstream};
use super::http::{Failure, Reply};
use super::limit::RateLimit;
use super::log;
use super::record::{self, ResultStatus};
use super::returned::Returned;
use super::slack;
use crate::token::Token;

const MAX_UPSTREAM_BYTES: u64 = 1_048_576;
const USER_AGENT: &str = concat!("bot-guard/", env!("CARGO_PKG_VERSION"));

pub(super) struct Timeouts {
    pub connect: Duration,
    pub total: Duration,
}

pub(super) struct Proxy {
    config: Config,
    agent: ureq::Agent,
    limit: Mutex<RateLimit>,
    /// 도구 호출 하나가 상류를 기다리는 시간. 여러 번 물어도 합이 이 안이다.
    total: Duration,
    /// 돌려준 객체의 목록. 내보낸 뒤에는 `Closed`이고 본문을 더 돌려주지 않는다.
    returned: Mutex<List>,
}

enum List {
    Off,
    Open(Returned),
    Closed,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    tool: String,
    args: Map<String, Value>,
}

/// 로그 한 줄에 들어갈 값. 호출자가 보낸 문자열은 담지 않는다.
struct Record<'a> {
    tool: &'a str,
    status: Option<u16>,
    upstream_bytes: Option<usize>,
    token: Option<Token>,
}

/// 유출 검사를 거친 상류 본문과 호출자에게 줄 앞부분의 길이.
struct Fetched {
    text: String,
    keep: usize,
    /// 허용 표의 행.
    template: &'static str,
}

impl Fetched {
    fn reply(&self) -> Reply {
        let mut body = serde_json::json!({ "ok": true, "body": &self.text[..self.keep] });
        if self.keep < self.text.len() {
            body["truncated"] = serde_json::json!({ "total_bytes": self.text.len() });
        }
        Reply {
            http: 200,
            body: body.to_string().into_bytes(),
        }
    }

    fn status(&self) -> ResultStatus {
        match self.text.trim() {
            "" | "[]" => ResultStatus::Empty,
            _ => ResultStatus::Ok,
        }
    }
}

impl Proxy {
    /// `list`이면 돌려준 객체를 모은다.
    pub(super) fn new(config: Config, timeouts: Timeouts, list: bool) -> Proxy {
        // 리다이렉트를 따라가거나 환경 변수의 프록시를 쓰면 토큰이 다른 곳으로 나간다
        let agent = ureq::Agent::config_builder()
            .max_redirects(0)
            .http_status_as_error(false)
            .proxy(None)
            .max_idle_connections(0)
            .timeout_connect(Some(timeouts.connect))
            .build()
            .new_agent();
        let limit = Mutex::new(RateLimit::new(config.limits.calls_per_minute));
        Proxy {
            config,
            agent,
            limit,
            total: timeouts.total,
            returned: Mutex::new(if list {
                List::Open(Returned::default())
            } else {
                List::Off
            }),
        }
    }

    /// 목록을 닫고 꺼낸다. 모으지 않았으면 None.
    pub(super) fn close_list(&self) -> Option<Value> {
        let mut list = self.returned.lock().unwrap_or_else(PoisonError::into_inner);
        match &*list {
            List::Open(returned) => {
                let value = returned.to_json();
                *list = List::Closed;
                Some(value)
            }
            List::Off | List::Closed => None,
        }
    }

    /// 호출을 목록에 적는다. 목록이 닫혀 적을 수 없으면 false이고, 그때는 본문을 돌려주면 안 된다.
    fn note(&self, tool: &str, body: Option<&Fetched>) -> bool {
        let mut list = self.returned.lock().unwrap_or_else(PoisonError::into_inner);
        match (&mut *list, body) {
            (List::Off, _) | (List::Closed, None) => true,
            (List::Closed, Some(_)) => false,
            (List::Open(returned), None) => {
                returned.failed();
                true
            }
            (List::Open(returned), Some(body)) => {
                let cut = body.keep < body.text.len();
                returned.answered(tool, body.template, &body.text, cut);
                true
            }
        }
    }

    /// 도구의 이름, 설명, 인자 스키마. 상류와 토큰 파일의 자리는 넣지 않는다.
    pub(super) fn tools(&self) -> Reply {
        let tools: Vec<Value> = self
            .config
            .tools()
            .map(|(name, tool)| {
                serde_json::json!({
                    "name": name,
                    "description": tool.description,
                    "input_schema": tool.input_schema(),
                })
            })
            .collect();
        Reply {
            http: 200,
            body: serde_json::json!({ "ok": true, "tools": tools })
                .to_string()
                .into_bytes(),
        }
    }

    pub(super) fn call(&self, request: &[u8]) -> Reply {
        let start = SystemTime::now();
        let started = Instant::now();
        let mut record = Record {
            tool: "-",
            status: None,
            upstream_bytes: None,
            token: None,
        };
        let mut outcome = self.perform(request, &mut record);
        let mut reply = match &outcome {
            Ok(fetched) => fetched.reply(),
            Err(failure) => failure.reply(),
        };
        // 성공과 오류가 모두 지나는 한 곳에서, 보낼 바이트를 다 만든 뒤에 본다
        if record.token.is_some_and(|t| t.appears_in(&reply.body)) {
            reply = Failure::ResponseWithheld.reply();
            outcome = Err(Failure::ResponseWithheld);
        }
        if !self.note(record.tool, outcome.as_ref().ok()) {
            reply = Failure::Busy.reply();
            outcome = Err(Failure::Busy);
        }
        let (result, result_status) = match &outcome {
            Ok(fetched) => ("ok", fetched.status()),
            Err(failure) => (failure.code(), ResultStatus::Error),
        };
        let took = started.elapsed();
        let status = record.status.map_or("-".to_owned(), |s| s.to_string());
        let upstream_bytes = record
            .upstream_bytes
            .map_or("-".to_owned(), |n| n.to_string());
        log(&format!(
            "call tool={} result={result} status={status} bytes={} ms={} upstream_bytes={upstream_bytes} span={}",
            record.tool,
            reply.body.len(),
            took.as_millis(),
            record::span(record.tool, start, took, result_status)
        ));
        reply
    }

    fn perform<'a>(&'a self, request: &[u8], record: &mut Record<'a>) -> Result<Fetched, Failure> {
        // serde는 배열도 구조체로 해석하므로 객체인지 먼저 본다
        if !request.trim_ascii_start().starts_with(b"{") {
            return Err(Failure::BadRequest);
        }
        let request: Request = serde_json::from_slice(request).map_err(|_| Failure::BadRequest)?;
        let (name, tool) = self
            .config
            .tool(&request.tool)
            .ok_or(Failure::UnknownTool)?;
        record.tool = name;
        let path = tool.path(&request.args).ok_or(Failure::BadArgs)?;
        let posted = if tool.endpoint.post {
            Some(tool.body(&request.args).ok_or(Failure::BadArgs)?)
        } else {
            None
        };
        let upstream = self.config.upstream(tool);
        let token = Token::read(&upstream.token_file).map_err(|_| Failure::TokenUnavailable)?;
        let token = record.token.insert(token);
        let deadline = Instant::now() + self.total;
        let mut fetch = |path: &str, posted: Option<String>| {
            // 상류를 기다리는 동안 잠금을 쥐지 않게 이 문장에서 놓는다
            self.limit
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .take(Instant::now())
                .map_err(Failure::RateLimited)?;
            let body = self.send(tool, path, posted, token, deadline, &mut record.status)?;
            *record.upstream_bytes.get_or_insert(0) += body.len();
            let text = String::from_utf8(body).map_err(|_| Failure::UpstreamNotText)?;
            // 자른 뒤에만 찾으면 잘린 자리에 걸친 토큰의 앞부분이 나간다
            if token.appears_in(text.as_bytes()) {
                return Err(Failure::ResponseWithheld);
            }
            Ok(text)
        };
        let text = match &tool.thread {
            Some(thread) => {
                let text = thread.read(|path| fetch(path, None))?;
                // 앞부분만 주면 답글이 더 없는 것으로 읽힌다
                if text.len() > self.config.limits.body_bytes {
                    return Err(Failure::UpstreamTooLarge);
                }
                text
            }
            None => fetch(&path, posted)?,
        };
        let keep = text.floor_char_boundary(self.config.limits.body_bytes);
        Ok(Fetched {
            text,
            keep,
            template: tool.endpoint.template,
        })
    }

    /// 상류로 나가는 유일한 요청. 에이전트가 보낸 헤더는 넘기지 않는다.
    fn send(
        &self,
        tool: &Tool,
        path: &str,
        posted: Option<String>,
        token: &Token,
        deadline: Instant,
        status: &mut Option<u16>,
    ) -> Result<Vec<u8>, Failure> {
        let upstream = self.config.upstream(tool);
        // ureq의 오류 문자열에는 주소가 들어 있어 종류만 옮긴다
        let failure = |error: ureq::Error| match error {
            ureq::Error::Timeout(_) => Failure::UpstreamTimeout,
            ureq::Error::BodyExceedsLimit(_) => Failure::UpstreamTooLarge,
            _ => Failure::UpstreamUnreachable,
        };
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(Failure::UpstreamTimeout);
        }
        let url = format!("{}{path}", upstream.base_url);
        let response = match posted {
            None => with_headers(self.agent.get(url), upstream, token)
                .config()
                .timeout_global(Some(left))
                .build()
                .call(),
            Some(body) => with_headers(self.agent.post(url), upstream, token)
                .header("Content-Type", "application/json")
                .config()
                .timeout_global(Some(left))
                .build()
                .send(body),
        };
        let mut response = response.map_err(failure)?;
        let code = response.status().as_u16();
        *status = Some(code);
        if (300..400).contains(&code) {
            return Err(Failure::UpstreamRedirect(code));
        }
        if code == 429 && tool.thread.is_some() {
            let header = response.headers().get("retry-after");
            return Err(slack::retry_after(header.and_then(|v| v.to_str().ok())));
        }
        if code != 200 {
            return Err(Failure::UpstreamStatus(code));
        }
        if tool.endpoint.raw_only {
            let media = response
                .headers()
                .get("content-type")
                .and_then(|value| value.to_str().ok())
                .and_then(|value| value.split(';').next())
                .map(str::trim);
            if media != Some(allow::RAW) {
                return Err(Failure::UpstreamNotFile);
            }
        }
        // 압축된 본문은 유출 검사를 거칠 수 없다
        if response.headers().contains_key("content-encoding") {
            return Err(Failure::UpstreamNotText);
        }
        response
            .body_mut()
            .with_config()
            .limit(MAX_UPSTREAM_BYTES)
            .read_to_vec()
            .map_err(failure)
    }
}

fn with_headers<B>(
    request: ureq::RequestBuilder<B>,
    upstream: &Upstream,
    token: &Token,
) -> ureq::RequestBuilder<B> {
    request
        .header("Authorization", token.bearer())
        .header("Accept", &upstream.accept)
        .header("Accept-Encoding", "identity")
        .header("User-Agent", USER_AGENT)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::proxy::test_dir;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn timeout_is_reported() {
        let dir = test_dir("timeout");
        let token = dir.join("token");
        std::fs::write(&token, "ghs_FAKEFAKEFAKEFAKE").unwrap();
        std::fs::set_permissions(&token, std::fs::Permissions::from_mode(0o400)).unwrap();
        // 헤더 전에 멈춘 상류와 본문 중간에 멈춘 상류
        for sent in ["", "HTTP/1.1 200 OK\r\nContent-Length: 10\r\n\r\nab"] {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let port = listener.local_addr().unwrap().port();
            std::thread::spawn(move || {
                let (mut stream, _) = listener.accept().unwrap();
                let mut head = [0u8; 4096];
                assert!(stream.read(&mut head).unwrap() > 0);
                stream.write_all(sent.as_bytes()).unwrap();
                std::thread::sleep(Duration::from_secs(5));
            });
            let config = format!(
                "version = 1\n[limits]\nbody_bytes = 1024\ncalls_per_minute = 1\n\
                 [upstreams.a]\nbase_url = \"http://127.0.0.1:{port}\"\n\
                 token_file = \"{}\"\naccept = \"a/b\"\n\
                 [[tools]]\nname = \"t\"\ndescription = \"d\"\nupstream = \"a\"\npath = \"/v1/queries/x\"\nargs = {{}}\n",
                token.display()
            );
            let proxy = Proxy::new(
                Config::parse(config.as_bytes()).unwrap(),
                Timeouts {
                    connect: Duration::from_millis(500),
                    total: Duration::from_millis(500),
                },
                false,
            );
            let started = Instant::now();
            let reply = proxy.call(br#"{"tool":"t","args":{}}"#);
            assert_eq!(reply.http, 504, "{sent:?}");
            assert_eq!(
                reply.body,
                br#"{"error":{"code":"upstream_timeout"},"ok":false}"#
            );
            assert!(started.elapsed() < Duration::from_secs(3));
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// 여러 번 묻는 도구도 호출 하나의 시간 안에 끝난다.
    #[test]
    fn slow_pages_share_one_deadline() {
        let dir = test_dir("deadline");
        let token = dir.join("token");
        std::fs::write(&token, "xoxb-FAKEFAKEFAKEFAKE").unwrap();
        std::fs::set_permissions(&token, std::fs::Permissions::from_mode(0o400)).unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for (i, stream) in listener.incoming().enumerate() {
                let mut stream = stream.unwrap();
                let mut head = [0u8; 4096];
                let _ = stream.read(&mut head);
                std::thread::sleep(Duration::from_millis(if i == 0 { 700 } else { 5_000 }));
                let body = if i == 0 {
                    r#"{"ok":true,"channel":{"id":"C0EXAMPLE","is_im":false,"is_mpim":false,"is_ext_shared":false}}"#
                } else {
                    r#"{"ok":true,"messages":[],"response_metadata":{"next_cursor":"a"}}"#
                };
                let _ = write!(
                    stream,
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
            }
        });
        let config = format!(
            "version = 1\n[limits]\nbody_bytes = 1024\ncalls_per_minute = 6\n\
             [upstreams.a]\nbase_url = \"http://127.0.0.1:{port}\"\n\
             token_file = \"{}\"\naccept = \"a/b\"\n\
             [[tools]]\nname = \"t\"\ndescription = \"d\"\nupstream = \"a\"\n\
             path = \"/api/conversations.replies?channel=C0EXAMPLE&ts=1700000000.000100&oldest=1700000000.000100\"\nargs = {{}}\n",
            token.display()
        );
        let proxy = Proxy::new(
            Config::parse(config.as_bytes()).unwrap(),
            Timeouts {
                connect: Duration::from_millis(500),
                total: Duration::from_millis(1_000),
            },
            false,
        );
        let started = Instant::now();
        // 요청마다 시간을 새로 주면 1.7초에 끝난다
        assert_eq!(
            proxy.call(br#"{"tool":"t","args":{}}"#).body,
            br#"{"error":{"code":"upstream_timeout"},"ok":false}"#
        );
        assert!(started.elapsed() < Duration::from_millis(1500));
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// 목록을 내보낼 때 상류를 기다리던 호출은 본문을 받지 못한다. 받으면 목록에 없는 객체가 나간다.
    #[test]
    fn closed_list_stops_bodies() {
        let dir = test_dir("closed");
        let token = dir.join("token");
        std::fs::write(&token, "ghs_FAKEFAKEFAKEFAKE").unwrap();
        std::fs::set_permissions(&token, std::fs::Permissions::from_mode(0o400)).unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let config = format!(
            "version = 1\n[limits]\nbody_bytes = 1024\ncalls_per_minute = 6\n\
             [upstreams.a]\nbase_url = \"http://127.0.0.1:{}\"\n\
             token_file = \"{}\"\naccept = \"a/b\"\n\
             [[tools]]\nname = \"t\"\ndescription = \"d\"\nupstream = \"a\"\npath = \"/v1/queries/x\"\nargs = {{}}\n",
            listener.local_addr().unwrap().port(),
            token.display()
        );
        let timeouts = Timeouts {
            connect: Duration::from_secs(5),
            total: Duration::from_secs(5),
        };
        let proxy = Proxy::new(Config::parse(config.as_bytes()).unwrap(), timeouts, true);
        let call = || proxy.call(br#"{"tool":"t","args":{}}"#);
        let answer = |mut stream: std::net::TcpStream| {
            let body = r#"{"objects":[{"type":"Doc","id":"doc:1"}],"next":""}"#;
            write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{body}",
                body.len()
            )
            .unwrap();
        };
        let accept = || {
            let (mut stream, _) = listener.accept().unwrap();
            assert!(stream.read(&mut [0u8; 4096]).unwrap() > 0);
            stream
        };
        std::thread::scope(|scope| {
            let first = scope.spawn(call);
            answer(accept());
            assert_eq!(first.join().unwrap().http, 200);

            let waiting = scope.spawn(call);
            let stream = accept();
            assert_eq!(
                proxy.close_list(),
                Some(
                    serde_json::json!({"v": 1, "calls": 1, "complete": true, "missing": [],
                    "objects": [{"id": "doc:1", "tool": "t"}]})
                )
            );
            answer(stream);
            let reply = waiting.join().unwrap();
            assert_eq!(reply.http, 503);
            assert_eq!(reply.body, br#"{"error":{"code":"busy"},"ok":false}"#);
        });
        assert_eq!(proxy.close_list(), None);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
