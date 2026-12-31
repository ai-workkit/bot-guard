//! `mute_alert`가 넣은 음소거 하나를 끝 시각 전에 만료시키고 다시 읽어 확인한다.

use std::sync::Arc;

use jiff::Timestamp;

use super::github::text;
use super::mute_alert::{Mute, MuteAlert, Silence, State, is_uuid};
use super::{ExecuteError, Handler, Observation};
use crate::approval::Approval;
use crate::exec::attachments::Attachments;
use crate::exec::{Origin, Origins};

pub(super) struct UnmuteAlert {
    pub(super) mute: MuteAlert,
    pub(super) origins: Arc<dyn Origins>,
}

/// Alertmanager가 준 끝 시각.
fn ends_at(silence: &Silence) -> Result<Timestamp, &'static str> {
    silence.ends_at.parse().map_err(|_| "response_malformed")
}

impl UnmuteAlert {
    /// 원래 실행과 그 음소거의 경로. 승인 팀은 `alert`로 정하므로 그 알림에 건 음소거인지 본다.
    fn origin(&self, approval: &Approval) -> Result<(Origin, String), &'static str> {
        let proposal_id = text(approval, "mute")
            .strip_prefix("mute:")
            .ok_or("mute_format")?;
        let origin = self.origins.by_proposal("mute_alert", proposal_id)?;
        if text(&origin.approval, "alert") != text(approval, "alert") {
            return Err("other_alert");
        }
        let id = origin.external_ref.strip_prefix("silence:");
        let id = id.filter(|id| is_uuid(id)).ok_or("origin_ref")?;
        let path = format!("/api/v2/silence/{id}");
        Ok((origin, path))
    }

    /// 지금 풀어도 되는 음소거의 경로.
    fn ready(&self, approval: &Approval) -> Result<String, String> {
        let (origin, path) = self.origin(approval)?;
        let mute = Mute::read(&origin.approval)?;
        let silence: Silence = self.mute.api.get(&path)?;
        if silence.status.state == State::Expired {
            return Err("mute_ended".into());
        }
        let same = mute.wrote(&silence)
            && mute.matchers_match(&silence.matchers)
            && ends_at(&silence)? == mute.ends_at;
        if !same {
            return Err("mute_changed".into());
        }
        Ok(path)
    }

    fn observe(&self, approval: &Approval) -> Result<Observation, String> {
        let (origin, path) = self.origin(approval)?;
        let mute = Mute::read(&origin.approval)?;
        let silence: Silence = self.mute.api.get(&path)?;
        let ends_at = ends_at(&silence)?;
        let expired = silence.status.state == State::Expired;
        let detail = if !mute.wrote(&silence) {
            "author"
        } else if !mute.matchers_match(&silence.matchers) {
            "matchers"
        } else if ends_at > mute.ends_at {
            "ends_at"
        } else if ends_at == mute.ends_at {
            return if expired {
                // 풀지 않아도 끝났을 음소거라 이 실행의 결과인지 알 수 없다
                Err("ended_before_readback".into())
            } else {
                Ok(Observation::Absent)
            };
        } else if expired {
            return Ok(Observation::Applied {
                external_ref: origin.external_ref,
            });
        } else {
            // 끝 시각은 당겨졌고 읽은 서버의 시계가 아직 그 전이다. 다음 되읽기가 확정한다
            return Err("not_ended".into());
        };
        Ok(Observation::Mismatch {
            external_ref: origin.external_ref,
            detail: detail.into(),
        })
    }
}

impl Handler for UnmuteAlert {
    fn check(&self, approval: &Approval, _: &Attachments) -> Result<(), String> {
        self.ready(approval)?;
        Ok(())
    }

    fn execute(&self, approval: &Approval, _: &Attachments) -> Result<(), ExecuteError> {
        let path = self.ready(approval).map_err(ExecuteError::NotApplied)?;
        self.mute.api.delete(&path)?;
        Ok(())
    }

    fn readback(&self, approval: &Approval) -> Observation {
        self.observe(approval)
            .unwrap_or_else(Observation::Undetermined)
    }

    /// 읽기 한 번과 지우기 한 번의 시간 제한보다 길다.
    fn settle_secs(&self) -> i64 {
        60
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};
    use wiremock::ResponseTemplate;

    use super::super::testing::{
        APPROVED_AT, Mock, approval, assert_settling, no_origins, origins,
    };
    use super::*;
    use crate::config::{AlertmanagerAuth, AlertmanagerConfig};
    use crate::exec::Now;

    const ID: &str = "0f5e8a1c-1b2d-4c3e-9f40-a1b2c3d4e5f6";
    const REF: &str = "silence:0f5e8a1c-1b2d-4c3e-9f40-a1b2c3d4e5f6";
    const GET: &str = "GET /api/v2/silence/0f5e8a1c-1b2d-4c3e-9f40-a1b2c3d4e5f6";
    const DELETE: &str = "DELETE /api/v2/silence/0f5e8a1c-1b2d-4c3e-9f40-a1b2c3d4e5f6";

    /// `prop-0000`으로 실행한 원래 음소거. 끝은 2027-01-15T10:00:00Z.
    fn mute() -> Approval {
        let params = json!({
            "alert": "alert:1", "matchers": ["alertname=HighLatency"],
            "duration": 7200, "reason": "배포 중 지연 알림",
        });
        let mut mute = approval("mute_alert", params, &[]);
        mute.proposal_id = "prop-0000".into();
        mute
    }

    fn unmute(alert: &str, mute: &str) -> Approval {
        let params = json!({ "alert": alert, "mute": mute });
        approval("unmute_alert", params, &[])
    }

    fn handler_with(mock: &Mock, origins: Arc<dyn Origins>) -> UnmuteAlert {
        let cfg = AlertmanagerConfig {
            base_url: mock.base_url(),
            auth: AlertmanagerAuth::TokenFile,
            token_file: Some(mock.token_file()),
        };
        let now: Now = Arc::new(|| APPROVED_AT + 10);
        UnmuteAlert {
            mute: MuteAlert::new(&cfg, &now),
            origins,
        }
    }

    fn handler(mock: &Mock) -> UnmuteAlert {
        handler_with(mock, origins(&[(&mute(), REF)]))
    }

    fn silence() -> Value {
        json!({
            "id": ID, "status": { "state": "active" }, "updatedAt": "2027-01-15T08:00:10.123Z",
            "matchers": [
                { "name": "alertname", "value": "HighLatency", "isRegex": false, "isEqual": true },
            ],
            "startsAt": "2027-01-15T08:00:10.123Z", "endsAt": "2027-01-15T10:00:00.000Z",
            "createdBy": "bot-guard",
            "comment": "배포 중 지연 알림\n\nbot-guard proposal_id=prop-0000",
        })
    }

    fn with(changes: &[(&str, Value)]) -> Value {
        let mut silence = silence();
        for (field, value) in changes {
            silence[field] = value.clone();
        }
        silence
    }

    fn expired_at(ends_at: &str) -> Value {
        with(&[
            ("status", json!({ "state": "expired" })),
            ("endsAt", json!(ends_at)),
        ])
    }

    fn applied() -> Observation {
        Observation::Applied {
            external_ref: REF.into(),
        }
    }

    fn undetermined(code: &str) -> Observation {
        Observation::Undetermined(code.into())
    }

    fn not_applied(code: &str) -> Result<(), ExecuteError> {
        Err(ExecuteError::NotApplied(code.into()))
    }

    #[test]
    fn unmutes_and_reads_back() {
        let mock = Mock::new("unmute-ok");
        mock.on(GET, 200, &silence());
        // Alertmanager는 본문 없이 200으로 답한다
        mock.respond(DELETE, ResponseTemplate::new(200));
        let handler = handler(&mock);
        let (approval, files) = (unmute("alert:1", "mute:prop-0000"), Attachments::none());
        assert_eq!(handler.check(&approval, &files), Ok(()));
        assert_eq!(mock.log(), [GET]);
        assert_eq!(handler.execute(&approval, &files), Ok(()));
        assert_eq!(mock.log(), [GET, GET, DELETE]);
        mock.on(GET, 200, &expired_at("2027-01-15T08:00:30.5Z"));
        assert_eq!(handler.readback(&approval), applied());
    }

    /// `check`와 `execute`가 같은 코드로 거부하고 요청을 보내지 않는다.
    #[test]
    fn refused_without_origin_table() {
        let mock = Mock::new("unmute-origin");
        let known = || origins(&[(&mute(), REF)]);
        let with_ref = |external_ref| origins(&[(&mute(), external_ref)]);
        let ok = ("alert:1", "mute:prop-0000");
        for ((alert, id), origins, want) in [
            (("alert:1", "prop-0000"), known(), "mute_format"),
            (("alert:1", "ip_block:prop-0000"), known(), "mute_format"),
            (("alert:1", "mute:"), known(), "origin_not_found"),
            (("alert:1", "mute:prop-0009"), known(), "origin_not_found"),
            (ok, no_origins(), "origin_not_found"),
            // 다른 팀의 알림으로 승인받아 이 음소거를 풀 수 없다
            (("alert:2", "mute:prop-0000"), known(), "other_alert"),
            (ok, with_ref(""), "origin_ref"),
            (ok, with_ref(ID), "origin_ref"),
            (ok, with_ref("silence:../silences"), "origin_ref"),
        ] {
            let handler = handler_with(&mock, origins);
            let (approval, files) = (unmute(alert, id), Attachments::none());
            assert_eq!(handler.check(&approval, &files), Err(want.into()));
            assert_eq!(handler.execute(&approval, &files), not_applied(want));
            assert_eq!(handler.readback(&approval), undetermined(want));
        }
        assert!(mock.log().is_empty());
    }

    /// 원래 실행이 넣은 그대로가 아니면 지우는 요청을 보내지 않는다.
    #[test]
    fn changed_silence_is_refused() {
        let mock = Mock::new("unmute-changed");
        mock.respond(DELETE, ResponseTemplate::new(200));
        let handler = handler(&mock);
        let (approval, files) = (unmute("alert:1", "mute:prop-0000"), Attachments::none());
        let other = json!([
            { "name": "alertname", "value": "Other", "isRegex": false, "isEqual": true },
        ]);
        let comment = json!("x\n\nbot-guard proposal_id=prop-0009");
        for (changes, want) in [
            (vec![("createdBy", json!("alice"))], "mute_changed"),
            (vec![("comment", comment)], "mute_changed"),
            (vec![("matchers", other)], "mute_changed"),
            (
                vec![("endsAt", json!("2027-01-15T11:00:00Z"))],
                "mute_changed",
            ),
            (vec![("endsAt", json!("내일"))], "response_malformed"),
            (
                vec![("status", json!({ "state": "expired" }))],
                "mute_ended",
            ),
        ] {
            mock.on(GET, 200, &with(&changes));
            assert_eq!(handler.check(&approval, &files), Err(want.into()));
            assert_eq!(handler.execute(&approval, &files), not_applied(want));
        }
        mock.on(GET, 404, &json!({}));
        assert_eq!(handler.check(&approval, &files), Err("http_404".into()));
        // 앞의 확인이 끝난 뒤 읽지 못한 것이므로 아직 바꾼 것이 없다
        assert_eq!(handler.execute(&approval, &files), not_applied("http_404"));
        assert!(mock.log().iter().all(|line| line == GET));
    }

    /// 풀었다고 답해도 음소거가 그대로면 성공으로 적지 않는다.
    #[test]
    fn readback_table() {
        let mock = Mock::new("unmute-readback");
        let handler = handler(&mock);
        let mismatch = |detail: &str| Observation::Mismatch {
            external_ref: REF.into(),
            detail: detail.into(),
        };
        let early = "2027-01-15T08:00:30Z";
        let wrong = json!([
            { "name": "alertname", "value": "Other", "isRegex": false, "isEqual": true },
        ]);
        for (found, want) in [
            (silence(), Observation::Absent),
            (expired_at(early), applied()),
            // 끝 시각에 저절로 끝난 것은 이 실행의 결과로 치지 않는다
            (
                expired_at("2027-01-15T10:00:00Z"),
                undetermined("ended_before_readback"),
            ),
            (with(&[("endsAt", json!(early))]), undetermined("not_ended")),
            (
                with(&[("endsAt", json!("2027-01-15T10:00:01Z"))]),
                mismatch("ends_at"),
            ),
            (expired_at("2027-01-15T10:00:01Z"), mismatch("ends_at")),
            (with(&[("createdBy", json!("alice"))]), mismatch("author")),
            (with(&[("matchers", wrong)]), mismatch("matchers")),
            (
                with(&[("endsAt", json!(null))]),
                undetermined("response_malformed"),
            ),
        ] {
            mock.on(GET, 200, &found);
            let got = handler.readback(&unmute("alert:1", "mute:prop-0000"));
            assert_eq!(got, want, "{found}");
        }
        for status in [401, 404, 500] {
            mock.on(GET, status, &json!({}));
            let got = handler.readback(&unmute("alert:1", "mute:prop-0000"));
            assert_eq!(got, undetermined(&format!("http_{status}")));
        }
    }

    /// 응답을 잃은 해제가 늦게 반영된다. 읽기 1번과 지우기 1번의 시간 제한 40초 동안은 기다린다.
    #[test]
    fn late_unmute_after_lost_response() {
        let mock = Mock::new("unmute-late");
        mock.on(GET, 200, &silence());
        mock.on(DELETE, 502, &json!({}));
        let handler = handler(&mock);
        let approval = unmute("alert:1", "mute:prop-0000");
        let lost = ExecuteError::Unclear("http_502".into());
        assert_eq!(handler.execute(&approval, &Attachments::none()), Err(lost));
        assert_settling(&handler, &approval, 40);

        mock.on(GET, 200, &expired_at("2027-01-15T08:00:30Z"));
        assert_eq!(handler.readback(&approval), applied());
        let deletes = mock.log().iter().filter(|l| *l == DELETE).count();
        assert_eq!(deletes, 1);
    }
}
