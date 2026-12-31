//! `create_issue`가 만든 GitHub 이슈를 닫고 다시 읽어 확인한다.

use std::sync::Arc;

use serde::Deserialize;
use serde::de::IgnoredAny;
use serde_json::json;

use super::create_issue;
use super::github::{GitHub, Repository, User, text};
use super::{ExecuteError, Handler, Observation};
use crate::approval::Approval;
use crate::exec::Origins;
use crate::exec::attachments::Attachments;
use crate::exec::http::Method;

const ISSUE_PREFIX: &str = "issue:";
/// 만든 것을 되돌리므로 끝낸 일로 적지 않는다.
const STATE_REASON: &str = "not_planned";
const TARGET: &str = "query CloseIssueTarget($id: ID!) { \
    node(id: $id) { ... on Issue { number repository { nameWithOwner } } } }";

pub(super) struct CloseIssue {
    pub(super) github: GitHub,
    pub(super) origins: Arc<dyn Origins>,
}

#[derive(Deserialize)]
struct Place {
    number: u64,
    repository: Repository,
}

#[derive(Deserialize)]
struct Issue {
    node_id: String,
    state: String,
    state_reason: Option<String>,
    body: Option<String>,
    user: Option<User>,
    closed_by: Option<User>,
}

/// 원래 실행이 만든 이슈의 자리.
struct Found {
    path: String,
    external_ref: String,
    /// 원래 제안의 표식.
    marker: String,
}

fn node_id(approval: &Approval) -> Result<&str, &'static str> {
    let id = text(approval, "issue")
        .strip_prefix(ISSUE_PREFIX)
        .filter(|id| !id.is_empty())
        .ok_or("issue_format")?;
    // 숫자 ID는 Jira 이슈다
    if id.bytes().all(|b| b.is_ascii_digit()) {
        return Err("tracker_unsupported");
    }
    Ok(id)
}

impl CloseIssue {
    fn find(&self, approval: &Approval) -> Result<Found, String> {
        let Place { number, repository } =
            self.github
                .node("CloseIssueTarget", TARGET, node_id(approval)?)?;
        let repo = repository.name()?;
        let external_ref = format!("{repo}#{number}");
        let origin = self.origins.by_ref("create_issue", &external_ref)?;
        let post = create_issue::read(&origin.approval)?;
        if post.repo != repo {
            return Err("origin_ref".into());
        }
        Ok(Found {
            path: format!("/repos/{repo}/issues/{number}"),
            external_ref,
            marker: post.marker(),
        })
    }

    /// 닫을 이슈의 주소. 원래 실행이 만든 그대로 열려 있어야 한다.
    fn open_issue(&self, approval: &Approval) -> Result<String, String> {
        let found = self.find(approval)?;
        let issue: Issue = self.github.api.get(&found.path)?;
        let same = issue.node_id == node_id(approval)?
            && issue
                .user
                .is_some_and(|user| user.login == self.github.login)
            && issue.body.is_some_and(|body| body.ends_with(&found.marker));
        if !same {
            return Err("issue_changed".into());
        }
        if issue.state != "open" {
            return Err("already_closed".into());
        }
        Ok(found.path)
    }

    fn observe(&self, approval: &Approval) -> Result<Observation, String> {
        let Found {
            path, external_ref, ..
        } = self.find(approval)?;
        let issue: Issue = self.github.api.get(&path)?;
        let closed_by_me = issue
            .closed_by
            .is_some_and(|user| user.login == self.github.login);
        let detail = if issue.node_id != node_id(approval)? {
            "node_id"
        } else if issue.state != "closed" {
            return Ok(Observation::Absent);
        } else if !closed_by_me {
            "closed_by"
        } else if issue.state_reason.as_deref() != Some(STATE_REASON) {
            "state_reason"
        } else {
            return Ok(Observation::Applied { external_ref });
        };
        Ok(Observation::Mismatch {
            external_ref,
            detail: detail.into(),
        })
    }
}

impl Handler for CloseIssue {
    fn check(&self, approval: &Approval, _: &Attachments) -> Result<(), String> {
        self.open_issue(approval)?;
        Ok(())
    }

    fn execute(&self, approval: &Approval, _: &Attachments) -> Result<(), ExecuteError> {
        let path = self
            .open_issue(approval)
            .map_err(ExecuteError::NotApplied)?;
        let IgnoredAny = self.github.api.send(
            Method::PATCH,
            &path,
            &json!({ "state": "closed", "state_reason": STATE_REASON }),
            200,
        )?;
        Ok(())
    }

    fn readback(&self, approval: &Approval) -> Observation {
        self.observe(approval)
            .unwrap_or_else(Observation::Undetermined)
    }

    /// 읽기 2번과 바꾸기 1번의 시간 제한보다 길다.
    fn settle_secs(&self) -> i64 {
        120
    }
}

#[cfg(test)]
mod tests {
    use serde_json::Value;

    use super::super::testing::{
        LOGIN, Mock, REPO, approval, assert_settling, issue_approval, no_origins, origins,
    };
    use super::*;
    use crate::approval::ParamValue;
    use crate::config::GithubConfig;

    const ID: &str = "I_kwDOFAKE0012";
    const REF: &str = "example-org/example-repo#12";
    const LOOKUP: &str = "POST /graphql CloseIssueTarget";
    const GET: &str = "GET /repos/example-org/example-repo/issues/12";
    const PATCH: &str = "PATCH /repos/example-org/example-repo/issues/12";

    /// `prop-0000`으로 만든 원래 이슈.
    fn created() -> Approval {
        let mut created = issue_approval(b"x");
        created.proposal_id = "prop-0000".into();
        created
    }

    fn close(issue: &str) -> Approval {
        approval("close_issue", json!({ "issue": issue }), &[])
    }

    fn handler(mock: &Mock, origins: Arc<dyn Origins>) -> CloseIssue {
        CloseIssue {
            github: GitHub::new(&GithubConfig {
                base_url: mock.base_url(),
                login: LOGIN.into(),
                token_file: mock.token_file(),
            }),
            origins,
        }
    }

    fn place(repo: &str) -> Value {
        json!({ "data": { "node": { "number": 12, "repository": { "nameWithOwner": repo } } } })
    }

    fn issue(changes: &[(&str, Value)]) -> Value {
        let mut issue = json!({
            "number": 12, "node_id": ID, "state": "open", "state_reason": null,
            "body": "x\n\n<!-- bot-guard proposal_id=prop-0000 -->",
            "user": { "login": LOGIN }, "closed_by": null,
        });
        for (field, value) in changes {
            issue[field] = value.clone();
        }
        issue
    }

    fn closed(by: &str, reason: &str) -> Value {
        issue(&[
            ("state", json!("closed")),
            ("state_reason", json!(reason)),
            ("closed_by", json!({ "login": by })),
        ])
    }

    fn setup(name: &str) -> (Mock, CloseIssue, Approval) {
        let mock = Mock::new(&format!("close-{name}"));
        mock.on(LOOKUP, 200, &place(REPO));
        mock.on(GET, 200, &issue(&[]));
        mock.on(PATCH, 200, &json!({}));
        let handler = handler(&mock, origins(&[(&created(), REF)]));
        (mock, handler, close(&format!("issue:{ID}")))
    }

    fn applied() -> Observation {
        Observation::Applied {
            external_ref: REF.into(),
        }
    }

    /// `check`와 `execute`가 같은 코드로 거부하고 이슈를 바꾸지 않는다.
    fn assert_refused(mock: &Mock, handler: &CloseIssue, approval: &Approval, want: &str) {
        let files = Attachments::none();
        assert_eq!(handler.check(approval, &files), Err(want.into()));
        let refused = ExecuteError::NotApplied(want.into());
        assert_eq!(handler.execute(approval, &files), Err(refused));
        assert!(!mock.log().iter().any(|l| l == PATCH), "{want}");
    }

    #[test]
    fn closes_and_reads_back() {
        let (mock, handler, approval) = setup("ok");
        let files = Attachments::none();
        assert_eq!(handler.check(&approval, &files), Ok(()));
        assert_eq!(mock.log(), [LOOKUP, GET]);
        // ID는 질의에 끼워 넣지 않고 변수로 보낸다
        let sent = mock.sent(LOOKUP);
        assert_eq!(sent["variables"], json!({ "id": ID }));
        assert_eq!(sent["query"], TARGET);

        assert_eq!(handler.execute(&approval, &files), Ok(()));
        assert_eq!(mock.log()[2..], [LOOKUP, GET, PATCH]);
        let want = json!({ "state": "closed", "state_reason": "not_planned" });
        assert_eq!(mock.sent(PATCH), want);
        mock.on(GET, 200, &closed(LOGIN, "not_planned"));
        assert_eq!(handler.readback(&approval), applied());
    }

    #[test]
    fn argument_table() {
        let (mock, handler, _) = setup("args");
        for (id, want) in [
            ("", "issue_format"),
            ("issue:", "issue_format"),
            (ID, "issue_format"),
            ("pr:R_1#2", "issue_format"),
            // 숫자 ID는 Jira 이슈라 지금처럼 거부한다
            ("issue:10042", "tracker_unsupported"),
        ] {
            assert_refused(&mock, &handler, &close(id), want);
            let undetermined = Observation::Undetermined(want.into());
            assert_eq!(handler.readback(&close(id)), undetermined);
        }
        assert!(mock.log().is_empty());
    }

    /// 이 실행기가 만든 이슈가 아니면 이슈를 읽지도 않는다.
    #[test]
    fn origin_table() {
        let (mock, known, approval) = setup("origin");
        let with = |param: &str, value: &str| {
            let mut created = created();
            let value = ParamValue::Text(value.into());
            created.params.insert(param.into(), value);
            created
        };
        let mut other_action = created();
        other_action.action = "open_pr".into();
        for (origins, want) in [
            (no_origins(), "origin_not_found"),
            (
                origins(&[(&created(), "example-org/example-repo#13")]),
                "origin_not_found",
            ),
            (origins(&[(&other_action, REF)]), "origin_not_found"),
            // 저장한 자리가 승인한 저장소가 아니다
            (
                origins(&[(&with("container", "example-org/other"), REF)]),
                "origin_ref",
            ),
            (
                origins(&[(&with("tracker", "jira"), REF)]),
                "tracker_unsupported",
            ),
        ] {
            assert_refused(&mock, &handler(&mock, origins), &approval, want);
        }
        // 다른 저장소로 옮긴 이슈
        mock.on(LOOKUP, 200, &place("example-org/moved"));
        assert_refused(&mock, &known, &approval, "origin_not_found");
        assert!(mock.log().iter().all(|l| l == LOOKUP));
    }

    #[test]
    fn unreadable_lookup_is_refused() {
        let (mock, handler, approval) = setup("lookup");
        for (body, want) in [
            // GraphQL은 오류도 HTTP 200으로 답한다
            (
                json!({ "data": { "node": null }, "errors": [{ "type": "NOT_FOUND" }] }),
                "graphql_error",
            ),
            (json!({ "data": { "node": null } }), "response_malformed"),
            (json!({ "data": { "node": {} } }), "response_malformed"),
            (json!({}), "response_malformed"),
            (place("example-org/../x"), "response_malformed"),
        ] {
            mock.on(LOOKUP, 200, &body);
            assert_refused(&mock, &handler, &approval, want);
        }
        assert!(mock.log().iter().all(|l| l == LOOKUP));
    }

    #[test]
    fn changed_issue_is_refused() {
        let (mock, handler, approval) = setup("changed");
        let marker = "x\n\n<!-- bot-guard proposal_id=prop-0009 -->";
        for (found, want) in [
            (issue(&[("node_id", json!("I_other"))]), "issue_changed"),
            (
                issue(&[("user", json!({ "login": "alice" }))]),
                "issue_changed",
            ),
            (issue(&[("user", Value::Null)]), "issue_changed"),
            (issue(&[("body", json!(marker))]), "issue_changed"),
            (issue(&[("body", Value::Null)]), "issue_changed"),
            (closed("alice", "completed"), "already_closed"),
        ] {
            mock.on(GET, 200, &found);
            assert_refused(&mock, &handler, &approval, want);
        }
        mock.on(GET, 404, &json!({}));
        assert_refused(&mock, &handler, &approval, "http_404");
    }

    #[test]
    fn readback_table() {
        let (mock, handler, approval) = setup("readback");
        let mismatch = |detail: &str| Observation::Mismatch {
            external_ref: REF.into(),
            detail: detail.into(),
        };
        let mut other_id = closed(LOGIN, "not_planned");
        other_id["node_id"] = json!("I_other");
        let mut nobody = closed(LOGIN, "not_planned");
        nobody["closed_by"] = Value::Null;
        for (found, want) in [
            // 닫았다고 답했는데 열려 있으면 성공이 아니다
            (issue(&[]), Observation::Absent),
            (closed(LOGIN, "not_planned"), applied()),
            (closed("alice", "not_planned"), mismatch("closed_by")),
            (nobody, mismatch("closed_by")),
            (closed(LOGIN, "completed"), mismatch("state_reason")),
            (other_id, mismatch("node_id")),
        ] {
            mock.on(GET, 200, &found);
            assert_eq!(handler.readback(&approval), want, "{found}");
        }
        mock.on(GET, 500, &json!({}));
        let undetermined = Observation::Undetermined("http_500".into());
        assert_eq!(handler.readback(&approval), undetermined);
    }

    #[test]
    fn forbidden_is_not_applied() {
        let (mock, handler, approval) = setup("403");
        mock.on(PATCH, 403, &json!({}));
        let refused = ExecuteError::NotApplied("http_403".into());
        let got = handler.execute(&approval, &Attachments::none());
        assert_eq!(got, Err(refused));
    }

    /// 응답을 잃은 닫기가 늦게 반영된다. 읽기 2번과 바꾸기 1번의 시간 제한 60초 동안은 기다린다.
    #[test]
    fn late_close_after_lost_response() {
        let (mock, handler, approval) = setup("late");
        mock.on(PATCH, 502, &json!({}));
        let lost = ExecuteError::Unclear("http_502".into());
        let got = handler.execute(&approval, &Attachments::none());
        assert_eq!(got, Err(lost));
        assert_eq!(mock.log(), [LOOKUP, GET, PATCH]);
        assert_settling(&handler, &approval, 60);

        mock.on(GET, 200, &closed(LOGIN, "not_planned"));
        assert_eq!(handler.readback(&approval), applied());
        assert_eq!(mock.log().iter().filter(|l| *l == PATCH).count(), 1);
    }
}
