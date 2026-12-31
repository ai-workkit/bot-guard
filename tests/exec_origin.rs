//! 되돌리기의 근거로 쓸 원래 실행을 저장소에서 찾는 테스트.

mod common;
mod exec_support;

use bot_guard::exec::handlers::Observation;
use bot_guard::exec::{Origins, StoreOrigins};
use exec_support::*;

const ACTION: &str = "create_issue";

fn code(origins: &StoreOrigins, action: &str, proposal_id: &str) -> &'static str {
    match origins.by_proposal(action, proposal_id) {
        Ok(_) => "ok",
        Err(code) => code,
    }
}

#[test]
fn only_succeeded_execution_is_origin() {
    let dir = TempDir::new();
    let fake = Fake::new(&dir.0);
    let executor = fake.open();
    let origins = StoreOrigins::new(&fake.db(), common::cfg(1));
    assert_eq!(code(&origins, ACTION, "p-1"), "origin_not_found");

    // 실행기가 저장소를 잠근 채로도 읽는다
    executor.run(&envelope("p-1", 'a')).unwrap();
    let origin = origins.by_proposal(ACTION, "p-1").unwrap();
    assert_eq!(origin.external_ref, "ref-p-1");
    assert_eq!(origin.approval.proposal_id, "p-1");
    assert_eq!(code(&origins, "open_pr", "p-1"), "origin_not_found");
    assert_eq!(code(&origins, ACTION, "p-2"), "origin_not_found");

    let mismatch = Observation::Mismatch {
        external_ref: "ref-p-2".into(),
        detail: "title".into(),
    };
    fake.set(|s| s.observation = Some(mismatch));
    executor.run(&envelope("p-2", 'b')).unwrap();
    assert_eq!(code(&origins, ACTION, "p-2"), "origin_not_found");
    fake.set(|s| s.observation = Some(Observation::Undetermined("http_503".into())));
    executor.run(&envelope("p-3", 'c')).unwrap();
    assert_eq!(code(&origins, ACTION, "p-3"), "origin_not_found");
}

#[test]
fn stored_envelope_is_verified_again() {
    let dir = TempDir::new();
    let fake = Fake::new(&dir.0);
    fake.open().run(&envelope("p-1", 'a')).unwrap();
    let revoked = StoreOrigins::new(&fake.db(), revoked_cfg());
    assert_eq!(code(&revoked, ACTION, "p-1"), "origin_unverifiable");

    // 열만 바꾸면 서명한 봉투와 어긋난다
    let conn = rusqlite::Connection::open(fake.db()).unwrap();
    let origins = StoreOrigins::new(&fake.db(), common::cfg(1));
    conn.execute_batch("UPDATE execution SET proposal_id = 'p-9'")
        .unwrap();
    assert_eq!(code(&origins, ACTION, "p-9"), "origin_unverifiable");
    conn.execute_batch("UPDATE execution SET action = 'block_ip'")
        .unwrap();
    assert_eq!(code(&origins, "block_ip", "p-9"), "origin_unverifiable");

    let missing = StoreOrigins::new(&dir.0.join("none.db"), common::cfg(1));
    assert_eq!(code(&missing, ACTION, "p-1"), "origin_unreadable");
    assert!(!dir.0.join("none.db").exists());
}
