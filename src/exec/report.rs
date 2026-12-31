//! 끝난 실행의 결과를 온톨로지의 제안 기록에 보낸다. 계약은 `docs/design/v0.1-executor.md`의 「실행 결과 보내기」 절.
//! 원본은 실행 저장소이고 여기서는 읽기만 한다. 어디까지 보냈는지는 옆의 `<DB 경로>.sent`에 적는다.
//! 리뷰 철회가 대조할 게시기의 기록도 이 클라이언트로 읽는다.

use std::collections::BTreeSet;
use std::fs::OpenOptions;
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;
use std::time::Duration;

use rusqlite::{Connection, params};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::json;
use ureq::AsSendBody;
use ureq::http::Request;

use super::cli::log;
use super::http::{Failure, USER_AGENT, agent, encode};
use super::store::{self, Finished, Row, StoreError};
use crate::approval;
use crate::config::OntologyConfig;
use crate::reqauth;
use crate::token::Token;

const CALLER: &str = "guard";
const CONNECT_TIMEOUT: Duration = Duration::from_secs(2);
/// 온톨로지가 한 요청에 쓰는 시간(5초)보다 길다.
const TOTAL_TIMEOUT: Duration = Duration::from_secs(6);
const MAX_ANSWER_BYTES: u64 = 65_536;
/// 온톨로지가 멈췄을 때 밀린 건마다 시간 제한을 기다리지 않는다.
const MAX_FAILURES: usize = 3;

/// 같은 내용을 다시 보내도 답이 같은 거부. 원본은 ontology `api/openapi.yaml`.
/// 상태만 보면 이 API가 없는 온톨로지나 프록시의 404로 결과를 잃는다.
const REFUSALS: [(u16, &str); 6] = [
    (400, "bad_request"),
    (404, "unknown_proposal"),
    (409, "action_changed"),
    (409, "execution_conflict"),
    (409, "proposal_closed"),
    (413, "too_large"),
];

pub(super) struct Ontology {
    base_url: String,
    key: [u8; 32],
    agent: ureq::Agent,
}

#[derive(Debug, PartialEq, Eq)]
enum Answer {
    Recorded,
    Refused(&'static str),
}

impl Answer {
    fn code(&self) -> &'static str {
        match self {
            Self::Recorded => "recorded",
            Self::Refused(code) => code,
        }
    }
}

#[derive(Deserialize)]
struct Recorded {
    status: String,
}

#[derive(Deserialize)]
struct Problem {
    code: String,
}

/// 오류 응답의 코드.
fn code(body: &[u8]) -> Option<String> {
    let problem = serde_json::from_slice::<Problem>(body).ok()?;
    Some(problem.code)
}

impl Ontology {
    /// `base_url`은 설정을 읽을 때 `is_base_url`로 확인한 값이다.
    pub(super) fn new(base_url: &str, key: [u8; 32]) -> Ontology {
        Ontology {
            base_url: base_url.to_owned(),
            key,
            agent: agent(CONNECT_TIMEOUT, TOTAL_TIMEOUT),
        }
    }

    /// 키 파일을 읽어 만든다.
    pub(super) fn open(cfg: &OntologyConfig) -> Result<Ontology, &'static str> {
        let key = Token::read(&cfg.key_file)?.key();
        Ok(Ontology::new(
            &cfg.base_url,
            key.ok_or("키 형식이 아닙니다")?,
        ))
    }

    /// 서명한 요청 하나. `signed`는 `body`의 바이트다.
    fn call(
        &self,
        method: &str,
        uri: &str,
        signed: &[u8],
        body: impl AsSendBody,
        now: i64,
    ) -> Result<(u16, Result<Vec<u8>, ureq::Error>), Failure> {
        let mut request = Request::builder()
            .method(method)
            .uri(format!("{}{uri}", self.base_url))
            .header("Content-Type", "application/json")
            .header("Accept-Encoding", "identity")
            .header("User-Agent", USER_AGENT);
        for (name, value) in reqauth::headers(&self.key, CALLER, now, method, uri, signed) {
            request = request.header(name, value);
        }
        let request = request.body(body).map_err(|_| Failure::Transport)?;
        let mut response = self.agent.run(request)?;
        let status = response.status().as_u16();
        let answer = response
            .body_mut()
            .with_config()
            .limit(MAX_ANSWER_BYTES)
            .read_to_vec();
        Ok((status, answer))
    }

    /// 게시기가 남긴 리뷰의 기록. 기록이 없다고 온톨로지가 답했으면 None.
    /// `review_id`는 숫자뿐이라 주소에 그대로 넣는다.
    pub(super) fn review<T: DeserializeOwned>(
        &self,
        review_id: &str,
        now: i64,
    ) -> Result<Option<T>, Failure> {
        let uri = format!("/v1/reviews/{review_id}");
        let (status, answer) = self.call("GET", &uri, b"", (), now)?;
        let answer = answer?;
        match status {
            200 => serde_json::from_slice(&answer).map_err(|_| Failure::Malformed),
            // 상태만 보면 이 API가 없는 온톨로지나 프록시의 404를 기록이 없다는 답으로 읽는다
            404 if code(&answer).as_deref() == Some("unknown_review") => Ok(None),
            _ => Err(Failure::Status(status)),
        }
    }

    /// 결과 하나를 한 번 보낸다. Err이면 다시 보내야 한다.
    fn record(&self, proposal_id: &str, body: &str, now: i64) -> Result<Answer, String> {
        let uri = format!("/v1/proposals/{}/executions", encode(proposal_id));
        let (status, answer) = self.call("POST", &uri, body.as_bytes(), body, now)?;
        if status == 200 {
            let answer = answer.map_err(Failure::from)?;
            return match serde_json::from_slice::<Recorded>(&answer) {
                Ok(recorded) if !recorded.status.is_empty() => Ok(Answer::Recorded),
                _ => Err(Failure::Malformed.into()),
            };
        }
        // 본문을 읽지 못한 오류 응답은 상태만으로 다시 보낼 것으로 본다
        let code = answer.ok().and_then(|body| code(&body));
        REFUSALS
            .iter()
            .find(|(s, c)| *s == status && code.as_deref() == Some(c))
            .map(|(_, c)| Answer::Refused(c))
            .ok_or_else(|| Failure::Status(status).into())
    }
}

/// 이미 보낸 `nonce`. 잃으면 모두 다시 보내고 온톨로지가 하나로 기록한다.
struct Sent(Connection);

impl Sent {
    fn open(db: &Path) -> Result<Sent, StoreError> {
        let mut path = db.as_os_str().to_owned();
        path.push(".sent");
        OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .mode(0o600)
            .open(&path)?;
        let conn = store::connect(Path::new(&path))?;
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS sent (\
             nonce TEXT PRIMARY KEY, answer TEXT NOT NULL, sent_at INTEGER NOT NULL) STRICT",
        )?;
        Ok(Sent(conn))
    }

    fn nonces(&self) -> Result<BTreeSet<String>, StoreError> {
        let mut stmt = self.0.prepare("SELECT nonce FROM sent")?;
        let nonces = stmt.query_map([], |r| r.get(0))?;
        Ok(nonces.collect::<Result<_, _>>()?)
    }

    fn add(&self, nonce: &str, answer: &Answer, now: i64) -> Result<(), StoreError> {
        self.0.execute(
            "INSERT OR IGNORE INTO sent (nonce, answer, sent_at) VALUES (?1, ?2, ?3)",
            params![nonce, answer.code(), now],
        )?;
        Ok(())
    }
}

/// 보낼 본문. `started_at`은 공통 기록의 `start`와 같은 때다.
fn body(row: &Row, envelope: &[u8]) -> Result<String, &'static str> {
    // 키를 폐기한 뒤에도 보낸다. 봉투는 선점하기 전에 검증했다
    let key_id = approval::key_id(envelope).ok_or("envelope_unreadable")?;
    let finished_at = row.finished_at.ok_or("finished_at_missing")?;
    let mut body = json!({
        "nonce": row.nonce,
        "key_id": key_id,
        "executor_version": env!("CARGO_PKG_VERSION"),
        "started_at": row.claimed_at,
        // 시계가 뒤로 가도 끝이 시작보다 이르지 않게 한다
        "finished_at": finished_at.max(row.claimed_at),
        "result": row.state.as_str(),
        "reason": row.reason,
    });
    if !row.external_ref.is_empty() {
        body["external_ref"] = row.external_ref.clone().into();
    }
    Ok(body.to_string())
}

#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Outcome {
    /// 온톨로지가 받지 않아 다시 보내지 않는 건.
    pub refused: usize,
    /// 보내지 못해 남은 건.
    pub left: usize,
}

/// 끝난 실행 가운데 아직 보내지 않았고 `wanted`가 고른 것을 보낸다. Err이면 하나도 보내지 않았다.
/// 비밀값이 든 결과는 보내지 않고 남긴다.
pub(super) fn send(
    ontology: &Ontology,
    db: &Path,
    wanted: impl Fn(&str) -> bool,
    leaked: impl Fn(&[u8]) -> bool,
    now: impl Fn() -> i64,
) -> Result<Outcome, StoreError> {
    let db = store::canonical(db)?;
    let finished = Finished::open(&db)?;
    let sent = Sent::open(&db)?;
    let done = sent.nonces()?;
    let mut rows = finished.rows()?;
    rows.retain(|row| wanted(&row.nonce) && !done.contains(&row.nonce));

    let mut outcome = Outcome::default();
    let mut failures = 0;
    for (i, row) in rows.iter().enumerate() {
        if failures == MAX_FAILURES {
            let rest = rows.len() - i;
            log(&format!(
                "온톨로지에 보내지 않은 결과가 더 있습니다({rest}건)"
            ));
            outcome.left += rest;
            break;
        }
        let unsent = |why: &str| {
            log(&format!("nonce={} ontology=unsent reason={why}", row.nonce));
        };
        let body = match finished
            .envelope(&row.nonce)
            .map_err(|_| "store")
            .and_then(|envelope| body(row, &envelope))
        {
            Ok(body) if leaked(body.as_bytes()) => Err("secret"),
            other => other,
        };
        let body = match body {
            Ok(body) => body,
            Err(why) => {
                unsent(why);
                outcome.left += 1;
                continue;
            }
        };
        let answer = ontology.record(&row.proposal_id, &body, now());
        let added = answer.and_then(|answer| {
            // 적지 못하면 다음에 같은 결과를 다시 보낸다
            sent.add(&row.nonce, &answer, now())
                .map(|()| answer)
                .map_err(|e| e.to_string())
        });
        match added {
            Ok(Answer::Recorded) => {
                failures = 0;
                log(&format!("nonce={} ontology=recorded", row.nonce));
            }
            Ok(Answer::Refused(code)) => {
                failures = 0;
                outcome.refused += 1;
                log(&format!(
                    "nonce={} ontology=refused reason={code}",
                    row.nonce
                ));
            }
            Err(why) => {
                failures += 1;
                outcome.left += 1;
                unsent(&why);
            }
        }
    }
    Ok(outcome)
}
