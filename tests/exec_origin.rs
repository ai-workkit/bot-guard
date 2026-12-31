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
    assert_eq!(origins.by_ref(ACTION, "ref-p-1"), Ok(origin));
    let other = origins.by_ref(ACTION, "ref-p-2").unwrap_err();
    assert_eq!(other, "origin_not_found");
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
    let by_ref = origins.by_ref("block_ip", "ref-p-1").unwrap_err();
    assert_eq!(by_ref, "origin_unverifiable");

    let missing = StoreOrigins::new(&dir.0.join("none.db"), common::cfg(1));
    assert_eq!(code(&missing, ACTION, "p-1"), "origin_unreadable");
    assert!(!dir.0.join("none.db").exists());
}

/// 새것부터 돌려주고, 확인하지 못한 실행보다 오래된 것은 돌려주지 않는다.
#[test]
fn targets_are_newest_first() {
    let dir = TempDir::new();
    let fake = Fake::new(&dir.0);
    let executor = fake.open();
    let origins = StoreOrigins::new(&fake.db(), common::cfg(1));
    let find = |target: &str| -> Result<Vec<String>, &str> {
        let found = origins.by_target(ACTION, target)?;
        Ok(found.into_iter().map(|o| o.approval.proposal_id).collect())
    };
    const TARGET: &str = "ai-workkit/bot-guard";
    assert_eq!(find(TARGET), Err("origin_not_found"));
    for (i, (proposal_id, nonce)) in [("p-1", 'c'), ("p-2", 'b'), ("p-3", 'a')]
        .into_iter()
        .enumerate()
    {
        let at = NOW + i64::try_from(i).unwrap();
        fake.now.store(at, std::sync::atomic::Ordering::SeqCst);
        executor.run(&envelope(proposal_id, nonce)).unwrap();
    }
    assert_eq!(find(TARGET).unwrap(), ["p-3", "p-2", "p-1"]);
    assert_eq!(find("ai-workkit/other"), Err("origin_not_found"));

    let conn = rusqlite::Connection::open(fake.db()).unwrap();
    // 다른 대상의 실행처럼 열을 바꾸면 봉투와 어긋난다
    let retarget = |to: &str| {
        let sql = "UPDATE execution SET target = ?1 WHERE proposal_id = 'p-3'";
        assert_eq!(conn.execute(sql, [to]).unwrap(), 1);
    };
    retarget("ai-workkit/other");
    assert_eq!(find("ai-workkit/other"), Err("origin_unverifiable"));
    retarget(TARGET);
    let break_row = |id: &str| {
        let sql = "UPDATE execution SET envelope = x'00' WHERE proposal_id = ?1";
        assert_eq!(conn.execute(sql, [id]).unwrap(), 1);
    };
    break_row("p-2");
    assert_eq!(find(TARGET).unwrap(), ["p-3"]);
    break_row("p-3");
    assert_eq!(find(TARGET), Err("origin_unverifiable"));
}
