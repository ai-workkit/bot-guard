//! 되돌리기가 되돌릴 원래 실행. 이 저장소가 성공으로 확정한 실행만 근거로 쓴다.

use std::path::{Path, PathBuf};

use super::store::{self, Row};
use crate::approval::{self, Approval};
use crate::config::ApprovalConfig;

/// 성공으로 확정한 실행 하나.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Origin {
    pub approval: Approval,
    pub external_ref: String,
}

pub trait Origins: Send + Sync {
    /// 그 제안을 실행해 성공한 건. 없으면 고정 코드를 돌려준다.
    fn by_proposal(&self, action: &str, proposal_id: &str) -> Result<Origin, &'static str>;
    /// 그 대상에 실행해 성공한 건. 새것부터이고 비어 있지 않다.
    fn by_target(&self, action: &str, target: &str) -> Result<Vec<Origin>, &'static str>;
    /// 그 `external_ref`를 남기고 성공한 가장 최근 건.
    fn by_ref(&self, action: &str, external_ref: &str) -> Result<Origin, &'static str>;
}

/// 1회 실행 저장소에서 찾는다. 저장한 봉투를 실행한 시각으로 다시 검증한다.
pub struct StoreOrigins {
    path: PathBuf,
    cfg: ApprovalConfig,
}

impl StoreOrigins {
    fn find(
        &self,
        action: &str,
        column: &'static str,
        value: &str,
    ) -> Result<Vec<(Row, Vec<u8>)>, &'static str> {
        match store::succeeded(&self.path, action, column, value) {
            Ok(found) if found.is_empty() => Err("origin_not_found"),
            Ok(found) => Ok(found),
            Err(_) => Err("origin_unreadable"),
        }
    }

    fn verified(&self, row: &Row, envelope: &[u8]) -> Result<Origin, &'static str> {
        let approval = approval::verify(envelope, &self.cfg, row.claimed_at)
            .map_err(|_| "origin_unverifiable")?
            .approval;
        // 열은 서명되지 않은 값이라 봉투와 맞는지 본다
        let same = approval.action == row.action
            && approval.proposal_id == row.proposal_id
            && approval.target == row.target;
        if !same {
            return Err("origin_unverifiable");
        }
        Ok(Origin {
            approval,
            external_ref: row.external_ref.clone(),
        })
    }

    pub fn new(path: &Path, cfg: ApprovalConfig) -> StoreOrigins {
        StoreOrigins {
            path: path.to_owned(),
            cfg,
        }
    }
}

impl Origins for StoreOrigins {
    fn by_proposal(&self, action: &str, proposal_id: &str) -> Result<Origin, &'static str> {
        // proposal_id는 저장소에서 하나뿐이다
        let found = self.find(action, "proposal_id", proposal_id)?;
        self.verified(&found[0].0, &found[0].1)
    }

    fn by_target(&self, action: &str, target: &str) -> Result<Vec<Origin>, &'static str> {
        let mut origins = Vec::new();
        for (row, envelope) in self.find(action, "target", target)? {
            match self.verified(&row, &envelope) {
                Ok(origin) => origins.push(origin),
                Err(code) if origins.is_empty() => return Err(code),
                // 확인하지 못한 실행보다 오래된 것은 바로 앞의 상태를 말해 주지 못한다
                Err(_) => break,
            }
        }
        Ok(origins)
    }

    fn by_ref(&self, action: &str, external_ref: &str) -> Result<Origin, &'static str> {
        let found = self.find(action, "external_ref", external_ref)?;
        self.verified(&found[0].0, &found[0].1)
    }
}
