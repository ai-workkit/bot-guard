//! `block_ip`가 넣은 차단 하나를 만료 전에 목록에서 빼고 다시 읽어 확인한다.

use std::sync::Arc;

use super::block_ip::{Block, BlockIp};
use super::github::text;
use super::{ExecuteError, Handler, Observation};
use crate::approval::Approval;
use crate::exec::Origins;
use crate::exec::attachments::Attachments;

pub(super) struct UnblockIp {
    pub(super) block: BlockIp,
    pub(super) origins: Arc<dyn Origins>,
}

impl UnblockIp {
    /// 원래 실행이 넣은 차단. 재시작 뒤에도 같은 값이 나온다.
    fn read(&self, approval: &Approval) -> Result<Block<'_>, &'static str> {
        let proposal_id = text(approval, "ip_block")
            .strip_prefix("ip_block:")
            .ok_or("ip_block_format")?;
        let origin = self.origins.by_proposal("block_ip", proposal_id)?;
        let block = self.block.read(&origin.approval)?;
        // 저장소의 열과 봉투가 다른 곳을 가리키면 어느 쪽도 믿지 않는다
        if block.external_ref != origin.external_ref {
            return Err("origin_ref");
        }
        Ok(block)
    }

    fn ready(&self, approval: &Approval) -> Result<Block<'_>, &'static str> {
        let block = self.read(approval)?;
        if (self.block.now)() >= block.entry.expires_at {
            return Err("block_ended");
        }
        Ok(block)
    }

    fn observe(&self, approval: &Approval) -> Result<Observation, &'static str> {
        let Block {
            list,
            entry,
            external_ref,
            ..
        } = self.read(approval)?;
        let seen = self.block.poll(list, |entries| {
            match entries.iter().find(|e| e.proposal_id == entry.proposal_id) {
                None => Some(None),
                Some(found) => entry.differs(found).map(Some),
            }
        })?;
        match seen {
            // 정리 명령이 지웠을 수 있다
            Some(None) if (self.block.now)() >= entry.expires_at => Err("ended_before_readback"),
            Some(None) => Ok(Observation::Applied { external_ref }),
            Some(Some(detail)) => Ok(Observation::Mismatch {
                external_ref,
                detail: detail.into(),
            }),
            None => Ok(Observation::Absent),
        }
    }
}

impl Handler for UnblockIp {
    fn check(&self, approval: &Approval, _: &Attachments) -> Result<(), String> {
        let block = self.ready(approval)?;
        let entries = block.list.list().map_err(|e| e.code())?;
        block.entry.find_in(&entries)?;
        Ok(())
    }

    fn execute(&self, approval: &Approval, _: &Attachments) -> Result<(), ExecuteError> {
        let block = self
            .ready(approval)
            .map_err(|code| ExecuteError::NotApplied(code.into()))?;
        block.list.remove(&block.entry)
    }

    fn readback(&self, approval: &Approval) -> Observation {
        self.observe(approval)
            .unwrap_or_else(|code| Observation::Undetermined(code.into()))
    }

    /// 파일은 `execute`가 돌아온 뒤에 늦게 바뀌지 않는다.
    fn settle_secs(&self) -> i64 {
        0
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use serde_json::json;

    use super::super::testing::{APPROVED_AT, approval, no_origins, origins};
    use super::*;
    use crate::approval::ParamValue;
    use crate::exec::blocklist::{BlockEntry, Blocklist, BlocklistError};
    use crate::exec::verdict::{State as Outcome, judge};

    const TTL: i64 = 3600;
    /// 원래 차단이 끝나는 시각.
    const END: i64 = APPROVED_AT + TTL;
    const NOW: i64 = APPROVED_AT + 10;
    const REF: &str = "edge-1/198.51.100.7/32";

    /// 메모리에 두는 목록. 읽은 수와 지우기를 센다.
    #[derive(Default)]
    struct State {
        entries: Vec<BlockEntry>,
        /// 앞에서부터 이만큼의 `list`가 실패한다.
        unreadable: usize,
        /// 앞에서부터 이만큼의 `list`는 지운 항목이 아직 보인다.
        lingering: usize,
        /// `remove`가 지우지 않고 돌려주는 값.
        remove_returns: Option<Result<(), ExecuteError>>,
        lists: usize,
        removes: Vec<BlockEntry>,
    }

    #[derive(Clone, Default)]
    struct Fake(Arc<Mutex<State>>);

    impl Fake {
        fn with(entries: &[BlockEntry]) -> Fake {
            let fake = Fake::default();
            fake.set(|s| s.entries = entries.to_vec());
            fake
        }

        fn set(&self, change: impl FnOnce(&mut State)) {
            change(&mut self.0.lock().unwrap());
        }

        fn lists(&self) -> usize {
            self.0.lock().unwrap().lists
        }

        fn removes(&self) -> usize {
            self.0.lock().unwrap().removes.len()
        }
    }

    impl Blocklist for Fake {
        fn list(&self) -> Result<Vec<BlockEntry>, BlocklistError> {
            let mut state = self.0.lock().unwrap();
            state.lists += 1;
            if state.lists <= state.unreadable {
                return Err(BlocklistError::Malformed);
            }
            if state.lists <= state.lingering {
                return Ok(vec![entry()]);
            }
            Ok(state.entries.clone())
        }

        fn add(&self, _: &BlockEntry, _: i64) -> Result<(), ExecuteError> {
            unreachable!()
        }

        fn remove(&self, entry: &BlockEntry) -> Result<(), ExecuteError> {
            let mut state = self.0.lock().unwrap();
            state.removes.push(entry.clone());
            if let Some(outcome) = &state.remove_returns {
                return outcome.clone();
            }
            state.entries.retain(|e| e != entry);
            Ok(())
        }

        fn remove_expired(&self, _: i64) -> Result<Vec<BlockEntry>, BlocklistError> {
            unreachable!()
        }
    }

    fn entry() -> BlockEntry {
        BlockEntry {
            cidr: "198.51.100.7/32".into(),
            expires_at: END,
            proposal_id: "prop-0000".into(),
        }
    }

    /// `prop-0000`으로 실행한 원래 차단.
    fn block() -> Approval {
        let params = json!({
            "cidr": "198.51.100.7/32", "ttl": TTL, "gateway": "edge-1", "evidence": "alert:1",
        });
        let mut block = approval("block_ip", params, &[]);
        block.proposal_id = "prop-0000".into();
        block
    }

    fn unblock(ip_block: &str) -> Approval {
        let params = json!({ "ip_block": ip_block, "cause": "false_positive" });
        approval("unblock_ip", params, &[])
    }

    fn handler_with(fake: &Fake, now: i64, origins: Arc<dyn Origins>) -> UnblockIp {
        UnblockIp {
            block: BlockIp::for_test(Box::new(fake.clone()), now),
            origins,
        }
    }

    fn handler(fake: &Fake, now: i64) -> UnblockIp {
        handler_with(fake, now, origins(&[(&block(), REF)]))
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
    fn unblocks_and_reads_back() {
        let other = BlockEntry {
            cidr: "198.51.100.8/32".into(),
            proposal_id: "prop-0009".into(),
            ..entry()
        };
        let fake = Fake::with(&[other.clone(), entry()]);
        let handler = handler(&fake, NOW);
        let (approval, files) = (unblock("ip_block:prop-0000"), Attachments::none());
        assert_eq!(handler.check(&approval, &files), Ok(()));
        assert_eq!(fake.removes(), 0);
        assert_eq!(handler.execute(&approval, &files), Ok(()));
        assert_eq!(handler.readback(&approval), applied());
        assert_eq!(handler.settle_secs(), 0);
        let state = fake.0.lock().unwrap();
        assert_eq!(state.removes, [entry()]);
        assert_eq!(state.entries, [other]);
    }

    /// `check`와 `execute`가 같은 코드로 거부하고 목록에 닿지 않는다.
    #[test]
    fn refused_without_origin_table() {
        let failed_elsewhere = origins(&[(&block(), "edge-2/198.51.100.7/32")]);
        let human = origins(&[(&block(), "")]);
        let mut other_gateway = block();
        let gone = ParamValue::Text("edge-9".into());
        other_gateway.params.insert("gateway".into(), gone);
        let gateway = origins(&[(&other_gateway, "edge-9/198.51.100.7/32")]);
        let mut other_action = block();
        other_action.action = "mute_alert".into();
        let action = origins(&[(&other_action, REF)]);
        let known = || origins(&[(&block(), REF)]);
        for (ip_block, origins, want) in [
            ("prop-0000", known(), "ip_block_format"),
            ("", known(), "ip_block_format"),
            ("mute:prop-0000", known(), "ip_block_format"),
            ("ip_block:", known(), "origin_not_found"),
            ("ip_block:prop-0001", known(), "origin_not_found"),
            ("ip_block:prop-0000", no_origins(), "origin_not_found"),
            ("ip_block:prop-0000", action, "origin_not_found"),
            ("ip_block:prop-0000", failed_elsewhere, "origin_ref"),
            ("ip_block:prop-0000", human, "origin_ref"),
            ("ip_block:prop-0000", gateway, "gateway_unknown"),
        ] {
            let fake = Fake::with(&[entry()]);
            let handler = handler_with(&fake, NOW, origins);
            let (approval, files) = (unblock(ip_block), Attachments::none());
            assert_eq!(handler.check(&approval, &files), Err(want.into()));
            assert_eq!(handler.execute(&approval, &files), not_applied(want));
            assert_eq!(handler.readback(&approval), undetermined(want));
            assert_eq!((fake.lists(), fake.removes()), (0, 0), "{ip_block} {want}");
        }
    }

    #[test]
    fn check_refuses_changed_list() {
        let changed = |change: fn(&mut BlockEntry)| {
            let mut entry = entry();
            change(&mut entry);
            Fake::with(&[entry])
        };
        for (fake, want) in [
            (Fake::default(), "not_blocked"),
            // 같은 대역이라도 다른 제안의 차단은 건드리지 않는다
            (
                changed(|e| e.proposal_id = "prop-0009".into()),
                "not_blocked",
            ),
            (
                changed(|e| e.cidr = "198.51.100.8/32".into()),
                "block_changed",
            ),
            (changed(|e| e.expires_at += 1), "block_changed"),
        ] {
            let approval = unblock("ip_block:prop-0000");
            let got = handler(&fake, NOW).check(&approval, &Attachments::none());
            assert_eq!(got, Err(want.into()));
        }
        let fake = Fake::with(&[entry()]);
        fake.set(|s| s.unreadable = 1);
        let approval = unblock("ip_block:prop-0000");
        let got = handler(&fake, NOW).check(&approval, &Attachments::none());
        assert_eq!(got, Err("blocklist_malformed".into()));
    }

    #[test]
    fn ended_block_is_refused() {
        let approval = unblock("ip_block:prop-0000");
        let fake = Fake::with(&[entry()]);
        let last = handler(&fake, END - 1);
        assert_eq!(last.check(&approval, &Attachments::none()), Ok(()));
        for now in [END, END + 1] {
            let handler = handler(&fake, now);
            let files = Attachments::none();
            assert_eq!(handler.check(&approval, &files), Err("block_ended".into()));
            assert_eq!(
                handler.execute(&approval, &files),
                not_applied("block_ended")
            );
        }
        assert_eq!(fake.removes(), 0);
    }

    /// 지웠다고 답해도 목록에 남아 있으면 성공으로 적지 않는다.
    #[test]
    fn silent_remove_is_failed() {
        let fake = Fake::with(&[entry()]);
        fake.set(|s| s.remove_returns = Some(Ok(())));
        let handler = handler(&fake, NOW);
        let approval = unblock("ip_block:prop-0000");
        assert_eq!(handler.execute(&approval, &Attachments::none()), Ok(()));
        let seen = handler.readback(&approval);
        assert_eq!((&seen, fake.lists()), (&Observation::Absent, 3));
        let verdict = judge(seen, NOW, NOW, handler.settle_secs());
        assert_eq!(verdict.state, Outcome::Failed);
    }

    #[test]
    fn readback_mismatch_table() {
        for (detail, change) in [
            (
                "cidr",
                (|e| e.cidr = "198.51.100.0/24".into()) as fn(&mut BlockEntry),
            ),
            ("expires_at", |e| e.expires_at += 1),
            ("expires_at", |e| e.expires_at -= 1),
        ] {
            let mut found = entry();
            change(&mut found);
            let fake = Fake::with(&[found.clone()]);
            let want = Observation::Mismatch {
                external_ref: REF.into(),
                detail: detail.into(),
            };
            let got = handler(&fake, NOW).readback(&unblock("ip_block:prop-0000"));
            assert_eq!(got, want, "{found:?}");
            assert_eq!(fake.lists(), 1);
        }
    }

    /// 응답을 잃은 해제가 되읽기 도중에 늦게 보인다. 다시 지우지 않고 다시 읽어 확정한다.
    #[test]
    fn late_removal_is_found_by_next_attempt() {
        let fake = Fake::default();
        fake.set(|s| s.lingering = 2);
        let handler = handler(&fake, NOW);
        let approval = unblock("ip_block:prop-0000");
        assert_eq!(handler.readback(&approval), applied());
        assert_eq!((fake.lists(), fake.removes()), (3, 0));

        fake.set(|s| (s.lists, s.lingering) = (0, 3));
        assert_eq!(handler.readback(&approval), Observation::Absent);
        fake.set(|s| (s.lists, s.lingering, s.unreadable) = (0, 0, 3));
        let unreadable = undetermined("blocklist_unreadable");
        assert_eq!(handler.readback(&approval), unreadable);
    }

    #[test]
    fn missing_after_end_is_undetermined() {
        let read = |now| handler(&Fake::default(), now).readback(&unblock("ip_block:prop-0000"));
        assert_eq!(read(END - 1), applied());
        assert_eq!(read(END), undetermined("ended_before_readback"));
    }
}
