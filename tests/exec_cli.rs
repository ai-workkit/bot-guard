//! `bot-guard exec` 바이너리 테스트. GitHub와 Alertmanager는 127.0.0.1의 mock 서버다.

mod common;
mod exec_support;

use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use bot_guard::actions::ActionTypes;
use bot_guard::exec::create_store;
use exec_support::{declared, nonce, sealed};
use jiff::Timestamp;
use serde_json::{Value, json};
use wiremock::matchers::{any, path, path_regex};
use wiremock::{Mock, MockServer, Request, ResponseTemplate};

const BIN: &str = env!("CARGO_BIN_EXE_bot-guard");
const TOKEN: &str = "ghs_FAKETOKENFAKETOKEN123";
const NEW_TOKEN: &str = "ghs_ROTATEDROTATED456";
const ALERT_TOKEN: &str = "am_FAKEALERTTOKEN789";
const NEW_ALERT_TOKEN: &str = "am_ROTATEDALERT012";
const REPO: &str = "example-org/example-repo";
/// 허용한 저장소가 둘인 시험에서만 쓴다.
const SECOND_REPO: &str = "example-org/second";
const BODY: &str = "p95가 두 배로 늘었습니다.";

type Hook = Box<dyn Fn() + Send>;

/// 이슈를 만들고 목록으로 돌려주는 가짜 GitHub.
struct GitHub {
    /// 만들기와 목록의 상태 코드.
    post: u16,
    list: u16,
    issues: Vec<Value>,
    /// 만들기 요청을 받으면 부른다.
    on_post: Option<Hook>,
    authorized: usize,
}

fn answer(github: &Mutex<GitHub>, request: &Request) -> ResponseTemplate {
    let mut github = github.lock().unwrap();
    let allowed = [REPO, SECOND_REPO].map(|repo| format!("/repos/{repo}/issues"));
    assert!(allowed.iter().any(|path| request.url.path() == path));
    if request.headers["authorization"] == format!("Bearer {TOKEN}").as_str() {
        github.authorized += 1;
    }
    if request.method.as_str() == "GET" {
        return ResponseTemplate::new(github.list).set_body_json(&github.issues);
    }
    if let Some(hook) = &github.on_post {
        hook();
    }
    let sent: Value = request.body_json().unwrap();
    let issue = json!({
        "number": 12, "node_id": "I_fake", "state": "open",
        "title": sent["title"], "body": sent["body"],
        "user": { "login": "example-bot" }, "labels": [],
    });
    if github.post == 201 {
        github.issues.push(issue.clone());
    }
    ResponseTemplate::new(github.post).set_body_json(issue)
}

/// 만든 이슈 하나의 자리를 알려 주고, 읽거나 닫는 가짜 GitHub.
fn answer_issue(github: &Mutex<GitHub>, request: &Request) -> ResponseTemplate {
    let mut github = github.lock().unwrap();
    let issue = github.issues.first_mut().unwrap();
    if request.url.path() == "/graphql" {
        let node = json!({ "number": 12, "repository": { "nameWithOwner": REPO } });
        return ResponseTemplate::new(200).set_body_json(json!({ "data": { "node": node } }));
    }
    assert_eq!(request.url.path(), format!("/repos/{REPO}/issues/12"));
    if request.method.as_str() == "PATCH" {
        let sent: Value = request.body_json().unwrap();
        issue["state"] = sent["state"].clone();
        issue["state_reason"] = sent["state_reason"].clone();
        issue["closed_by"] = json!({ "login": "example-bot" });
    }
    ResponseTemplate::new(200).set_body_json(issue)
}

/// 음소거를 받아 목록으로 돌려주는 가짜 Alertmanager.
#[derive(Default)]
struct Alertmanager {
    silences: Vec<Value>,
    /// 만들기 요청을 받으면 부른다.
    on_post: Option<Hook>,
}

fn answer_silences(alerts: &Mutex<Alertmanager>, request: &Request) -> ResponseTemplate {
    let mut alerts = alerts.lock().unwrap();
    if request.method.as_str() == "GET" {
        return ResponseTemplate::new(200).set_body_json(&alerts.silences);
    }
    let bearer = format!("Bearer {ALERT_TOKEN}");
    assert_eq!(request.headers["authorization"], bearer.as_str());
    if let Some(hook) = &alerts.on_post {
        hook();
    }
    let mut silence: Value = request.body_json().unwrap();
    let id = "0f5e8a1c-1b2d-4c3e-9f40-a1b2c3d4e5f6";
    silence["id"] = id.into();
    silence["status"] = json!({ "state": "active" });
    alerts.silences.push(silence);
    ResponseTemplate::new(200).set_body_json(json!({ "silenceID": id }))
}

/// 음소거 하나를 읽거나 만료시키는 경로. 넣은 음소거가 하나라고 본다.
fn answer_silence(alerts: &Mutex<Alertmanager>, request: &Request) -> ResponseTemplate {
    let mut alerts = alerts.lock().unwrap();
    let silence = alerts.silences.first_mut().unwrap();
    let id = silence["id"].as_str().unwrap();
    assert_eq!(request.url.path(), format!("/api/v2/silence/{id}"));
    if request.method.as_str() == "GET" {
        return ResponseTemplate::new(200).set_body_json(silence);
    }
    assert_eq!(request.method.as_str(), "DELETE");
    silence["status"]["state"] = "expired".into();
    silence["endsAt"] = Timestamp::now().to_string().into();
    ResponseTemplate::new(200)
}

struct Setup {
    github: Arc<Mutex<GitHub>>,
    alerts: Arc<Mutex<Alertmanager>>,
    server: MockServer,
    _runtime: tokio::runtime::Runtime,
    dir: PathBuf,
}

impl Setup {
    /// `name`은 테스트마다 다르다. 임시 폴더 이름이 된다.
    fn new(name: &str) -> Setup {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()
            .unwrap();
        let server = runtime.block_on(MockServer::start());
        let github = Arc::new(Mutex::new(GitHub {
            post: 201,
            list: 200,
            issues: Vec::new(),
            on_post: None,
            authorized: 0,
        }));
        let alerts = Arc::new(Mutex::new(Alertmanager::default()));
        let state = alerts.clone();
        let respond = move |request: &Request| answer_silences(&state, request);
        // 먼저 등록한 쪽이 먼저 맞는다
        let silences = Mock::given(path("/api/v2/silences")).respond_with(respond);
        runtime.block_on(server.register(silences));
        let state = alerts.clone();
        let respond = move |request: &Request| answer_silence(&state, request);
        let silence = Mock::given(path_regex("^/api/v2/silence/")).respond_with(respond);
        runtime.block_on(server.register(silence));
        let state = github.clone();
        let respond = move |request: &Request| answer_issue(&state, request);
        let issue = Mock::given(path_regex("^/graphql$|/issues/[0-9]+$")).respond_with(respond);
        runtime.block_on(server.register(issue));
        let state = github.clone();
        let respond = move |request: &Request| answer(&state, request);
        runtime.block_on(server.register(Mock::given(any()).respond_with(respond)));

        let dir = std::env::temp_dir().join(format!("bg-exec-cli-{}-{name}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let setup = Setup {
            github,
            alerts,
            server,
            _runtime: runtime,
            dir,
        };
        write_token(&setup.path("token"), TOKEN);
        write_token(&setup.path("alert-token"), ALERT_TOKEN);
        std::fs::write(setup.path("guard.toml"), setup.config()).unwrap();
        std::fs::write(setup.path("body.md"), BODY).unwrap();
        std::fs::write(setup.path("envelope.json"), envelope('a', "test")).unwrap();
        create_store(&setup.path("exec.db"), now() - 1000).unwrap();
        setup
    }

    fn path(&self, name: &str) -> PathBuf {
        self.dir.join(name)
    }

    fn text(&self, name: &str) -> String {
        self.path(name).to_str().unwrap().to_owned()
    }

    fn config(&self) -> String {
        let example = include_str!("../guard.toml.example");
        let mut config = example.to_owned();
        for (from, to) in [
            ("https://api.github.com", self.server.uri()),
            ("https://alerts.example.com", self.server.uri()),
            ("/run/bot-guard/github-write-token", self.text("token")),
            (
                "/run/bot-guard/alertmanager-token",
                self.text("alert-token"),
            ),
            (
                "/var/lib/bot-guard/edge-1-blocklist.json",
                self.text("edge-1.json"),
            ),
        ] {
            assert!(config.contains(from), "{from}");
            config = config.replace(from, &to);
        }
        // 온톨로지는 쓰는 테스트만 더한다(connect_ontology)
        let ontology = "[exec.ontology]\nbase_url = \"https://ontology.example.com\"\n\
                        key_file = \"/run/bot-guard/ontology-key\"\n";
        assert!(config.contains(ontology));
        config.replace(ontology, "")
    }

    fn github(&self, change: impl FnOnce(&mut GitHub)) {
        change(&mut self.github.lock().unwrap());
    }

    fn command(&self, line: &str) -> Command {
        let mut command = Command::new(BIN);
        command
            .arg("exec")
            .args(line.split_whitespace())
            .current_dir(&self.dir)
            .stdin(Stdio::null());
        command
    }

    /// 입력을 기다리다 멈추면 실패한다. 출력은 파이프 크기보다 짧다.
    fn exec(&self, line: &str) -> Output {
        let mut command = self.command(line);
        command.stdout(Stdio::piped()).stderr(Stdio::piped());
        let mut child = command.spawn().unwrap();
        let deadline = Instant::now() + Duration::from_secs(40);
        while child.try_wait().unwrap().is_none() {
            if Instant::now() > deadline {
                child.kill().unwrap();
                child.wait().unwrap();
                panic!("끝나지 않음: {line}");
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        child.wait_with_output().unwrap()
    }

    fn requests(&self) -> usize {
        let received = self._runtime.block_on(self.server.received_requests());
        received.unwrap().len()
    }
}

impl Drop for Setup {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.dir).unwrap();
    }
}

const RUN: &str =
    "run --config guard.toml --store exec.db --envelope envelope.json --attachment body.md=body.md";
const RUN_MUTE: &str = "run --config guard.toml --store exec.db --envelope envelope.json";
const RECONCILE: &str = "reconcile --config guard.toml --store exec.db";
const CLEANUP: &str = "cleanup --config guard.toml";

fn now() -> i64 {
    Timestamp::now().as_second()
}

fn write_token(path: &Path, token: &str) {
    std::fs::write(path, token).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600)).unwrap();
}

fn envelope(id: char, reason: &str) -> Vec<u8> {
    envelope_for(REPO, id, reason)
}

fn envelope_for(repo: &str, id: char, reason: &str) -> Vec<u8> {
    let action = json!({
        "action": "create_issue", "target": repo, "action_type_version": "6aa4853a8d67f1db",
        "params": {
            "tracker": "github", "container": repo, "title": "응답 지연 증가",
            "body": "body.md", "dedupe_key": "k", "evidence": "alert:1",
        },
        "attachments": declared(&[("body.md", BODY.as_bytes())]),
    });
    approved(id, reason, action)
}

fn mute_envelope(id: char, reason: &str) -> Vec<u8> {
    let action = json!({
        "action": "mute_alert", "target": "alert:1", "action_type_version": "d0fba6d3dcb440c4",
        "params": {
            "alert": "alert:1", "matchers": ["alertname=HighLatency"],
            "duration": 7200, "reason": "배포 중 지연 알림",
        },
        "attachments": [],
    });
    approved(id, reason, action)
}

fn block_envelope(id: char, cidr: &str) -> Vec<u8> {
    let action = json!({
        "action": "block_ip", "target": cidr, "action_type_version": "ab81c8a3d1eec975",
        "params": { "cidr": cidr, "ttl": 3600, "gateway": "edge-1", "evidence": "alert:1" },
        "attachments": [], "approvers": ["alice", "bob"],
    });
    approved(id, "test", action)
}

fn unmute_envelope(id: char, alert: &str, mute: &str) -> Vec<u8> {
    let action = json!({
        "action": "unmute_alert", "target": alert, "action_type_version": "096bbde2c5bc3eec",
        "params": { "alert": alert, "mute": mute }, "attachments": [],
    });
    approved(id, "test", action)
}

fn close_envelope(id: char) -> Vec<u8> {
    let action = json!({
        "action": "close_issue", "target": "issue:I_fake",
        "action_type_version": "4f39ec8b744ccb03",
        "params": { "issue": "issue:I_fake" }, "attachments": [],
    });
    approved(id, "test", action)
}

fn unblock_envelope(id: char, ip_block: &str) -> Vec<u8> {
    let action = json!({
        "action": "unblock_ip", "target": ip_block, "action_type_version": "a85fe978a9feedc4",
        "params": { "ip_block": ip_block, "cause": "false_positive" }, "attachments": [],
    });
    approved(id, "test", action)
}

fn allow(action: &str, version: &str, approvals: usize) -> String {
    format!(
        "\n[[exec.allow]]\naction = \"{action}\"\nversion = \"{version}\"\ntargets = [\"*\"]\napprovals = {approvals}\n"
    )
}

/// `action`에 나머지 필드를 채워 서명한 봉투.
fn approved(id: char, reason: &str, action: Value) -> Vec<u8> {
    let defs = ActionTypes::pinned().unwrap().card_defs().unwrap();
    let approved_at = now() - 10;
    let mut payload = json!({
        "proposal_id": format!("prop-{id}"), "reason": reason, "bound_sha": "",
        "approvers": ["alice"], "approved_at": approved_at, "expires_at": approved_at + 1800,
        "nonce": nonce(id), "traceparent": "", "card_template": 1,
    });
    let Value::Object(action) = action else {
        unreachable!()
    };
    payload.as_object_mut().unwrap().extend(action);
    sealed(&defs, payload)
}

fn code(output: &Output) -> i32 {
    output.status.code().unwrap()
}

fn stderr(output: &Output) -> String {
    String::from_utf8(output.stderr.clone()).unwrap()
}

/// 표준 출력의 기록 줄. 줄마다 JSON 하나다.
fn records(output: &Output) -> Vec<Value> {
    let text = String::from_utf8(output.stdout.clone()).unwrap();
    assert!(text.is_empty() || text.ends_with('\n'));
    let parse = |line| serde_json::from_str::<Value>(line).unwrap()["attrs"].take();
    text.lines().map(parse).collect()
}

/// 거부의 코드. 표준 오류의 마지막 줄에서 읽는다.
fn refused(output: &Output) -> String {
    assert_eq!(code(output), 125, "{output:?}");
    let text = stderr(output);
    let last = text.lines().last().unwrap();
    let rest = last.strip_prefix("bot-guard: refused: ").unwrap();
    rest.split_once(": ").unwrap().0.to_owned()
}

/// 읽는 쪽을 닫은 파이프. 쓰면 실패한다.
fn broken_pipe() -> Stdio {
    let (_, writer) = std::io::pipe().unwrap();
    writer.into()
}

#[test]
fn creates_issue_from_files() {
    let setup = Setup::new("files");
    let output = setup.exec(RUN);
    assert_eq!(code(&output), 0, "{output:?}");
    let want = format!(
        "bot-guard: exec: nonce={} state=succeeded reason=readback_ok\n",
        nonce('a')
    );
    assert_eq!(stderr(&output), want);
    let records = records(&output);
    assert_eq!(records.len(), 1);
    assert_eq!(records[0]["bot.execution_status"], "success");
    assert_eq!(records[0]["bot.external_ref"], format!("{REPO}#12"));
    let github = setup.github.lock().unwrap();
    let sent = format!("{BODY}\n\n<!-- bot-guard proposal_id=prop-a -->");
    assert_eq!(github.issues[0]["body"], sent);
    assert_eq!(github.authorized, 2);
}

/// 봉투나 첨부 하나를 표준 입력으로 준다.
#[test]
fn reads_standard_input() {
    for (name, line, input) in [
        (
            "stdin-envelope",
            RUN.replace("--envelope envelope.json", "--envelope -"),
            envelope('a', "test"),
        ),
        (
            "stdin-attachment",
            RUN.replace("body.md=body.md", "body.md=-"),
            BODY.into(),
        ),
    ] {
        let setup = Setup::new(name);
        let run = |input: &[u8]| {
            let mut child = setup
                .command(&line)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .unwrap();
            child.stdin.take().unwrap().write_all(input).unwrap();
            child.wait_with_output().unwrap()
        };
        let mut long = input.clone();
        long.push(b'x');
        assert_eq!(code(&run(&long)), 125, "{name}");
        assert_eq!(setup.requests(), 0, "{name}");
        assert_eq!(code(&run(&input)), 0, "{name}");
    }
}

#[test]
fn exit_code_table() {
    let setup = Setup::new("codes");
    let next = |id: char| std::fs::write(setup.path("envelope.json"), envelope(id, "t")).unwrap();
    let status = |output: &Output| records(output)[0]["bot.execution_status"].clone();
    let broken = |line: &str| setup.command(line).stdout(broken_pipe()).output().unwrap();

    // 0과 4: 실행은 성공했고 기록 줄만 다르다
    let done = setup.exec(RUN);
    assert_eq!((code(&done), status(&done)), (0, json!("success")));
    next('b');
    let unrecorded = broken(RUN);
    assert_eq!(code(&unrecorded), 4);
    assert!(stderr(&unrecorded).contains("state=succeeded reason=readback_ok"));

    // 125: 같은 승인을 다시 씀. 기록 줄을 쓰지 못해도 같다
    let again = setup.exec(RUN);
    assert_eq!(refused(&again), "already_used");
    assert_eq!(status(&again), "failure");
    assert_eq!(records(&again)[0]["bot.refusal"], "already_used");
    assert_eq!(refused(&broken(RUN)), "already_used");
    assert_eq!(setup.requests(), 4);

    // 1: 대상이 거부함. 기록 줄을 쓰지 못한 것보다 먼저다
    setup.github(|g| g.post = 403);
    next('c');
    let failed = setup.exec(RUN);
    assert_eq!((code(&failed), status(&failed)), (1, json!("failure")));
    assert!(stderr(&failed).contains("state=failed reason=not_applied"));
    next('d');
    assert_eq!(code(&broken(RUN)), 1);

    // 3: 적용 여부를 모름. 그동안 같은 대상의 다음 승인은 거부한다
    setup.github(|g| (g.post, g.list) = (500, 500));
    next('e');
    let unknown = setup.exec(RUN);
    assert_eq!(
        (code(&unknown), status(&unknown)),
        (3, json!("undecidable"))
    );
    next('f');
    assert_eq!(refused(&setup.exec(RUN)), "unresolved_target");

    // reconcile: 남은 미확인이 있으면 3, 없으면 0
    // 알릴 곳이 없으므로 부를 때마다 알리지 못했다고 적는다
    let want = format!(
        "bot-guard: exec: 미확인 알림을 보내지 못했습니다(nonce {0}): 알림을 보낼 곳이 정해지지 않았습니다\n\
         bot-guard: exec: nonce={0} action=create_issue reason=readback_undetermined\n",
        nonce('e')
    );
    for _ in 0..2 {
        let left = setup.exec(RECONCILE);
        assert_eq!((code(&left), records(&left).len()), (3, 0));
        assert_eq!(stderr(&left), want);
    }
    let issue = json!({
        "number": 31, "title": "응답 지연 증가", "user": { "login": "example-bot" }, "labels": [],
        "body": format!("{BODY}\n\n<!-- bot-guard proposal_id=prop-e -->"),
    });
    setup.github(|g| (g.list, g.issues) = (200, vec![issue]));
    let settled = setup.exec(RECONCILE);
    assert_eq!((code(&settled), stderr(&settled)), (0, String::new()));
    let settled = records(&settled);
    assert_eq!(settled.len(), 1);
    assert_eq!(settled[0]["bot.proposal_id"], "prop-e");
    assert_eq!(settled[0]["bot.execution_status"], "success");
    // 앞에서 확정된 건은 다시 적지 않는다
    let empty = setup.exec(RECONCILE);
    assert_eq!((code(&empty), records(&empty).len()), (0, 0));

    // init: 만들면 0, 있으면 125
    assert_eq!(code(&setup.exec("init --store new.db")), 0);
    assert_eq!(refused(&setup.exec("init --store new.db")), "store");
}

/// 확정했지만 기록 줄을 쓰지 못한 `reconcile`.
#[test]
fn reconcile_reports_lost_record() {
    let setup = Setup::new("reconcile-lost");
    // 만들었지만 읽지 못함
    setup.github(|g| g.list = 500);
    assert_eq!(code(&setup.exec(RUN)), 3);
    setup.github(|g| g.list = 200);
    let mut command = setup.command(RECONCILE);
    let output = command.stdout(broken_pipe()).output().unwrap();
    assert_eq!(code(&output), 4, "{output:?}");
}

/// 확정한 건은 다시 확정되지 않으므로 뒤의 건에서 멈춰도 그 기록은 나간다.
#[test]
fn reconcile_records_rows_settled_before_error() {
    let setup = Setup::new("reconcile-error");
    let one = format!("[{REPO:?}]");
    let two = format!("[{REPO:?}, {SECOND_REPO:?}]");
    std::fs::write(setup.path("guard.toml"), setup.config().replace(&one, &two)).unwrap();
    setup.github(|g| g.list = 500);
    assert_eq!(code(&setup.exec(RUN)), 3);
    let second = envelope_for(SECOND_REPO, 'b', "test");
    std::fs::write(setup.path("envelope.json"), second).unwrap();
    assert_eq!(code(&setup.exec(RUN)), 3);

    setup.github(|g| g.list = 200);
    let conn = rusqlite::Connection::open(setup.path("exec.db")).unwrap();
    let trigger = format!(
        "CREATE TRIGGER stop BEFORE UPDATE ON execution WHEN NEW.nonce = '{}' \
         BEGIN SELECT RAISE(ABORT, 'x'); END",
        nonce('b')
    );
    conn.execute_batch(&trigger).unwrap();
    drop(conn);
    let output = setup.exec(RECONCILE);
    assert_eq!(refused(&output), "store");
    let records = records(&output);
    assert_eq!(records.len(), 1);
    assert_eq!(records[0]["bot.proposal_id"], "prop-a");
}

/// 호출 뒤에 저장하지 못하면 실패가 아니라 미확인이다. 다음 `reconcile`이 확정한다.
#[test]
fn store_failure_after_call_is_unknown() {
    let setup = Setup::new("store-after-call");
    let held = Arc::new(Mutex::new(None));
    let (slot, db) = (held.clone(), setup.path("exec.db"));
    setup.github(|g| {
        g.on_post = Some(Box::new(move || {
            let conn = rusqlite::Connection::open(&db).unwrap();
            conn.execute_batch("BEGIN EXCLUSIVE").unwrap();
            *slot.lock().unwrap() = Some(conn);
        }));
    });
    let output = setup.exec(RUN);
    assert_eq!((code(&output), records(&output).len()), (3, 0));
    assert!(stderr(&output).starts_with(&format!("bot-guard: exec: nonce={} ", nonce('a'))));
    held.lock().unwrap().take();
    let settled = setup.exec(RECONCILE);
    assert_eq!(code(&settled), 0, "{settled:?}");
    assert_eq!(records(&settled)[0]["bot.execution_status"], "success");
}

/// 실행은 끝났으므로 상태는 표준 오류에 남고 기록 줄만 빠진다.
#[test]
fn output_with_token_is_withheld() {
    // 시작할 때 읽은 토큰, 실행하는 동안 교체된 토큰
    for (name, secret) in [("old", TOKEN), ("new", NEW_TOKEN)] {
        let setup = Setup::new(&format!("token-{name}"));
        let file = setup.path("token");
        setup.github(|g| g.on_post = Some(Box::new(move || write_token(&file, NEW_TOKEN))));
        let reason = format!("값은 {secret} 이다");
        std::fs::write(setup.path("envelope.json"), envelope('a', &reason)).unwrap();
        let output = setup.exec(RUN);
        assert_eq!(code(&output), 4, "{output:?}");
        assert_eq!(output.stdout, b"");
        assert!(stderr(&output).contains("state=succeeded"));
        assert!(!stderr(&output).contains(secret));
    }
}

#[test]
fn output_with_alertmanager_token_is_withheld() {
    for (name, secret) in [("old", ALERT_TOKEN), ("new", NEW_ALERT_TOKEN)] {
        let setup = Setup::new(&format!("alert-token-{name}"));
        let file = setup.path("alert-token");
        let rotate = move || write_token(&file, NEW_ALERT_TOKEN);
        setup.alerts.lock().unwrap().on_post = Some(Box::new(rotate));
        let reason = format!("값은 {secret} 이다");
        std::fs::write(setup.path("envelope.json"), mute_envelope('a', &reason)).unwrap();
        let output = setup.exec(RUN_MUTE);
        assert_eq!(code(&output), 4, "{output:?}");
        assert_eq!(output.stdout, b"");
        assert!(stderr(&output).contains("state=succeeded"));
        assert!(!stderr(&output).contains(secret));
    }
}

/// 시작할 때 거부하므로 승인이 남아 토큰 파일을 고친 뒤 같은 봉투로 실행된다.
#[test]
fn missing_alertmanager_token_keeps_approval() {
    let setup = Setup::new("alert-token-missing");
    std::fs::write(setup.path("envelope.json"), mute_envelope('a', "test")).unwrap();
    std::fs::remove_file(setup.path("alert-token")).unwrap();
    for line in [RUN_MUTE, RECONCILE] {
        let output = setup.exec(line);
        assert_eq!(refused(&output), "token_unavailable", "{line}");
        assert_eq!(output.stdout, b"");
    }
    assert_eq!(setup.requests(), 0);

    write_token(&setup.path("alert-token"), ALERT_TOKEN);
    let output = setup.exec(RUN_MUTE);
    assert_eq!(code(&output), 0, "{output:?}");
    assert_eq!(records(&output)[0]["bot.execution_status"], "success");
    assert_eq!(setup.alerts.lock().unwrap().silences.len(), 1);
}

/// 토큰을 다시 읽지 못하면 유출 검사를 할 수 없으므로 쓰지 않는다.
#[test]
fn record_is_withheld_without_token_file() {
    let setup = Setup::new("token-gone");
    let file = setup.path("token");
    setup.github(|g| {
        g.post = 403;
        g.on_post = Some(Box::new(move || std::fs::remove_file(&file).unwrap()));
    });
    let output = setup.exec(RUN);
    assert_eq!((code(&output), output.stdout.len()), (1, 0));
    assert!(stderr(&output).contains("기록 줄을 쓰지 못했습니다"));
}

#[test]
fn refusal_text_omits_token() {
    let setup = Setup::new("refusal-token");
    for token in [TOKEN, ALERT_TOKEN] {
        let text = format!(r#"{{"v":2,"key_id":"{token}","payload":"","sig":""}}"#);
        std::fs::write(setup.path("envelope.json"), text).unwrap();
        let output = setup.exec(RUN);
        assert_eq!(refused(&output), "unknown_key");
        assert!(!stderr(&output).contains(token));
        assert_eq!(records(&output)[0]["bot.task_key"], "unverified");
    }
}

/// 저장소에 행이 없고 요청도 나가지 않는다.
#[test]
fn attachment_refusals() {
    let setup = Setup::new("attachments");
    std::fs::write(setup.path("other.md"), BODY.replace("두 배", "세 배")).unwrap();
    std::fs::write(setup.path("long.md"), format!("{BODY}\n")).unwrap();
    let fifo = setup.path("fifo");
    assert!(
        Command::new("mkfifo")
            .arg(&fifo)
            .status()
            .unwrap()
            .success()
    );
    let base = RUN.replace(" --attachment body.md=body.md", "");
    for (attachments, want) in [
        ("", "attachment_missing"),
        ("--attachment x=body.md", "attachment_missing"),
        (
            "--attachment body.md=body.md --attachment x=body.md",
            "attachment_unexpected",
        ),
        (
            "--attachment body.md=body.md --attachment body.md=other.md",
            "attachment_unexpected",
        ),
        ("--attachment body.md=long.md", "attachment_size"),
        ("--attachment body.md=/dev/zero", "attachment_io"),
        ("--attachment body.md=other.md", "attachment_hash"),
        ("--attachment body.md=none", "attachment_io"),
        ("--attachment body.md=.", "attachment_io"),
        ("--attachment body.md=fifo", "attachment_io"),
    ] {
        let output = setup.exec(&format!("{base} {attachments}"));
        assert_eq!(refused(&output), want, "{attachments}");
        assert_eq!(records(&output)[0]["bot.refusal"], want);
        assert_eq!(records(&output)[0]["bot.approval_status"], "approved");
    }
    assert_eq!(setup.requests(), 0);
    // 거부는 승인을 소모하지 않았다
    assert_eq!(code(&setup.exec(RUN)), 0);
}

#[test]
fn startup_refusals() {
    let setup = Setup::new("startup");
    let config = setup.config();
    let (head, _) = config.split_once("[[exec.allow]]").unwrap();
    let write = |name: &str, text: &str| std::fs::write(setup.path(name), text).unwrap();
    write("no-exec.toml", head);
    write("typo.toml", &format!("{config}\ntokn = 1\n"));
    write("version.toml", &config.replace("6aa4853a8d67f1db", "0"));
    // 주석으로 상한을 하나 넘긴다
    let pad = |size: usize| format!("{config}#{}", "x".repeat(size - config.len() - 1));
    write("max.toml", &pad(65_536));
    write("over.toml", &pad(65_537));
    let token = setup.path("token");
    let no_token = config.replace(token.to_str().unwrap(), "/nonexistent/token");
    write("no-token.toml", &no_token);

    for (from, to, want) in [
        ("guard.toml", "none.toml", "config_unreadable"),
        ("guard.toml", ".", "config_unreadable"),
        ("guard.toml", "typo.toml", "config_malformed"),
        ("guard.toml", "version.toml", "config_malformed"),
        ("guard.toml", "over.toml", "config_malformed"),
        ("guard.toml", "no-exec.toml", "exec_config_missing"),
        ("guard.toml", "no-token.toml", "token_unavailable"),
        ("exec.db", "none.db", "store"),
    ] {
        for line in [RUN, RECONCILE] {
            let output = setup.exec(&line.replacen(from, to, 1));
            assert_eq!(refused(&output), want, "{line} {to}");
        }
    }
    // 해석 오류는 위치만 알리고 원문 줄은 옮기지 않는다
    let number = config.lines().count() + 1;
    for line in [
        format!("token = \"{NEW_TOKEN}\""),
        format!("token = \"{NEW_TOKEN}"),
        format!("{NEW_TOKEN} = 1"),
    ] {
        write("leak.toml", &format!("{config}{line}\n"));
        for command in [RUN, RECONCILE, CLEANUP] {
            let output = setup.exec(&command.replace("guard.toml", "leak.toml"));
            assert_eq!(refused(&output), "config_malformed", "{command}");
            let text = stderr(&output);
            assert!(text.contains(&format!("guard.toml {number}행: ")), "{text}");
            assert!(!text.contains(&line), "{text}");
            assert!(!text.contains(NEW_TOKEN), "{text}");
            assert_eq!(output.stdout, b"");
        }
    }
    let missing = setup.exec(&RUN.replace("envelope.json", "none"));
    assert_eq!(refused(&missing), "envelope_unreadable");
    assert_eq!(missing.stdout, b"");
    assert_eq!(refused(&setup.exec("run --store exec.db")), "usage");

    // 봉투를 읽은 뒤의 거부는 저장소를 열지 못해도 기록이 있다
    let output = setup.exec(&RUN.replace("exec.db", "none.db"));
    assert_eq!(records(&output)[0]["bot.refusal"], "store");
    assert_eq!(records(&output)[0]["bot.proposal_id"], "prop-a");
    assert!(!setup.path("none.db").exists());

    assert_eq!(setup.requests(), 0);
    assert_eq!(code(&setup.exec(&RUN.replace("guard.toml", "max.toml"))), 0);
}

/// 차단 목록 파일의 내용. 항목은 `(대역, 만료 시각, 제안)`.
fn blocklist(entries: &[(&str, i64, &str)]) -> Value {
    let entry = |(cidr, expires_at, proposal_id): &(&str, i64, &str)| json!({ "cidr": cidr, "expires_at": expires_at, "proposal_id": proposal_id });
    json!({ "version": 1, "entries": entries.iter().map(entry).collect::<Vec<_>>() })
}

fn read_json(path: &Path) -> Value {
    serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap()
}

/// 승인한 차단은 목록에 남고 겹치는 다음 승인은 거부된다. 만료 전이라 정리해도 그대로다.
#[test]
fn block_survives_cleanup() {
    let setup = Setup::new("block");
    let allow = "\n[[exec.allow]]\naction = \"block_ip\"\nversion = \"ab81c8a3d1eec975\"\ntargets = [\"*\"]\napprovals = 2\n";
    std::fs::write(setup.path("guard.toml"), setup.config() + allow).unwrap();
    let list = setup.path("edge-1.json");
    std::fs::write(&list, blocklist(&[]).to_string()).unwrap();
    let run = |id: char, cidr: &str| {
        std::fs::write(setup.path("envelope.json"), block_envelope(id, cidr)).unwrap();
        setup.exec(RUN_MUTE)
    };

    let output = run('a', "198.51.100.7/32");
    assert_eq!(code(&output), 0, "{output:?}");
    let record = &records(&output)[0];
    assert_eq!(record["bot.execution_status"], "success");
    assert_eq!(record["bot.category"], "readback_ok");
    assert_eq!(record["bot.external_ref"], "edge-1/198.51.100.7/32");
    let blocked = read_json(&list);
    assert_eq!(blocked["entries"].as_array().unwrap().len(), 1);
    assert_eq!(blocked["entries"][0]["cidr"], "198.51.100.7/32");
    assert_eq!(blocked["entries"][0]["proposal_id"], "prop-a");

    let output = run('b', "198.51.100.0/24");
    assert_eq!(code(&output), 1, "{output:?}");
    assert_eq!(records(&output)[0]["bot.category"], "check_failed");
    assert_eq!(refused(&run('c', "10.0.0.0/24")), "not_allowed");
    assert_eq!(code(&setup.exec(CLEANUP)), 0);
    assert_eq!(read_json(&list), blocked);
}

/// 이 저장소가 성공시킨 차단만 풀고, 한 번 푼 차단과 다른 제안의 차단은 거부한다.
#[test]
fn unblock_reverts_only_stored_block() {
    let setup = Setup::new("unblock");
    let config = setup.config()
        + &allow("block_ip", "ab81c8a3d1eec975", 2)
        + &allow("unblock_ip", "a85fe978a9feedc4", 1);
    std::fs::write(setup.path("guard.toml"), config).unwrap();
    let list = setup.path("edge-1.json");
    let foreign = ("203.0.114.9/32", now() + 3600, "prop-x");
    std::fs::write(&list, blocklist(&[foreign]).to_string()).unwrap();
    let run = |envelope: Vec<u8>| {
        std::fs::write(setup.path("envelope.json"), envelope).unwrap();
        setup.exec(RUN_MUTE)
    };
    assert_eq!(code(&run(block_envelope('a', "198.51.100.7/32"))), 0);
    assert_eq!(read_json(&list)["entries"].as_array().unwrap().len(), 2);

    // 목록에 있어도 이 저장소가 실행한 차단이 아니면 풀지 않는다
    let output = run(unblock_envelope('b', "ip_block:prop-x"));
    assert_eq!(code(&output), 1, "{output:?}");
    assert_eq!(records(&output)[0]["bot.category"], "check_failed");
    assert_eq!(read_json(&list)["entries"].as_array().unwrap().len(), 2);

    let output = run(unblock_envelope('c', "ip_block:prop-a"));
    assert_eq!(code(&output), 0, "{output:?}");
    let record = &records(&output)[0];
    assert_eq!(record["bot.execution_status"], "success");
    assert_eq!(record["bot.external_ref"], "edge-1/198.51.100.7/32");
    assert_eq!(read_json(&list), blocklist(&[foreign]));

    let output = run(unblock_envelope('d', "ip_block:prop-a"));
    assert_eq!(code(&output), 1, "{output:?}");
    assert_eq!(records(&output)[0]["bot.category"], "check_failed");
}

#[test]
fn unmute_reverts_only_stored_silence() {
    let setup = Setup::new("unmute");
    let config = setup.config() + &allow("unmute_alert", "096bbde2c5bc3eec", 1);
    std::fs::write(setup.path("guard.toml"), config).unwrap();
    let run = |envelope: Vec<u8>| {
        std::fs::write(setup.path("envelope.json"), envelope).unwrap();
        setup.exec(RUN_MUTE)
    };
    assert_eq!(code(&run(mute_envelope('a', "test"))), 0);
    let before = setup.requests();
    for (id, alert, mute) in [
        ('b', "alert:1", "mute:prop-x"),
        ('c', "alert:2", "mute:prop-a"),
    ] {
        let output = run(unmute_envelope(id, alert, mute));
        assert_eq!(code(&output), 1, "{output:?}");
        assert_eq!(records(&output)[0]["bot.category"], "check_failed");
    }
    assert_eq!(setup.requests(), before);

    let output = run(unmute_envelope('d', "alert:1", "mute:prop-a"));
    assert_eq!(code(&output), 0, "{output:?}");
    let want = "silence:0f5e8a1c-1b2d-4c3e-9f40-a1b2c3d4e5f6";
    assert_eq!(records(&output)[0]["bot.external_ref"], want);
    let output = run(unmute_envelope('e', "alert:1", "mute:prop-a"));
    assert_eq!(code(&output), 1, "{output:?}");
}

#[test]
fn close_reverts_only_stored_issue() {
    let setup = Setup::new("close");
    let config = setup.config() + &allow("close_issue", "4f39ec8b744ccb03", 1);
    std::fs::write(setup.path("guard.toml"), config).unwrap();
    let close = |id: char| {
        std::fs::write(setup.path("envelope.json"), close_envelope(id)).unwrap();
        setup.exec(RUN_MUTE)
    };
    // 자리와 작성자가 맞아도 이 저장소에 만든 기록이 없으면 닫지 않는다
    let body = "x\n\n<!-- bot-guard proposal_id=prop-a -->";
    let issue = json!({
        "number": 12, "node_id": "I_fake", "state": "open", "title": "x", "body": body,
        "user": { "login": "example-bot" }, "labels": [],
    });
    setup.github(|g| g.issues.push(issue));
    let output = close('b');
    assert_eq!(code(&output), 1, "{output:?}");
    assert_eq!(records(&output)[0]["bot.category"], "check_failed");
    setup.github(|g| {
        assert_eq!(g.issues[0]["state"], "open");
        g.issues.clear();
    });

    std::fs::write(setup.path("envelope.json"), envelope('a', "test")).unwrap();
    assert_eq!(code(&setup.exec(RUN)), 0);
    let output = close('c');
    assert_eq!(code(&output), 0, "{output:?}");
    let want = format!("{REPO}#12");
    assert_eq!(records(&output)[0]["bot.external_ref"], want);
    setup.github(|g| assert_eq!(g.issues[0]["state"], "closed"));
    let output = close('d');
    assert_eq!(code(&output), 1, "{output:?}");
}

#[test]
fn cleanup_removes_expired_and_reports_each_gateway() {
    let setup = Setup::new("cleanup");
    let paths = ["edge-1", "edge-2", "edge-3"].map(|name| setup.path(&format!("{name}.json")));
    let mut config = setup.config();
    for (name, path) in [("edge-2", &paths[1]), ("edge-3", &paths[2])] {
        config += &format!("\n[[exec.block_ip.gateways]]\nname = {name:?}\nfile = {path:?}\n");
    }
    std::fs::write(setup.path("guard.toml"), config).unwrap();
    let later = now() + 3600;
    let active = ("198.51.100.2/32", later, "b");
    let mixed = blocklist(&[("198.51.100.1/32", now() - 1, "a"), active]).to_string();
    std::fs::write(&paths[0], &mixed).unwrap();
    std::fs::write(&paths[1], "{").unwrap();
    std::fs::write(&paths[2], &mixed).unwrap();
    // 정리는 저장소와 토큰 파일을 쓰지 않는다
    for name in ["exec.db", "token", "alert-token"] {
        std::fs::remove_file(setup.path(name)).unwrap();
    }

    let output = setup.exec(CLEANUP);
    assert_eq!(code(&output), 1, "{output:?}");
    let want = "bot-guard: exec: gateway=edge-1 removed=1\n\
                bot-guard: exec: gateway=edge-2 reason=blocklist_malformed\n\
                bot-guard: exec: gateway=edge-3 removed=1\n";
    assert_eq!(stderr(&output), want);
    let records = records(&output);
    let field = |key: &str| -> Vec<&str> {
        let values = records.iter().map(|r| r[key].as_str().unwrap());
        values.collect()
    };
    let keys = ["cleanup:edge-1", "cleanup:edge-2", "cleanup:edge-3"];
    assert_eq!(field("bot.task_key"), keys);
    let statuses = ["success", "failure", "success"];
    assert_eq!(field("bot.execution_status"), statuses);
    for path in [&paths[0], &paths[2]] {
        assert_eq!(read_json(path), blocklist(&[active]));
    }
    assert_eq!(std::fs::read_to_string(&paths[1]).unwrap(), "{");
    assert!(!setup.path("exec.db").exists());
    assert_eq!(setup.requests(), 0);

    // 실패가 있으면 기록 줄을 쓰지 못해도 1, 모두 성공이면 4
    let broken = || {
        let mut command = setup.command(CLEANUP);
        code(&command.stdout(broken_pipe()).output().unwrap())
    };
    assert_eq!(broken(), 1);
    std::fs::write(&paths[1], blocklist(&[]).to_string()).unwrap();
    assert_eq!(broken(), 4);
    assert_eq!(code(&setup.exec(CLEANUP)), 0);
}

#[test]
fn cleanup_startup_refusals() {
    let setup = Setup::new("cleanup-startup");
    let config = setup.config();
    let (head, _) = config.split_once("[[exec.allow]]").unwrap();
    std::fs::write(setup.path("no-exec.toml"), head).unwrap();
    std::fs::write(setup.path("no-block.toml"), format!("{head}[exec]\n")).unwrap();
    std::fs::write(setup.path("typo.toml"), format!("{config}\ntokn = 1\n")).unwrap();
    for (file, want) in [
        ("none.toml", "config_unreadable"),
        ("typo.toml", "config_malformed"),
        ("no-exec.toml", "exec_config_missing"),
        ("no-block.toml", "exec_config_missing"),
    ] {
        let output = setup.exec(&CLEANUP.replace("guard.toml", file));
        assert_eq!(refused(&output), want, "{file}");
        assert_eq!(output.stdout, b"");
    }
    let extra = setup.exec(&format!("{CLEANUP} --store exec.db"));
    assert_eq!(refused(&extra), "usage");
    // 없는 목록 파일은 만들지 않고 실패로 적는다
    let output = setup.exec(CLEANUP);
    assert_eq!(code(&output), 1);
    assert!(stderr(&output).contains("reason=blocklist_missing"));
    assert_eq!(records(&output)[0]["bot.execution_status"], "failure");
    let list = setup.path("edge-1.json");
    assert!(!list.exists());
    // FIFO를 열다 멈추지 않는다
    assert!(
        Command::new("mkfifo")
            .arg(&list)
            .status()
            .unwrap()
            .success()
    );
    let output = setup.exec(CLEANUP);
    assert_eq!(code(&output), 1);
    assert!(stderr(&output).contains("reason=blocklist_io"));
}

const REPORT: &str = "report --config guard.toml --store exec.db";
const ONTOLOGY_KEY: &str = "0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b";

/// 실행 결과를 받는 가짜 온톨로지. 정해 둔 상태와 본문으로만 답한다.
struct Ontology {
    answer: Arc<Mutex<(u16, Value)>>,
    server: MockServer,
    runtime: tokio::runtime::Runtime,
}

impl Ontology {
    /// `setup`의 설정에 이 서버를 더한다.
    fn new(setup: &Setup) -> Ontology {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()
            .unwrap();
        let server = runtime.block_on(MockServer::start());
        let answer = Arc::new(Mutex::new((200, json!({ "status": "executed" }))));
        let state = answer.clone();
        let respond = move |_: &Request| {
            let (status, body) = &*state.lock().unwrap();
            ResponseTemplate::new(*status).set_body_json(body)
        };
        runtime.block_on(server.register(Mock::given(any()).respond_with(respond)));
        connect_ontology(setup, &server.uri());
        Ontology {
            answer,
            server,
            runtime,
        }
    }

    fn answers(&self, status: u16, body: Value) {
        *self.answer.lock().unwrap() = (status, body);
    }

    fn refuses(&self, status: u16, code: &str) {
        self.answers(status, json!({ "code": code }));
    }

    fn requests(&self) -> Vec<Request> {
        let received = self.runtime.block_on(self.server.received_requests());
        received.unwrap()
    }

    /// 받은 본문의 `nonce`. 받은 순서대로다.
    fn nonces(&self) -> Vec<String> {
        let nonce = |r: &Request| r.body_json::<Value>().unwrap()["nonce"].clone();
        let text = |v: Value| v.as_str().unwrap().to_owned();
        self.requests().iter().map(nonce).map(text).collect()
    }
}

fn connect_ontology(setup: &Setup, base_url: &str) {
    write_token(&setup.path("ontology-key"), ONTOLOGY_KEY);
    let config = format!(
        "{}\n[exec.ontology]\nbase_url = \"{base_url}\"\nkey_file = \"{}\"\n",
        setup.config(),
        setup.text("ontology-key")
    );
    std::fs::write(setup.path("guard.toml"), config).unwrap();
}

fn next_envelope(setup: &Setup, id: char) {
    std::fs::write(setup.path("envelope.json"), envelope(id, "test")).unwrap();
}

/// 요청 서명을 `docs/gate-api.md`(bot-approval)의 규칙대로 다시 계산한다.
fn ontology_signature(request: &Request) -> String {
    use hmac::{Hmac, KeyInit, Mac};
    let mut mac = Hmac::<sha2::Sha256>::new_from_slice(&[0x0b; 32]).unwrap();
    let at = request.headers["x-ai-workkit-timestamp"].to_str().unwrap();
    let head = format!("guard\n{at}\nPOST\n{}\n", request.url.path());
    mac.update(b"ai-workkit/request/v1\0");
    mac.update(head.as_bytes());
    mac.update(&request.body);
    let sum = mac.finalize().into_bytes();
    let hex: String = sum.iter().map(|b| format!("{b:02x}")).collect();
    format!("v1={hex}")
}

#[test]
fn run_sends_result_to_ontology() {
    let setup = Setup::new("ontology-run");
    let ontology = Ontology::new(&setup);
    let started = now();
    let output = setup.exec(RUN);
    assert_eq!(
        (code(&output), records(&output).len()),
        (0, 1),
        "{output:?}"
    );
    let want = format!("bot-guard: exec: nonce={} ontology=recorded", nonce('a'));
    assert_eq!(stderr(&output).lines().last(), Some(want.as_str()));

    let requests = ontology.requests();
    assert_eq!(requests.len(), 1);
    let request = &requests[0];
    assert_eq!(request.method.as_str(), "POST");
    assert_eq!(request.url.path(), "/v1/proposals/prop-a/executions");
    assert_eq!(request.headers["x-ai-workkit-caller"], "guard");
    let signed = &request.headers["x-ai-workkit-signature"];
    assert_eq!(signed, ontology_signature(request).as_str());
    let mut body: Value = request.body_json().unwrap();
    for field in ["started_at", "finished_at"] {
        let at = body[field].take().as_i64().unwrap();
        assert!((started..=now()).contains(&at), "{field}");
    }
    let want = json!({
        "nonce": nonce('a'), "key_id": "bot-approval-test", "executor_version": "0.0.0",
        "started_at": null, "finished_at": null, "result": "succeeded",
        "reason": "readback_ok", "external_ref": format!("{REPO}#12"),
    });
    assert_eq!(body, want);

    // 보낸 결과는 다시 보내지 않는다. 표시를 잃으면 같은 내용을 다시 보낸다
    assert_eq!(code(&setup.exec(REPORT)), 0);
    assert_eq!(ontology.requests().len(), 1);
    std::fs::remove_file(setup.path("exec.db.sent")).unwrap();
    assert_eq!(code(&setup.exec(REPORT)), 0);
    let requests = ontology.requests();
    assert_eq!(requests[0].body, requests[1].body);
}

/// 온톨로지가 멈춰도 실행의 결과, 종료 코드, 기록 줄이 같고 밀린 결과는 `report`가 보낸다.
#[test]
fn outage_changes_nothing_and_report_catches_up() {
    let setup = Setup::new("ontology-outage");
    let ontology = Ontology::new(&setup);
    ontology.refuses(503, "record_unavailable");
    let status = |output: &Output| records(output)[0]["bot.execution_status"].clone();

    let done = setup.exec(RUN);
    assert_eq!((code(&done), status(&done)), (0, json!("success")));
    assert!(stderr(&done).contains("ontology=unsent reason=http_503"));
    setup.github(|g| g.post = 403);
    next_envelope(&setup, 'b');
    let failed = setup.exec(RUN);
    assert_eq!((code(&failed), status(&failed)), (1, json!("failure")));
    // 결과를 모르는 실행은 보내지 않는다
    setup.github(|g| (g.post, g.list) = (500, 500));
    next_envelope(&setup, 'c');
    assert_eq!(code(&setup.exec(RUN)), 3);
    assert_eq!(ontology.nonces(), [nonce('a'), nonce('b')]);

    let external = setup.requests();
    assert_eq!(code(&setup.exec(REPORT)), 1);
    ontology.answers(200, json!({ "status": "executed" }));
    let report = setup.exec(REPORT);
    assert_eq!((code(&report), report.stdout.len()), (0, 0), "{report:?}");
    assert_eq!(ontology.nonces()[4..], [nonce('a'), nonce('b')]);
    let failed: Value = ontology.requests()[5].body_json().unwrap();
    assert_eq!(failed["result"], "failed");
    assert_eq!(failed["reason"], "not_applied");
    assert_eq!(failed.get("external_ref"), None);
    // 보내는 명령은 실행하지도 되읽지도 않는다
    assert_eq!(setup.requests(), external);

    // 확정된 뒤에 보낸다
    let issue = json!({
        "number": 31, "title": "응답 지연 증가", "user": { "login": "example-bot" }, "labels": [],
        "body": format!("{BODY}\n\n<!-- bot-guard proposal_id=prop-c -->"),
    });
    setup.github(|g| (g.list, g.issues) = (200, vec![issue]));
    assert_eq!(code(&setup.exec(RECONCILE)), 0);
    assert_eq!(ontology.nonces()[6..], [nonce('c')]);
    let settled: Value = ontology.requests()[6].body_json().unwrap();
    assert_eq!(settled["result"], "succeeded");
}

/// 답하지 않거나 닫힌 온톨로지, 적을 수 없는 표시 파일.
#[test]
fn unreachable_ontology_keeps_exit_code() {
    let setup = Setup::new("ontology-unreachable");
    let silent = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let base_url = format!("http://{}", silent.local_addr().unwrap());
    connect_ontology(&setup, &base_url);
    let lock = setup.path("exec.db.lock");
    let unlocked = std::thread::spawn(move || {
        let request = silent.accept().unwrap();
        let free = std::fs::File::open(lock).unwrap().try_lock().is_ok();
        (request, free)
    });
    let output = setup.exec(RUN);
    assert_eq!((code(&output), records(&output).len()), (0, 1));
    assert!(stderr(&output).contains("ontology=unsent reason=timeout"));
    // 답을 기다리는 동안 다음 승인을 막지 않는다
    assert!(unlocked.join().unwrap().1);

    next_envelope(&setup, 'b');
    let output = setup.exec(RUN);
    assert_eq!((code(&output), records(&output).len()), (0, 1));
    assert!(stderr(&output).contains("ontology=unsent reason=transport"));

    std::fs::remove_file(setup.path("exec.db.sent")).unwrap();
    std::fs::create_dir(setup.path("exec.db.sent")).unwrap();
    next_envelope(&setup, 'c');
    let output = setup.exec(RUN);
    assert_eq!((code(&output), records(&output).len()), (0, 1));
    assert!(stderr(&output).contains("온톨로지에 결과를 보내지 못했습니다"));
    assert_eq!(refused(&setup.exec(REPORT)), "store");
}

/// 상태와 코드가 모두 맞는 거부만 다시 보내지 않는다.
#[test]
fn ontology_refusals_table() {
    let setup = Setup::new("ontology-refusals");
    let ontology = Ontology::new(&setup);
    assert_eq!(code(&setup.exec(RUN)), 0);
    for (status, body, resent) in [
        (400, json!({ "code": "bad_request" }), false),
        (404, json!({ "code": "unknown_proposal" }), false),
        (409, json!({ "code": "action_changed" }), false),
        (409, json!({ "code": "execution_conflict" }), false),
        (409, json!({ "code": "proposal_closed" }), false),
        (413, json!({ "code": "too_large" }), false),
        (200, json!({}), true),
        (200, json!({ "status": "" }), true),
        (302, json!({ "code": "unknown_proposal" }), true),
        (400, json!({ "code": "proposal_closed" }), true),
        (401, json!({ "code": "unauthorized" }), true),
        (403, json!({ "code": "wrong_caller" }), true),
        (404, json!({}), true),
        (404, json!("unknown_proposal"), true),
        (409, json!({ "code": "new_code" }), true),
        (503, json!({ "code": "record_unavailable" }), true),
    ] {
        let case = format!("{status} {body}");
        std::fs::remove_file(setup.path("exec.db.sent")).unwrap();
        ontology.answers(status, body);
        let before = ontology.requests().len();
        let first = setup.exec(REPORT);
        assert_eq!(code(&first), 1, "{case}");
        let word = if resent { "unsent" } else { "refused" };
        assert!(
            stderr(&first).contains(&format!("ontology={word}")),
            "{case}"
        );
        assert_eq!(code(&setup.exec(REPORT)), i32::from(resent), "{case}");
        let sent = ontology.requests().len() - before;
        assert_eq!(sent, 1 + usize::from(resent), "{case}");
    }
}

/// 밀린 건이 많을 때 멈춘 온톨로지를 건마다 기다리지 않는다.
#[test]
fn report_stops_after_failures_in_a_row() {
    let setup = Setup::new("ontology-backlog");
    let ontology = Ontology::new(&setup);
    assert_eq!(code(&setup.exec(RUN)), 0);
    let conn = rusqlite::Connection::open(setup.path("exec.db")).unwrap();
    for id in ['b', 'c', 'd', 'e'] {
        let copy = "INSERT INTO execution (nonce, proposal_id, action, target, envelope, state, \
             reason, detail, external_ref, claimed_at, calling_at, finished_at, resolved_by) \
             SELECT ?1, ?2, action, target, envelope, state, reason, detail, external_ref, \
             claimed_at + 1, calling_at, claimed_at - 5, resolved_by FROM execution WHERE nonce = ?3";
        conn.execute(copy, [nonce(id), format!("prop/{id}"), nonce('a')])
            .unwrap();
    }
    drop(conn);
    ontology.refuses(503, "record_unavailable");
    let output = setup.exec(REPORT);
    assert_eq!(code(&output), 1);
    assert_eq!(ontology.nonces()[1..], ['b', 'c', 'd'].map(nonce));
    assert!(stderr(&output).contains("더 있습니다(1건)"), "{output:?}");

    // 실행기가 저장소를 쓰는 동안에도 보낸다
    let lock = std::fs::File::options()
        .write(true)
        .open(setup.path("exec.db.lock"))
        .unwrap();
    lock.try_lock().unwrap();
    ontology.answers(200, json!({ "status": "executed" }));
    assert_eq!(code(&setup.exec(REPORT)), 0);
    assert_eq!(ontology.nonces()[4..], ['b', 'c', 'd', 'e'].map(nonce));
    let last = &ontology.requests()[4];
    assert_eq!(last.url.path(), "/v1/proposals/prop%2Fb/executions");
    let last: Value = last.body_json().unwrap();
    assert_eq!(last["finished_at"], last["started_at"]);
}

#[test]
fn report_withholds_secret_result() {
    let setup = Setup::new("ontology-secret");
    let ontology = Ontology::new(&setup);
    ontology.refuses(503, "record_unavailable");
    assert_eq!(code(&setup.exec(RUN)), 0);
    ontology.answers(200, json!({ "status": "executed" }));
    for secret in [TOKEN, ALERT_TOKEN, ONTOLOGY_KEY] {
        let conn = rusqlite::Connection::open(setup.path("exec.db")).unwrap();
        conn.execute("UPDATE execution SET external_ref = ?1", [secret])
            .unwrap();
        drop(conn);
        let output = setup.exec(REPORT);
        assert_eq!(code(&output), 1);
        assert!(stderr(&output).contains("ontology=unsent reason=secret"));
        assert!(!stderr(&output).contains(secret));
    }
    assert_eq!(ontology.requests().len(), 1);
}

#[test]
fn ontology_startup_refusals() {
    let setup = Setup::new("ontology-startup");
    // 절이 없으면 보내지 않는다
    assert_eq!(refused(&setup.exec(REPORT)), "exec_config_missing");
    let ontology = Ontology::new(&setup);
    let none = REPORT.replace("exec.db", "none.db");
    assert_eq!(refused(&setup.exec(&none)), "store");
    assert!(!setup.path("none.db").exists());
    assert!(!setup.path("none.db.sent").exists());
    for key in ["abcdefghijklmnopqrst", &ONTOLOGY_KEY[2..]] {
        write_token(&setup.path("ontology-key"), key);
        for line in [RUN, RECONCILE, REPORT] {
            let output = setup.exec(line);
            assert_eq!(refused(&output), "token_unavailable", "{line}");
            assert!(!stderr(&output).contains(key));
        }
    }
    assert_eq!((setup.requests(), ontology.requests().len()), (0, 0));
}

/// 실행하는 동안 키 파일이 사라져도 결과와 기록 줄은 그대로다.
#[test]
fn ontology_key_removed_during_run() {
    let setup = Setup::new("ontology-key-removed");
    let ontology = Ontology::new(&setup);
    let key = setup.path("ontology-key");
    setup.github(|g| g.on_post = Some(Box::new(move || std::fs::remove_file(&key).unwrap())));
    let output = setup.exec(RUN);
    assert_eq!((code(&output), records(&output).len()), (0, 1));
    assert_eq!(ontology.requests().len(), 1);
}
