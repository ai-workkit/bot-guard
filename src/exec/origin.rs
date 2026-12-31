//! 되돌리기가 되돌릴 원래 실행. 이 저장소가 성공으로 확정한 실행만 근거로 쓴다.

use std::path::{Path, PathBuf};

use super::store;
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
}

/// 1회 실행 저장소에서 찾는다. 저장한 봉투를 실행한 시각으로 다시 검증한다.
pub struct StoreOrigins {
    path: PathBuf,
    cfg: ApprovalConfig,
}

impl StoreOrigins {
    pub fn new(path: &Path, cfg: ApprovalConfig) -> StoreOrigins {
        StoreOrigins {
            path: path.to_owned(),
            cfg,
        }
    }
}

impl Origins for StoreOrigins {
    fn by_proposal(&self, action: &str, proposal_id: &str) -> Result<Origin, &'static str> {
        let found = store::succeeded(&self.path, action, "proposal_id", proposal_id)
            .map_err(|_| "origin_unreadable")?;
        // proposal_id는 저장소에서 하나뿐이다
        let (row, envelope) = found.into_iter().next().ok_or("origin_not_found")?;
        let approval = approval::verify(&envelope, &self.cfg, row.claimed_at)
            .map_err(|_| "origin_unverifiable")?
            .approval;
        // 열은 서명되지 않은 값이라 봉투와 맞는지 본다
        if approval.action != row.action || approval.proposal_id != row.proposal_id {
            return Err("origin_unverifiable");
        }
        Ok(Origin {
            approval,
            external_ref: row.external_ref,
        })
    }
}
