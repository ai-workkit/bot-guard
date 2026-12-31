//! 온톨로지에 보내는 요청의 HMAC 서명. 규칙과 고정값은 `bot-approval`의 `docs/gate-api.md` 「요청 서명」.

use hmac::{Hmac, KeyInit, Mac};
use sha2::Sha256;

const DOMAIN: &str = "ai-workkit/request/v1\0";

/// 본문을 보낼 때 붙일 헤더 셋. `uri`는 요청 줄의 경로와 질의 그대로다.
pub(crate) fn headers(
    key: &[u8; 32],
    caller: &str,
    at: i64,
    method: &str,
    uri: &str,
    body: &[u8],
) -> [(&'static str, String); 3] {
    let mut mac = Hmac::<Sha256>::new_from_slice(key).expect("HMAC은 길이를 가리지 않음");
    mac.update(format!("{DOMAIN}{caller}\n{at}\n{method}\n{uri}\n").as_bytes());
    mac.update(body);
    let sum = mac.finalize().into_bytes();
    let hex: String = sum.iter().map(|b| format!("{b:02x}")).collect();
    [
        ("X-Ai-Workkit-Caller", caller.to_owned()),
        ("X-Ai-Workkit-Timestamp", at.to_string()),
        ("X-Ai-Workkit-Signature", format!("v1={hex}")),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    /// bot-approval과 ontology의 테스트에 있는 값과 같다.
    #[test]
    fn shared_vector() {
        let body = br#"{"proposal_id":"prop-0001"}"#;
        let got = headers(
            &[0x0b; 32],
            "ontology",
            1_800_000_000,
            "POST",
            "/v1/proposals",
            body,
        );
        let want = "v1=c8263598c62697c16545eac665caa2de01bf087e1475f011314644d0122b812e";
        assert_eq!(got.map(|(_, v)| v), ["ontology", "1800000000", want]);
    }
}
