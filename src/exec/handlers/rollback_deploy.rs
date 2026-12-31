//! `promote_deploy`가 바꾼 digest 한 줄을 그 승격 바로 앞의 값으로 되돌리는 커밋을 올린다.

use std::sync::Arc;

use super::github::text;
use super::promote_deploy::{Change, PromoteDeploy};
use super::{ExecuteError, Handler, Observation};
use crate::approval::Approval;
use crate::exec::attachments::Attachments;
use crate::exec::{Origin, Origins};

pub(super) struct RollbackDeploy {
    pub(super) deploy: PromoteDeploy,
    pub(super) origins: Arc<dyn Origins>,
}

impl RollbackDeploy {
    fn read<'a>(&'a self, approval: &'a Approval) -> Result<Change<'a>, &'static str> {
        self.deploy.change(approval, text(approval, "env"))
    }

    /// 승인한 커밋에 있는 digest를 올린 승격. 승인한 digest는 그 승격 바로 앞의 값이어야 한다.
    fn origin(&self, approval: &Approval, change: &Change) -> Result<Origin, String> {
        let file = change.file;
        let (content, range) = self.deploy.config_at(file, &approval.bound_sha)?;
        let current = &content[range];
        let origin = self
            .origins
            .by_target("promote_deploy", &file.service)?
            .into_iter()
            .find(|o| {
                text(&o.approval, "to_env") == file.env
                    && text(&o.approval, "image_digest") == current
            })
            .ok_or("origin_not_found")?;
        match self.deploy.observe(&origin.approval)? {
            Observation::Applied { external_ref } if external_ref == origin.external_ref => {}
            _ => return Err("promotion_changed".into()),
        }
        let (before, range) = self.deploy.config_at(file, &origin.approval.bound_sha)?;
        if before[range] != *change.digest {
            return Err("not_previous_digest".into());
        }
        Ok(origin)
    }
}

impl Handler for RollbackDeploy {
    fn check(&self, approval: &Approval, _: &Attachments) -> Result<(), String> {
        let change = self.read(approval)?;
        self.deploy.check_change(approval, &change)?;
        self.origin(approval, &change)?;
        Ok(())
    }

    fn execute(&self, approval: &Approval, _: &Attachments) -> Result<(), ExecuteError> {
        let commit = || {
            let change = self.read(approval)?;
            let origin = self.origin(approval, &change)?;
            let trailer = format!("Bot-Guard-Reverts: {}", origin.approval.proposal_id);
            self.deploy
                .commit_change(approval, &change, "이미지 되돌림", &trailer)
        };
        let commit = commit().map_err(ExecuteError::NotApplied)?;
        self.deploy.publish(&commit)
    }

    fn readback(&self, approval: &Approval) -> Observation {
        let observe = || self.deploy.observe_change(approval, &self.read(approval)?);
        observe().unwrap_or_else(Observation::Undetermined)
    }

    /// 읽기 8번과 바꾸기 3번의 시간 제한보다 길다.
    fn settle_secs(&self) -> i64 {
        300
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};
    use wiremock::ResponseTemplate;

    use super::super::github::GitHub;
    use super::super::testing::{
        APPROVED_AT, LOGIN, Mock, approval, assert_settling, no_origins, origins,
    };
    use super::*;
    use crate::approval::ParamValue;
    use crate::config::{GithubConfig, PromoteConfig, PromoteFile};

    const REPO: &str = "example-org/example-config";
    const PATH: &str = "apps/checkout/prod.yaml";
    const PREFIX: &str = "digest: sha256:";
    /// 승격 전, 승격 뒤, 배포한 적 없는 digest.
    const OLD: &str = "00000000000000000000000000000000000000000000000000000000000000aa";
    const NEW: &str = "00000000000000000000000000000000000000000000000000000000000000bb";
    const NEVER: &str = "00000000000000000000000000000000000000000000000000000000000000cc";

    /// 승격의 부모와 커밋, 되돌리기를 승인한 head와 새 커밋.
    const BEFORE: &str = "1111111111111111111111111111111111111111";
    const PROMOTED: &str = "2222222222222222222222222222222222222222";
    const HEAD: &str = "3333333333333333333333333333333333333333";
    const ROLLED: &str = "4444444444444444444444444444444444444444";
    const TREE: &str = "5555555555555555555555555555555555555555";
    const OTHER: &str = "6666666666666666666666666666666666666666";
    const REF: &str = "example-org/example-config@2222222222222222222222222222222222222222";

    const GET_HEAD: &str = "GET /repos/example-org/example-config/git/ref/heads/main";
    const POST_TREE: &str = "POST /repos/example-org/example-config/git/trees";
    const POST_COMMIT: &str = "POST /repos/example-org/example-config/git/commits";
    const PATCH_REF: &str = "PATCH /repos/example-org/example-config/git/refs/heads/main";
    const MESSAGE: &str = "service:checkout prod 이미지 되돌림\n\nBot-Guard-Proposal: prop-0001\nBot-Guard-Reverts: prop-0000";

    fn commits(since: &str) -> String {
        format!(
            "GET /repos/{REPO}/commits?sha=main&path=apps%2Fcheckout%2Fprod.yaml&since=2027-01-15T{since}%3A00Z&per_page=100"
        )
    }

    /// 원래 승격은 07:00, 되돌리기는 08:00에 승인했다. 목록은 300초 앞부터 읽는다.
    fn origin_commits() -> String {
        commits("06%3A55")
    }

    fn rollback_commits() -> String {
        commits("07%3A55")
    }

    fn file_at(commit: &str) -> String {
        format!("GET /repos/{REPO}/contents/{PATH}?ref={commit}")
    }

    fn detail(commit: &str) -> String {
        format!("GET /repos/{REPO}/commits/{commit}")
    }

    fn config_with(digest: &str, note: &str) -> String {
        format!("# {note}\r\nname: checkout\n{PREFIX}{digest}\nend: 1")
    }

    fn raw(mock: &Mock, request: &str, content: &str) {
        mock.respond(request, ResponseTemplate::new(200).set_body_string(content));
    }

    fn head_at(mock: &Mock, sha: &str) {
        mock.on(GET_HEAD, 200, &json!({ "object": { "sha": sha } }));
    }

    fn listed(sha: &str, message: &str) -> Value {
        json!({ "sha": sha, "commit": { "message": message }, "parents": [] })
    }

    fn one_line(parent: &str) -> Value {
        let file = json!({ "filename": PATH, "additions": 1, "deletions": 1 });
        json!({ "parents": [{ "sha": parent }], "files": [file] })
    }

    /// `prop-0000`으로 `OLD`에서 `NEW`로 올린 원래 승격.
    fn promotion() -> Approval {
        let params = json!({
            "service": "service:checkout", "from_env": "staging", "to_env": "prod",
            "image_digest": NEW, "check_run": "check:1", "notes": "notes.md",
        });
        let mut promotion = approval("promote_deploy", params, &[]);
        promotion.proposal_id = "prop-0000".into();
        promotion.target = "service:checkout".into();
        promotion.bound_sha = BEFORE.into();
        promotion.approved_at = APPROVED_AT - 3600;
        promotion
    }

    fn rollback() -> Approval {
        let params = json!({
            "service": "service:checkout", "env": "prod", "image_digest": OLD,
        });
        let mut rollback = approval("rollback_deploy", params, &[]);
        rollback.target = "service:checkout".into();
        rollback.bound_sha = HEAD.into();
        rollback
    }

    fn with(param: &str, value: &str) -> Approval {
        let mut approval = rollback();
        let value = ParamValue::Text(value.into());
        approval.params.insert(param.into(), value);
        approval
    }

    fn handler(mock: &Mock, origins: Arc<dyn Origins>) -> RollbackDeploy {
        let github = GithubConfig {
            base_url: mock.base_url(),
            login: LOGIN.into(),
            token_file: mock.token_file(),
        };
        let file = |env: &str| PromoteFile {
            service: "service:checkout".into(),
            env: env.into(),
            path: PATH.into(),
            line_prefix: PREFIX.into(),
        };
        RollbackDeploy {
            deploy: PromoteDeploy {
                github: GitHub::new(&github),
                config: PromoteConfig {
                    repo: REPO.into(),
                    branch: "main".into(),
                    files: vec![file("staging"), file("prod")],
                },
            },
            origins,
        }
    }

    /// 승격 뒤 다른 변경이 하나 더 올라간 설정 저장소. 되돌리기의 응답도 모두 있다.
    fn setup(name: &str) -> (Mock, RollbackDeploy) {
        let mock = Mock::new(&format!("rollback-{name}"));
        head_at(&mock, HEAD);
        let entry = json!({ "path": PATH, "mode": "100644", "type": "blob" });
        let tree = format!("GET /repos/{REPO}/git/trees/{HEAD}?recursive=1");
        mock.on(&tree, 200, &json!({ "truncated": false, "tree": [entry] }));
        raw(&mock, &file_at(BEFORE), &config_with(OLD, "처음"));
        raw(&mock, &file_at(PROMOTED), &config_with(NEW, "처음"));
        raw(&mock, &file_at(HEAD), &config_with(NEW, "나중"));
        raw(&mock, &file_at(ROLLED), &config_with(OLD, "나중"));
        let promoted = listed(PROMOTED, "x\n\nBot-Guard-Proposal: prop-0000");
        mock.on(&origin_commits(), 200, &json!([promoted]));
        mock.on(&detail(PROMOTED), 200, &one_line(BEFORE));

        let parent = format!("GET /repos/{REPO}/git/commits/{HEAD}");
        mock.on(&parent, 200, &json!({ "tree": { "sha": TREE } }));
        mock.on(POST_TREE, 201, &json!({ "sha": TREE }));
        mock.on(POST_COMMIT, 201, &json!({ "sha": ROLLED }));
        mock.on(PATCH_REF, 200, &json!({}));
        mock.on(
            &rollback_commits(),
            200,
            &json!([listed(ROLLED, MESSAGE), promoted]),
        );
        mock.on(&detail(ROLLED), 200, &one_line(HEAD));
        let handler = handler(&mock, origins(&[(&promotion(), REF)]));
        (mock, handler)
    }

    fn applied() -> Observation {
        Observation::Applied {
            external_ref: format!("{REPO}@{ROLLED}"),
        }
    }

    fn not_applied(code: &str) -> Result<(), ExecuteError> {
        Err(ExecuteError::NotApplied(code.into()))
    }

    fn is_read_only(mock: &Mock) -> bool {
        mock.log().iter().all(|l| l.starts_with("GET "))
    }

    /// `check`와 `execute`가 같은 코드로 거부하고 바꾸는 요청을 보내지 않는다.
    fn assert_refused(mock: &Mock, handler: &RollbackDeploy, approval: &Approval, want: &str) {
        let files = Attachments::none();
        assert_eq!(handler.check(approval, &files), Err(want.into()));
        assert_eq!(handler.execute(approval, &files), not_applied(want));
        assert!(is_read_only(mock), "{want}");
    }

    #[test]
    fn rolls_back_and_reads_back() {
        let (mock, handler) = setup("ok");
        let (approval, files) = (rollback(), Attachments::none());
        assert_eq!(handler.check(&approval, &files), Ok(()));
        assert!(is_read_only(&mock));
        assert_eq!(handler.execute(&approval, &files), Ok(()));
        assert_eq!(handler.readback(&approval), applied());

        // 승격 뒤에 들어온 다른 변경은 그대로 두고 digest만 되돌린다
        let entry = json!({
            "path": PATH, "mode": "100644", "type": "blob", "content": config_with(OLD, "나중"),
        });
        let tree = json!({ "base_tree": TREE, "tree": [entry] });
        assert_eq!(mock.sent(POST_TREE), tree);
        let commit = json!({ "message": MESSAGE, "tree": TREE, "parents": [HEAD] });
        assert_eq!(mock.sent(POST_COMMIT), commit);
        let update = json!({ "sha": ROLLED, "force": false });
        assert_eq!(mock.sent(PATCH_REF), update);
    }

    #[test]
    fn argument_table() {
        let (mock, handler) = setup("args");
        let mut spaced = rollback();
        spaced.proposal_id = "a\nb".into();
        for (approval, want) in [
            (spaced, "proposal_id_unsupported"),
            (with("image_digest", &OLD[..40]), "digest_format"),
            (with("service", "service:other"), "service_not_listed"),
            (with("env", "qa"), "service_not_listed"),
            (with("env", ""), "service_not_listed"),
        ] {
            assert_refused(&mock, &handler, &approval, want);
            let undetermined = Observation::Undetermined(want.into());
            assert_eq!(handler.readback(&approval), undetermined);
        }
        assert!(mock.log().is_empty());
    }

    #[test]
    fn origin_table() {
        let (mock, _) = setup("origin");
        let changed = |param: &str, value: &str| {
            let mut promotion = promotion();
            let value = ParamValue::Text(value.into());
            promotion.params.insert(param.into(), value);
            promotion
        };
        let mut other_service = promotion();
        other_service.target = "service:other".into();
        let mut other_action = promotion();
        other_action.action = "rollback_deploy".into();
        let other_ref = format!("{REPO}@{OTHER}");
        for (origins, want) in [
            (no_origins(), "origin_not_found"),
            (origins(&[(&other_service, REF)]), "origin_not_found"),
            (origins(&[(&other_action, REF)]), "origin_not_found"),
            // 다른 환경의 승격, 지금 값을 올리지 않은 승격은 근거가 아니다
            (
                origins(&[(&changed("to_env", "staging"), REF)]),
                "origin_not_found",
            ),
            (
                origins(&[(&changed("image_digest", OLD), REF)]),
                "origin_not_found",
            ),
            (origins(&[(&promotion(), &other_ref)]), "promotion_changed"),
            (origins(&[(&promotion(), "")]), "promotion_changed"),
        ] {
            let handler = handler(&mock, origins);
            assert_refused(&mock, &handler, &rollback(), want);
        }
    }

    /// 같은 digest를 두 번 올렸으면 나중 승격 바로 앞의 값으로만 되돌린다.
    #[test]
    fn newest_promotion_is_origin() {
        let (mock, _) = setup("newest");
        let mut older = promotion();
        older.proposal_id = "prop-old".into();
        older.bound_sha = OTHER.into();
        raw(&mock, &file_at(OTHER), &config_with(NEVER, "아주 처음"));
        let handler = handler(&mock, origins(&[(&promotion(), REF), (&older, REF)]));
        let files = Attachments::none();
        assert_eq!(handler.check(&rollback(), &files), Ok(()));
        let wrong = with("image_digest", NEVER);
        assert_refused(&mock, &handler, &wrong, "not_previous_digest");
    }

    #[test]
    fn digest_must_be_previous_value() {
        let (mock, handler) = setup("digest");
        for (digest, want) in [(NEVER, "not_previous_digest"), (NEW, "already_current")] {
            let approval = with("image_digest", digest);
            let got = handler.check(&approval, &Attachments::none());
            assert_eq!(got, Err(want.into()));
            let got = handler.execute(&approval, &Attachments::none());
            // 지금 값으로 되돌리는 승인은 승격 바로 앞의 값도 아니다
            assert_eq!(got, not_applied("not_previous_digest"));
        }
        assert!(is_read_only(&mock));
    }

    /// 사람이 고친 값은 이 실행기가 올린 것이 아니므로 되돌리지 않는다.
    #[test]
    fn value_not_promoted_here_is_refused() {
        let (mock, handler) = setup("edited");
        raw(&mock, &file_at(HEAD), &config_with(NEVER, "나중"));
        assert_refused(&mock, &handler, &rollback(), "origin_not_found");
        raw(&mock, &file_at(HEAD), "name: checkout\n");
        assert_refused(&mock, &handler, &rollback(), "config_line");
    }

    /// 승격 커밋이 브랜치에 없거나 승인한 내용과 다르면 근거로 쓰지 않는다.
    #[test]
    fn origin_commit_is_checked_again() {
        let (mock, handler) = setup("commit");
        mock.on(&detail(PROMOTED), 200, &one_line(OTHER));
        assert_refused(&mock, &handler, &rollback(), "promotion_changed");
        mock.on(&detail(PROMOTED), 200, &one_line(BEFORE));
        raw(&mock, &file_at(PROMOTED), &config_with(NEVER, "처음"));
        assert_refused(&mock, &handler, &rollback(), "promotion_changed");
        mock.on(&origin_commits(), 200, &json!([listed(OTHER, "다른 변경")]));
        assert_refused(&mock, &handler, &rollback(), "promotion_changed");
        mock.on(&origin_commits(), 503, &json!({}));
        assert_refused(&mock, &handler, &rollback(), "http_503");
    }

    #[test]
    fn moved_head_is_refused() {
        let (mock, handler) = setup("head");
        let (approval, files) = (rollback(), Attachments::none());
        assert_eq!(handler.check(&approval, &files), Ok(()));
        head_at(&mock, OTHER);
        assert_refused(&mock, &handler, &approval, "head_moved");

        // head를 확인한 뒤에 다른 커밋이 올라가면 GitHub가 거부한다
        head_at(&mock, HEAD);
        mock.on(PATCH_REF, 422, &json!({}));
        mock.on(&rollback_commits(), 200, &json!([]));
        assert_eq!(handler.execute(&approval, &files), not_applied("http_422"));
        assert_eq!(handler.readback(&approval), Observation::Absent);
    }

    #[test]
    fn readback_mismatch_table() {
        let (mock, handler) = setup("mismatch");
        let mismatch = |detail: &str| Observation::Mismatch {
            external_ref: format!("{REPO}@{ROLLED}"),
            detail: detail.into(),
        };
        raw(&mock, &file_at(ROLLED), &config_with(NEW, "나중"));
        assert_eq!(handler.readback(&rollback()), mismatch("value"));
        mock.on(&detail(ROLLED), 200, &one_line(OTHER));
        assert_eq!(handler.readback(&rollback()), mismatch("parent"));
        let twice = json!([listed(OTHER, MESSAGE), listed(ROLLED, MESSAGE)]);
        mock.on(&rollback_commits(), 200, &twice);
        assert_eq!(handler.readback(&rollback()), mismatch("duplicate"));
        mock.on(&rollback_commits(), 500, &json!({}));
        let undetermined = Observation::Undetermined("http_500".into());
        assert_eq!(handler.readback(&rollback()), undetermined);
    }

    /// 브랜치를 옮긴 응답을 잃는다. 읽기 8번과 바꾸기 3번의 시간 제한 220초 동안은 기다린다.
    #[test]
    fn late_ref_update_after_lost_response() {
        let (mock, handler) = setup("late");
        mock.on(PATCH_REF, 502, &json!({}));
        mock.on(&rollback_commits(), 200, &json!([]));
        let lost = ExecuteError::Unclear("http_502".into());
        let got = handler.execute(&rollback(), &Attachments::none());
        assert_eq!(got, Err(lost));
        assert_eq!(mock.log().len(), 11);
        assert_settling(&handler, &rollback(), 220);

        mock.on(&rollback_commits(), 200, &json!([listed(ROLLED, MESSAGE)]));
        assert_eq!(handler.readback(&rollback()), applied());
        let patches = mock.log().iter().filter(|l| *l == PATCH_REF).count();
        assert_eq!(patches, 1);
    }
}
