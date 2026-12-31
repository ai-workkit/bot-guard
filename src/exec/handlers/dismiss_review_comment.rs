//! 게시기가 PR에 올린 리뷰를 숨기고 다시 읽어 확인한다.
//! 승인도 변경 요청도 아닌 의견 리뷰는 GitHub의 리뷰 철회(dismissal) 대상이 아니라 본문과 줄 댓글을 숨긴다.

use std::collections::BTreeMap;

use serde::Deserialize;
use serde::de::IgnoredAny;
use serde_json::{Value, json};

use super::github::{GitHub, Repository, User, text};
use super::{ExecuteError, Handler, Observation};
use crate::approval::Approval;
use crate::config::OntologyConfig;
use crate::exec::Now;
use crate::exec::attachments::Attachments;
use crate::exec::report::Ontology;

const PR_PREFIX: &str = "pr:";
/// 봇이 그 PR에 올린 리뷰인지를 서명하기 전에 `review_of_pr` 규칙으로 확인한 정의.
/// 그 규칙이 없는 옛 정의의 승인은 받지 않는다.
const VERSION: &str = "e2dcb7b972a77f8c";
/// `minimizedReason`은 요청의 `OUTDATED`와 달리 소문자로 돌아온다.
const REASON: &str = "outdated";
const REPOSITORY: &str = "query ReviewRepository($id: ID!) { \
    node(id: $id) { ... on Repository { nameWithOwner } } }";
const PARTS: &str = "query ReviewParts($id: ID!) { \
    node(id: $id) { ... on PullRequestReview { id isMinimized minimizedReason \
    comments(first: 100) { pageInfo { hasNextPage } \
    nodes { id isMinimized minimizedReason } } } } }";

pub(super) struct DismissReview {
    pub(super) github: GitHub,
    /// 리뷰를 올린 게시기의 계정.
    pub(super) publisher: String,
    /// 게시기의 실행 기록을 읽을 곳.
    pub(super) ontology: OntologyConfig,
    pub(super) now: Now,
}

#[derive(Deserialize)]
struct Review {
    node_id: String,
    user: Option<User>,
    state: String,
}

/// 게시기의 실행이 만든 리뷰. 원본은 온톨로지의 `Execution` 기록이다.
#[derive(Deserialize)]
struct Posted {
    review_id: String,
    action_type: String,
    pr: String,
    result: String,
}

/// 숨길 수 있는 글 하나. 리뷰 본문이거나 줄 댓글이다.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Part {
    id: String,
    is_minimized: bool,
    minimized_reason: Option<String>,
}

impl Part {
    /// 이 핸들러가 하는 것과 다른 이유로 숨겨져 있다.
    fn hidden_otherwise(&self) -> bool {
        self.is_minimized && self.minimized_reason.as_deref() != Some(REASON)
    }
}

#[derive(Deserialize)]
struct ReviewParts {
    #[serde(flatten)]
    review: Part,
    comments: Comments,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Comments {
    page_info: PageInfo,
    nodes: Vec<Part>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PageInfo {
    has_next_page: bool,
}

/// 부호와 앞자리 0이 없는 10진수. 요청의 주소에 들어간다.
fn is_number(s: &str) -> bool {
    (1..=20).contains(&s.len()) && !s.starts_with('0') && s.bytes().all(|b| b.is_ascii_digit())
}

/// 저장소의 node ID와 PR 번호.
fn pull(approval: &Approval) -> Result<(&str, &str), &'static str> {
    text(approval, "pr")
        .strip_prefix(PR_PREFIX)
        .and_then(|id| id.split_once('#'))
        .filter(|(repository, number)| !repository.is_empty() && is_number(number))
        .ok_or("pr_format")
}

/// 저장소의 node ID, PR 번호, 리뷰 번호.
fn arguments(approval: &Approval) -> Result<(&str, &str, &str), &'static str> {
    if approval.action_type_version != VERSION {
        return Err("version_unsupported");
    }
    let (repository, number) = pull(approval)?;
    let review_id = text(approval, "review_id");
    if !is_number(review_id) {
        return Err("review_id_format");
    }
    Ok((repository, number, review_id))
}

impl DismissReview {
    /// 승인한 리뷰가 게시기의 성공한 실행이 그 PR에 남긴 것인지 온톨로지의 기록과 견준다.
    fn check_origin(&self, approval: &Approval) -> Result<(), &'static str> {
        let (_, _, review_id) = arguments(approval)?;
        let posted: Posted = Ontology::open(&self.ontology)
            .ok()
            .and_then(|o| o.review(review_id, (self.now)()).ok())
            .ok_or("origin_unreadable")?
            .ok_or("origin_not_found")?;
        if posted.action_type != "post_review_comment"
            || posted.review_id != review_id
            || posted.pr != text(approval, "pr")
        {
            return Err("origin_ref");
        }
        if posted.result != "succeeded" {
            return Err("origin_not_found");
        }
        Ok(())
    }

    /// 승인한 리뷰의 본문과 줄 댓글. 게시기가 그 PR에 올린 의견 리뷰여야 한다.
    fn parts(&self, approval: &Approval) -> Result<Vec<Part>, String> {
        let (repository, number, review_id) = arguments(approval)?;
        let repo = self
            .github
            .node::<Repository>("ReviewRepository", REPOSITORY, repository)?
            .name()?;
        // 다른 PR의 리뷰면 404
        let review: Review = self
            .github
            .api
            .get(&format!("/repos/{repo}/pulls/{number}/reviews/{review_id}"))?;
        if review.user.is_none_or(|user| user.login != self.publisher) {
            return Err("review_author".into());
        }
        if review.state != "COMMENTED" {
            return Err("review_state".into());
        }
        let ReviewParts { review, comments } =
            self.github.node("ReviewParts", PARTS, &review.node_id)?;
        if comments.page_info.has_next_page {
            return Err("too_many_comments".into());
        }
        let mut parts = comments.nodes;
        parts.push(review);
        Ok(parts)
    }

    /// 아직 보이는 글의 node ID. 다른 이유로 숨긴 글이 있으면 사람이 다룬 리뷰로 보고 거부한다.
    fn visible(&self, approval: &Approval) -> Result<Vec<String>, String> {
        self.check_origin(approval)?;
        let parts = self.parts(approval)?;
        if parts.iter().any(Part::hidden_otherwise) {
            return Err("hidden_otherwise".into());
        }
        let shown = parts.into_iter().filter(|p| !p.is_minimized);
        let ids: Vec<String> = shown.map(|p| p.id).collect();
        if ids.is_empty() {
            return Err("already_hidden".into());
        }
        Ok(ids)
    }

    fn observe(&self, approval: &Approval) -> Result<Observation, String> {
        let parts = self.parts(approval)?;
        let external_ref = text(approval, "review_id").to_owned();
        Ok(if parts.iter().any(Part::hidden_otherwise) {
            Observation::Mismatch {
                external_ref,
                detail: "reason".into(),
            }
        } else if parts.iter().all(|p| p.is_minimized) {
            Observation::Applied { external_ref }
        } else {
            Observation::Absent
        })
    }
}

/// `count`개의 글을 한 요청으로 숨기는 문서. ID는 변수 `$i0`부터 넘긴다.
fn hide(count: usize) -> String {
    let variables: String = (0..count).map(|i| format!("$i{i}: ID! ")).collect();
    let field = |i| {
        format!(
            "h{i}: minimizeComment(input: {{ subjectId: $i{i}, classifier: OUTDATED }}) \
             {{ clientMutationId }} "
        )
    };
    let fields: String = (0..count).map(field).collect();
    format!("mutation HideReview({variables}) {{ {fields}}}")
}

impl Handler for DismissReview {
    fn check(&self, approval: &Approval, _: &Attachments) -> Result<(), String> {
        self.visible(approval)?;
        Ok(())
    }

    fn execute(&self, approval: &Approval, _: &Attachments) -> Result<(), ExecuteError> {
        let ids = self.visible(approval).map_err(ExecuteError::NotApplied)?;
        let variables: BTreeMap<String, Value> = ids
            .iter()
            .enumerate()
            .map(|(i, id)| (format!("i{i}"), json!(id)))
            .collect();
        // 응답에 errors가 있으면 앞의 일부만 숨겼을 수 있어 되읽기로 판정한다
        let IgnoredAny = self
            .github
            .graphql("HideReview", &hide(ids.len()), &json!(variables))?;
        Ok(())
    }

    fn readback(&self, approval: &Approval) -> Observation {
        self.observe(approval)
            .unwrap_or_else(Observation::Undetermined)
    }

    /// 읽기 4번과 바꾸기 1번의 시간 제한보다 길다.
    fn settle_secs(&self) -> i64 {
        120
    }
}

#[cfg(test)]
mod tests {
    use std::ops::Deref;
    use std::sync::Arc;

    use super::super::testing::{LOGIN, Mock, approval, assert_settling};
    use super::*;
    use crate::approval::ParamValue;
    use crate::config::GithubConfig;
    use crate::reqauth;

    const PUBLISHER: &str = "example-publisher[bot]";
    const LOOKUP: &str = "POST /graphql ReviewRepository";
    const REVIEW: &str = "GET /repos/example-org/example-repo/pulls/7/reviews/9001";
    const GET_PARTS: &str = "POST /graphql ReviewParts";
    const HIDE: &str = "POST /graphql HideReview";
    const RECORD: &str = "GET /v1/reviews/9001";
    const NOW: i64 = 1_800_000_010;

    /// GitHub와 온톨로지의 가짜 서버. 앞의 것은 그대로 쓰고 뒤의 것은 이름으로 부른다.
    struct Servers {
        github: Mock,
        ontology: Mock,
    }

    impl Deref for Servers {
        type Target = Mock;

        fn deref(&self) -> &Mock {
            &self.github
        }
    }

    /// 게시기가 올린 리뷰의 실행 기록.
    fn record() -> Value {
        json!({ "review_id": "9001", "action_type": "post_review_comment", "pr": "pr:R_fake#7", "result": "succeeded" })
    }

    fn dismissal() -> Approval {
        let params = json!({ "pr": "pr:R_fake#7", "review_id": "9001" });
        let mut approval = approval("dismiss_review_comment", params, &[]);
        approval.action_type_version = VERSION.into();
        approval
    }

    fn with(param: &str, value: &str) -> Approval {
        let mut approval = dismissal();
        let value = ParamValue::Text(value.into());
        approval.params.insert(param.into(), value);
        approval
    }

    fn review(login: &str, state: &str) -> Value {
        json!({ "id": 9001, "node_id": "PRR_9001", "user": { "login": login }, "state": state })
    }

    fn part(id: &str, reason: Option<&str>) -> Value {
        json!({ "id": id, "isMinimized": reason.is_some(), "minimizedReason": reason })
    }

    /// 리뷰 본문과 줄 댓글 두 개가 숨겨진 이유. 보이면 None.
    fn parts(reasons: [Option<&str>; 3]) -> Value {
        let mut node = part("PRR_9001", reasons[0]);
        node["comments"] = json!({
            "pageInfo": { "hasNextPage": false },
            "nodes": [part("PRRC_1", reasons[1]), part("PRRC_2", reasons[2])],
        });
        json!({ "data": { "node": node } })
    }

    const OUTDATED: Option<&str> = Some("outdated");

    fn setup(name: &str) -> (Servers, DismissReview) {
        let mock = Mock::new(&format!("dismiss-{name}"));
        let repository = json!({ "nameWithOwner": "example-org/example-repo" });
        mock.on(LOOKUP, 200, &json!({ "data": { "node": repository } }));
        mock.on(REVIEW, 200, &review(PUBLISHER, "COMMENTED"));
        mock.on(GET_PARTS, 200, &parts([None; 3]));
        mock.on(HIDE, 200, &json!({ "data": {} }));
        let github = GitHub::new(&GithubConfig {
            base_url: mock.base_url(),
            login: LOGIN.into(),
            token_file: mock.token_file(),
        });
        let ontology = Mock::new(&format!("dismiss-{name}-ontology"));
        ontology.on(RECORD, 200, &record());
        std::fs::write(ontology.token_file(), "0b".repeat(32)).unwrap();
        let handler = DismissReview {
            github,
            publisher: PUBLISHER.into(),
            ontology: OntologyConfig {
                base_url: ontology.base_url(),
                key_file: ontology.token_file(),
            },
            now: Arc::new(|| NOW),
        };
        let github = mock;
        (Servers { github, ontology }, handler)
    }

    fn applied() -> Observation {
        Observation::Applied {
            external_ref: "9001".into(),
        }
    }

    /// `check`와 `execute`가 같은 코드로 거부하고 아무것도 숨기지 않는다.
    fn assert_refused(mock: &Mock, handler: &DismissReview, approval: &Approval, want: &str) {
        let files = Attachments::none();
        assert_eq!(handler.check(approval, &files), Err(want.into()));
        let refused = ExecuteError::NotApplied(want.into());
        assert_eq!(handler.execute(approval, &files), Err(refused));
        assert!(!mock.log().iter().any(|l| l == HIDE), "{want}");
    }

    #[test]
    fn hides_and_reads_back() {
        let (mock, handler) = setup("ok");
        let (approval, files) = (dismissal(), Attachments::none());
        assert_eq!(handler.check(&approval, &files), Ok(()));
        assert_eq!(mock.log(), [LOOKUP, REVIEW, GET_PARTS]);
        assert_eq!(mock.sent(LOOKUP)["variables"], json!({ "id": "R_fake" }));
        let sent = mock.sent(GET_PARTS);
        assert_eq!(sent["variables"], json!({ "id": "PRR_9001" }));

        assert_eq!(handler.execute(&approval, &files), Ok(()));
        assert_eq!(mock.log()[3..], [LOOKUP, REVIEW, GET_PARTS, HIDE]);
        let sent = mock.sent(HIDE);
        let ids = json!({ "i0": "PRRC_1", "i1": "PRRC_2", "i2": "PRR_9001" });
        assert_eq!(sent["variables"], ids);
        let field = |i: usize| {
            format!(
                "h{i}: minimizeComment(input: {{ subjectId: $i{i}, classifier: OUTDATED }}) {{ clientMutationId }}"
            )
        };
        let query = format!(
            "mutation HideReview($i0: ID! $i1: ID! $i2: ID! ) {{ {} {} {} }}",
            field(0),
            field(1),
            field(2)
        );
        assert_eq!(sent["query"], query);

        mock.on(GET_PARTS, 200, &parts([OUTDATED; 3]));
        assert_eq!(handler.readback(&approval), applied());
    }

    /// 앞선 실행이 일부만 숨겼으면 나머지만 숨긴다.
    #[test]
    fn hides_only_visible_parts() {
        let (mock, handler) = setup("partial");
        mock.on(GET_PARTS, 200, &parts([OUTDATED, None, OUTDATED]));
        let got = handler.execute(&dismissal(), &Attachments::none());
        assert_eq!(got, Ok(()));
        assert_eq!(mock.sent(HIDE)["variables"], json!({ "i0": "PRRC_1" }));
        assert_eq!(handler.readback(&dismissal()), Observation::Absent);
    }

    #[test]
    fn argument_table() {
        let (mock, handler) = setup("args");
        let mut old = dismissal();
        old.action_type_version = "1eaf00b1826a0550".into();
        for (approval, want) in [
            (old, "version_unsupported"),
            (with("pr", "R_fake#7"), "pr_format"),
            (with("pr", "pr:#7"), "pr_format"),
            (with("pr", "pr:R_fake"), "pr_format"),
            (with("pr", "pr:R_fake#07"), "pr_format"),
            (with("pr", "pr:R_fake#7/files"), "pr_format"),
            (with("review_id", ""), "review_id_format"),
            (with("review_id", "9001/x"), "review_id_format"),
            (with("review_id", "PRR_9001"), "review_id_format"),
            (with("review_id", &"9".repeat(21)), "review_id_format"),
        ] {
            assert_refused(&mock, &handler, &approval, want);
            let undetermined = Observation::Undetermined(want.into());
            assert_eq!(handler.readback(&approval), undetermined);
        }
        assert!(mock.log().is_empty());
    }

    /// 핸들러가 받는 버전은 고정한 정의에 있고 `review_of_pr` 규칙을 가진다.
    #[test]
    fn version_has_review_rule() {
        let defs: Vec<Value> =
            serde_json::from_str(include_str!("../../../defs/actions.json")).unwrap();
        let mut found = defs.iter().filter(|d| d["version"] == VERSION);
        let def = found.next().unwrap();
        assert_eq!(def["id"], "dismiss_review_comment");
        let rule = &def["validation"][0];
        assert_eq!(rule["rule"]["name"], "review_of_pr");
        assert_eq!(rule["stages"], json!(["propose", "sign"]));
    }

    /// 게시기가 그 PR에 올린 의견 리뷰가 아니면 거부한다.
    #[test]
    fn review_table() {
        let (mock, handler) = setup("review");
        let mut ghost = review(PUBLISHER, "COMMENTED");
        ghost["user"] = Value::Null;
        for (found, want) in [
            (review("alice", "COMMENTED"), "review_author"),
            // 이 실행기의 계정이 쓴 리뷰도 게시기의 것이 아니다
            (review(LOGIN, "COMMENTED"), "review_author"),
            (ghost, "review_author"),
            (review(PUBLISHER, "APPROVED"), "review_state"),
            (review(PUBLISHER, "CHANGES_REQUESTED"), "review_state"),
            (review(PUBLISHER, "DISMISSED"), "review_state"),
        ] {
            mock.on(REVIEW, 200, &found);
            assert_refused(&mock, &handler, &dismissal(), want);
        }
        // 게시기의 기록과 달리 GitHub에서는 다른 PR의 리뷰
        let mut elsewhere = record();
        elsewhere["pr"] = json!("pr:R_fake#8");
        mock.ontology.on(RECORD, 200, &elsewhere);
        assert_refused(&mock, &handler, &with("pr", "pr:R_fake#8"), "http_404");
        mock.ontology.on(RECORD, 200, &record());
        mock.on(LOOKUP, 200, &json!({ "data": { "node": {} } }));
        assert_refused(&mock, &handler, &dismissal(), "response_malformed");
    }

    /// 게시기의 기록이 승인한 리뷰의 것이 아니거나 읽을 수 없으면 GitHub를 부르지 않고 거부한다.
    #[test]
    fn publisher_record_table() {
        let (mock, handler) = setup("record");
        let changed = |field: &str, value: Value| {
            let mut record = record();
            record[field] = value;
            record
        };
        let mut short = record();
        short.as_object_mut().unwrap().remove("result");
        for (status, answer, want) in [
            (200, changed("review_id", json!("9002")), "origin_ref"),
            (200, changed("pr", json!("pr:R_fake#8")), "origin_ref"),
            (200, changed("pr", json!("pr:R_other#7")), "origin_ref"),
            (200, changed("action_type", json!("open_pr")), "origin_ref"),
            (200, changed("result", json!("failed")), "origin_not_found"),
            (404, json!({ "code": "unknown_review" }), "origin_not_found"),
            // 이 API가 없는 온톨로지나 프록시의 404
            (404, json!({}), "origin_unreadable"),
            (200, json!({}), "origin_unreadable"),
            (200, short, "origin_unreadable"),
            (200, changed("pr", Value::Null), "origin_unreadable"),
            (202, record(), "origin_unreadable"),
            (401, json!({ "code": "unauthorized" }), "origin_unreadable"),
            (
                409,
                json!({ "code": "ambiguous_review" }),
                "origin_unreadable",
            ),
            (
                503,
                json!({ "code": "review_unavailable" }),
                "origin_unreadable",
            ),
        ] {
            mock.ontology.on(RECORD, status, &answer);
            assert_refused(&mock, &handler, &dismissal(), want);
        }
        std::fs::remove_file(mock.ontology.token_file()).unwrap();
        assert_refused(&mock, &handler, &dismissal(), "origin_unreadable");
        assert!(mock.log().is_empty());
    }

    /// `check`와 `execute`가 저마다 서명한 요청으로 묻고, 숨긴 뒤의 되읽기는 묻지 않는다.
    #[test]
    fn publisher_record_is_asked_before_hiding() {
        let (mock, handler) = setup("asked");
        let (approval, files) = (dismissal(), Attachments::none());
        assert_eq!(handler.check(&approval, &files), Ok(()));
        assert_eq!(handler.execute(&approval, &files), Ok(()));
        assert_eq!(mock.ontology.log(), [RECORD, RECORD]);
        for request in mock.ontology.raw_requests() {
            assert!(request.body.is_empty());
            let uri = "/v1/reviews/9001";
            for (name, want) in reqauth::headers(&[0x0b; 32], "guard", NOW, "GET", uri, b"") {
                assert_eq!(request.headers[name].to_str().unwrap(), want);
            }
        }

        mock.ontology.on(RECORD, 503, &json!({}));
        mock.on(GET_PARTS, 200, &parts([OUTDATED; 3]));
        assert_eq!(handler.readback(&approval), applied());
    }

    #[test]
    fn hidden_state_table() {
        let (mock, handler) = setup("hidden");
        let mut long = parts([None; 3]);
        long["data"]["node"]["comments"]["pageInfo"]["hasNextPage"] = json!(true);
        let errors = json!({ "data": { "node": null }, "errors": [{ "message": "x" }] });
        for (found, want) in [
            (parts([OUTDATED; 3]), "already_hidden"),
            (parts([None, Some("spam"), None]), "hidden_otherwise"),
            (parts([Some("spam"); 3]), "hidden_otherwise"),
            (long, "too_many_comments"),
            (errors, "graphql_error"),
        ] {
            mock.on(GET_PARTS, 200, &found);
            assert_refused(&mock, &handler, &dismissal(), want);
        }
    }

    #[test]
    fn readback_table() {
        let (mock, handler) = setup("readback");
        let mismatch = Observation::Mismatch {
            external_ref: "9001".into(),
            detail: "reason".into(),
        };
        for (found, want) in [
            // 숨겼다고 답했는데 하나라도 보이면 성공이 아니다
            (parts([None; 3]), Observation::Absent),
            (parts([None, OUTDATED, OUTDATED]), Observation::Absent),
            (parts([OUTDATED, OUTDATED, None]), Observation::Absent),
            (parts([OUTDATED; 3]), applied()),
            (parts([OUTDATED, Some("resolved"), OUTDATED]), mismatch),
        ] {
            mock.on(GET_PARTS, 200, &found);
            assert_eq!(handler.readback(&dismissal()), want, "{found}");
        }
        for (request, status) in [(GET_PARTS, 500), (REVIEW, 404), (LOOKUP, 401)] {
            mock.on(request, status, &json!({}));
            let undetermined = Observation::Undetermined(format!("http_{status}"));
            assert_eq!(handler.readback(&dismissal()), undetermined);
        }
    }

    /// 응답의 `errors`는 앞의 일부가 숨겨졌을 수 있어 적용되지 않았다고 적지 않는다.
    #[test]
    fn mutation_errors_are_unclear() {
        let (mock, handler) = setup("errors");
        let files = Attachments::none();
        let errors = json!({ "data": { "h0": {}, "h1": null }, "errors": [{ "message": "x" }] });
        mock.on(HIDE, 200, &errors);
        let unclear = ExecuteError::Unclear("graphql_error".into());
        assert_eq!(handler.execute(&dismissal(), &files), Err(unclear));
        mock.on(HIDE, 403, &json!({}));
        let refused = ExecuteError::NotApplied("http_403".into());
        assert_eq!(handler.execute(&dismissal(), &files), Err(refused));
    }

    /// 응답을 잃은 숨기기가 늦게 반영된다. 읽기 3번과 바꾸기 1번의 시간 제한 80초 동안은 기다린다.
    #[test]
    fn late_hide_after_lost_response() {
        let (mock, handler) = setup("late");
        mock.on(HIDE, 502, &json!({}));
        let lost = ExecuteError::Unclear("http_502".into());
        let got = handler.execute(&dismissal(), &Attachments::none());
        assert_eq!(got, Err(lost));
        assert_eq!(mock.log().len(), 4);
        assert_settling(&handler, &dismissal(), 80);

        mock.on(GET_PARTS, 200, &parts([OUTDATED; 3]));
        assert_eq!(handler.readback(&dismissal()), applied());
        assert_eq!(mock.log().iter().filter(|l| *l == HIDE).count(), 1);
    }
}
