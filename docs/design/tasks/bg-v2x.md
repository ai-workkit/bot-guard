# 승인 문서 v2 형식 보강 계약 (v2x)

- 이슈: #24. 발급 쪽: `ai-workkit/bot-approval#12`, 그 계약 `bot-approval` 저장소 `docs/design/tasks/ba-v2x.md`
- 형식, 카드 정규 표현, 검증 순서, 공유 벡터의 원본은 이 문서. `ba-v2x.md`는 형식을 복사하지 않고 여기를 가리킴
- 기준: `docs/design/tasks/bg-v2.md`(13개 필드)와 main 92e7128의 `src/approval/`. 이 문서에 적지 않은 규칙은 `bg-v2.md` 그대로이고, 둘이 다르면 이 문서를 따름
- 대상 작업: `bg.v2x.impl`(이 저장소), `ba.v2x.impl`(`bot-approval`)

## 목표

- 사람이 본 승인 카드의 해시를 서명에 넣고, 검증기가 실행 직전에 카드를 다시 만들어 대조
- `params`에 문자열 배열을 더함
- 카드에 정책 버전과 되돌리기 가능 여부가 들어가고, 바뀌면 거부

## 범위 밖

| 일 | 맡는 작업 |
|---|---|
| `ontology` 정의 파일에서 `ActionDef`를 만드는 코드 | `bot-guard#4`. 고정한 커밋의 정의만 읽음 |
| `(action, version)` 허용 목록, 파라미터 타입·범위·필수 여부, 정책 승인 문서의 실행 거부 | `bot-guard#4` |
| 첨부 바이트의 SHA-256·크기 비교 | `bot-guard#25` |
| nonce 1회 실행 | `bot-guard#5` |
| 카드 생성, 저장, Slack 표시, 클릭 대조, 발급 | `bot-approval#12` |

## 정한 것

### 이슈의 세 값을 싣는 방법

| 값 | 정한 것 | 이유 |
|---|---|---|
| 화면 해시 | `card_sha256`, `card_template` 두 필드를 더함 | 아래 「카드 해시를 필드로 두는 이유」 |
| 정책 버전 | 필드를 더하지 않음. `action_type_version`이 정책 버전 | 승인 수, 역할, 자기 승인 금지, 만료, 되돌리기가 모두 정의 파일 안에 있고 버전은 그 파일 내용의 SHA-256 앞 16자. 정책을 바꾸면 버전이 바뀜 |
| 되돌리기 가능 여부 | 필드를 더하지 않음. 정의의 `revert`에서 나오고 카드에 표시 | `action`과 `action_type_version`이 정하면 값이 하나로 정해짐. 필드로 또 실으면 정의와 다른 값을 서명한 문서가 생기고, 어느 쪽을 믿을지 정하는 규칙이 더 필요함 |

카드 해시를 필드로 두는 이유.

- 해시 값 자체는 서명된 필드, 정의, 템플릿 번호로 다시 계산할 수 있음
- 필드가 나르는 정보는 값이 정해진 시점. `card_sha256`은 카드를 만들어 보여 줄 때 저장한 값이고 나머지 필드는 서명할 때의 값. 둘을 비교해야 표시와 서명 사이에 바뀐 `params`, 정의, 카드 코드를 찾음
- 검증기만 다시 계산하고 비교할 값이 없으면 어떤 카드가 나와도 통과
- `card_template`은 다른 필드에서 나오지 않음. 나중에 카드 모양이 바뀌어도 옛 문서를 어느 규칙으로 다시 만들지 알 수 있음

정책 버전이 덮지 못하는 것.

- 정의가 이름으로 가리키는 설정 값(`config.gateways`, `config.never_block`)과 역할 구성원. 정의 파일 밖에 있어 버전이 그대로임. 실행기 설정과 승인 시점 역할 확인이 맡음
- 버전은 64비트로 자른 값. 정의 파일을 쓸 수 있는 공격자를 막는 용도로 쓰지 않음. 정의 저장소의 리뷰와 고정 커밋이 맡음

### 이슈 완료 조건과 대응

「세 필드가 빠지거나 서명 뒤 바뀐 벡터를 거부」는 아래 벡터로 확인.

| 값 | 빠짐 | 서명 뒤 바뀜 | 다시 서명했지만 카드와 다름 |
|---|---|---|---|
| 화면 해시 | `card_sha256 누락`, `card_template 누락` | `card_sha256 변조`, `card_template 변조` | `카드 뒤 params 변경` 등 `card_mismatch` 10개 |
| 정책 버전 | `action_type_version 누락` | `action_type_version 변조` | `모르는 정의 버전` |
| 되돌리기 | 카드가 늘 담으므로 빠진 문서를 만들 수 없음. 표시가 다른 카드로 확인 | `card_sha256 변조` | `카드의 되돌리기 표시 불일치` |

### 배열 파라미터

- 정한 것: `params` 값에 문자열 배열을 더함
- 정의에서 배열을 빼는 안을 고르지 않은 이유
  - `create_issue.labels`와 `mute_alert.matchers`는 개수가 정해지지 않은 목록이라 문자열 하나로 합치면 구분자 규칙이 필요함. 라벨과 매처 값에 구분자가 들어오면 두 구현의 해석이 갈림
  - `label_1`, `label_2`처럼 나누면 정의의 파라미터 이름이 늘고 순서와 빈자리 규칙이 또 생김
- 정수 배열, 중첩 배열은 쓰는 정의가 없어 받지 않음
- 빈 배열을 거부. 값이 없으면 키를 빼는 규칙과 겹쳐 같은 뜻의 문서가 두 가지가 됨. `matchers`는 빈 목록이 전체 음소거로 읽힐 수 있음

### 형식 버전을 v2로 유지

- 봉투의 `v`는 2, 접두사는 `ai-workkit/approval/v2\0` 그대로. v2 실행기와 발급기는 아직 배포된 적이 없음
- 이 변경 전 13개 필드로 서명한 문서는 서명이 맞아도 `malformed_payload`. 새 필드가 모두 필수이고 빠진 필드를 기본값으로 채우지 않기 때문
- 거부하는 이유: 카드 해시가 없는 문서는 승인자가 무엇을 보고 눌렀는지 증명할 값이 없음. 받아 주는 갈래를 두면 해시를 빼는 것이 우회로가 됨
- 반대로 이 변경 전 검증기는 새 문서를 모르는 필드로 거부함. 두 저장소의 판이 섞이면 실행이 멈추고, 잘못 실행되지는 않음

## 형식

### payload

필드 15개, 모두 필수. 1~13은 `bg-v2.md`와 같고 14, 15를 더함. 서명자는 이 순서로 씀.

| 순서 | 필드 | 타입 | 규칙 | 위반 때 `reason` |
|---|---|---|---|---|
| 12 | `params` | 객체 | 값 종류에 문자열 배열을 더함. 아래 | 기존 넷과 `list_count`, `list_item`, `list_duplicate` |
| 14 | `card_template` | 정수 | 1, 2. 검증기가 아는 템플릿 번호만 | `unsupported` |
| 15 | `card_sha256` | 문자열 | 소문자 16진 64자 | `format` |

- 정책 승인(`policy:…`) 문서도 같은 규칙. 사람이 보지 않았으므로 값의 뜻은 「플랫폼이 이 제안으로 만든 카드」. 빈 값을 허용하는 갈래를 두지 않음
- 늘어나는 payload는 99바이트. 봉투 상한 16384바이트와 payload 최대 12180바이트(`key_id` 17바이트일 때)는 그대로

`params`의 문자열 배열.

| 항목 | 규칙 | 위반 |
|---|---|---|
| 개수 | 1~32 | `list_count` |
| 요소 | 1~1024바이트, 제어 문자 없음 | `list_item` |
| 중복 | 바이트가 같은 요소 없음 | `list_duplicate` |
| 요소 타입 | 문자열만. 숫자, `null`, 배열, 객체는 해석 실패 | `malformed_payload` |

- 요소 순서는 의미가 있음. 정렬하지 않고, 순서가 다르면 다른 카드
- 검사 순서는 요소마다 `list_item`, `list_duplicate` 순

### 카드 정규 표현

카드는 화면을 그리는 데 쓰는 값만 담은 JSON 객체. Slack 블록은 이 값에서 만들고 해시에 넣지 않음.

「정상 1명」 벡터의 카드(실제로는 한 줄, 공백 없음).

```json
  {"template":1,
   "action":{"id":"create_issue","version":"0123456789abcdef","description":"이슈를 만든다",
     "risk":"medium","revert_kind":"action","revert_action":"close_issue",
     "target":"ai-workkit/bot-guard","bound_sha":"","params":[],"attachments":[]},
   "untrusted":{"reason":"vector"}}
```

| 자리 | 출처 |
|---|---|
| `template` | payload `card_template`. 1은 거절 버튼, 2는 이유를 골라 거절하는 메뉴가 있는 카드. 나머지 값과 키 순서는 두 번호가 같음 |
| `action.id`, `action.version` | payload `action`, `action_type_version`. 이 둘로 정의를 찾음 |
| `action.description`, `risk` | 정의의 `description`, `risk` |
| `action.revert_kind`, `revert_action` | 정의의 `revert.kind`, `revert.action`. 액션이 없으면 `""` |
| `action.target`, `bound_sha`, `attachments` | payload의 같은 필드. 첨부는 payload 순서, 키는 `name`, `sha256`, `size` 순 |
| `action.params` | `{"name","type","value"}` 배열. 정의의 `parameters` 순서. `type`은 정의에 적힌 이름 그대로, `value`는 payload 값 |
| `untrusted.reason` | payload `reason` |

- 바이트 규칙
  - 키 순서는 위 순서. 공백 없음. 모든 키를 늘 씀
  - 문자열은 RFC 8785 3.2.2.2절과 같음. `"`와 `\`, U+0000~U+001F만 이스케이프하고 `\b \t \n \f \r`은 짧은 표기, 나머지 제어 문자는 소문자 `\u00xx`. 그 밖의 글자는 그대로
  - 정수는 10진 표기
- 해시: SHA-256(`"ai-workkit/approval-card\0"` + 정규 표현 바이트), 소문자 16진 64자
- payload에 없는 선택 파라미터는 카드에도 없음
- payload에 있는데 정의에 없는 파라미터가 있으면 카드를 만들지 않음. 검증기는 `card_mismatch`. 승인자가 보지 못한 값으로 실행하는 길을 막음
- `params`의 payload 키 순서는 카드에 영향이 없음. 정의 순서로 다시 놓기 때문
- `reason`을 해시에 넣는 이유: 승인자가 본 화면 전체를 사후에 증명. `untrusted` 안에만 있어 `action` 값은 `reason`과 무관
- 요청자, 필요한 승인 수, 제안 기한은 카드에 넣지 않음. payload에 없거나(`requested_by`, 승인 수) 값이 달라(`expires_at`은 발급 때 줄어듦) 검증기가 다시 만들 수 없음. 화면에는 해시 밖 「진행」 영역으로 표시

### 누가 언제 만드는지

| 시점 | 하는 쪽 | 입력 | 하는 일 |
|---|---|---|---|
| 제안 접수 | `bot-approval` 플랫폼 코드 | 고정된 정의, `params`, 대상, 첨부 | 카드 생성, 해시를 제안에 저장. 봇은 카드 문구를 줄 수 없고 `reason`만 줌 |
| 버튼 클릭 | `bot-approval` 게이트 | 버튼에 든 해시 | 저장한 해시와 비교 |
| 서명 직전 | `bot-approval` 서명자 | 그 시점의 정의와 `params` | 카드를 다시 만들어 저장한 해시와 비교. 같을 때만 저장한 해시를 서명에 넣음 |
| 실행 직전 | `bot-guard`의 `verify` | 서명된 payload, 실행기가 따로 고정한 정의 | 카드를 다시 만들어 `card_sha256`과 비교 |

- 실행기의 정의는 `bot-approval`에서 받지 않음. 같은 출처면 발급 쪽 정의가 틀려도 해시가 맞음
- 막지 못하는 것: 서명 키를 쥔 `bot-approval`이 장악된 경우. 거짓 카드를 보여 주고 올바른 해시로 서명할 수 있음

## 공개 인터페이스

`src/approval/mod.rs`에서 내보냄.

```rust
pub enum ParamValue { Text(String), Int(i64), List(Vec<String>) }

pub struct Approval {
    // 기존 13개, 이어서
    pub card_template: i64,
    pub card_sha256: String,
}

pub const CARD_TEMPLATES: [i64; 2] = [1, 2];
pub const CARD_DOMAIN: &[u8] = b"ai-workkit/approval-card\0";

pub struct ParamDef { pub name: String, pub kind: String } // kind는 정의의 parameters[].type
pub struct ActionDef {
    pub action: String,
    pub version: String,
    pub description: String,
    pub risk: String,
    pub revert_kind: String,
    pub revert_action: String,
    pub params: Vec<ParamDef>,
}

pub struct ActionDefs(/* 비공개: (action, version) → ActionDef */);
impl ActionDefs {
    pub fn new(defs: Vec<ActionDef>) -> Result<ActionDefs, DefError>;
    pub fn get(&self, action: &str, version: &str) -> Option<&ActionDef>;
}
pub struct DefError { pub action: String, pub field: &'static str }

/// 카드의 정규 표현 바이트. 정의에 없는 파라미터가 있으면 None.
pub fn card_canonical(a: &Approval, def: &ActionDef) -> Option<Vec<u8>>;

// verify의 모양은 그대로
pub fn verify(envelope_bytes: &[u8], cfg: &ApprovalConfig, now_unix: i64)
    -> Result<Verified, ApprovalError>;

// src/config.rs
pub struct ApprovalConfig {
    // 기존 필드, 이어서
    pub actions: ActionDefs,
}

// ApprovalError에 더하는 변형
UnknownActionType { action: String, version: String } // "unknown_action_type"
CardMismatch                                          // "card_mismatch"
```

- 정의는 `ApprovalConfig.actions`에 둠. `bot-guard#5`의 실행기(`docs/design/tasks/bg-5.md`)가 `run`과 되읽기에서 `verify(envelope, cfg, now)`를 부르므로 호출부를 고치지 않아도 두 곳 모두 카드를 대조함
- 카드를 대조하지 않는 `verify`나 나중에 부르는 별도 함수를 두지 않음
- `guard.toml` 형식은 그대로. `GuardConfig::from_toml_str`는 `actions`를 빈 값으로 두고, 정의를 채우는 일은 `bot-guard#4`가 맡음
- `actions`가 비어 있으면 모든 문서가 `unknown_action_type`. 채우는 것을 잊으면 실행이 멈춤
- 되읽기는 저장한 봉투를 다시 검증함. 끝나지 않은 실행이 남아 있는 동안 그 정의 버전이나 템플릿 번호를 지우면 `envelope_unverifiable`로 미확인에 남음. 지우기 전에 끝나지 않은 행이 없는지 확인

`ActionDefs::new`가 확인하는 것. 어기면 `DefError`이고 하나라도 틀리면 전체를 만들지 않음.

| `field` | 규칙 |
|---|---|
| `action` | `^[a-z][a-z0-9_]{0,63}$` |
| `version` | 소문자 16진 16자 |
| `description` | 1~512바이트, 제어 문자 없음 |
| `risk` | `low`, `medium`, `high` |
| `revert_kind` | `none`, `action`, `expiry`, `action_and_expiry` |
| `revert_action` | `action`, `action_and_expiry`면 액션 이름 형식, 나머지는 빈 문자열 |
| `params` | 32개 이하, `name`과 `kind`는 액션 이름과 같은 형식, `name`은 서로 다름 |
| `duplicate` | 같은 `(action, version)`이 두 번 |

구현 메모.

- 카드는 `serde::Serialize`를 단 구조체로 쓰고 필드 선언 순서가 키 순서. `serde_json::Value`를 거치면 키가 이름순이 됨
- `serde_json::to_vec`의 문자열 이스케이프와 Go `encoding/json/v2`의 출력이 위 바이트 규칙과 같음을 「문자열 이스케이프」 벡터로 확인
- 의존성에 `sha2 = "0.11"` 추가. `ed25519-dalek` 3이 이미 쓰는 판(0.11.3)이라 `Cargo.lock`에 새로 들어오는 크레이트는 기본 기능이 켜는 `const-oid` 하나
- `ParamValue`는 `visit_seq`를 더하고 요소를 `String`으로만 읽음
- `unsafe` 없음

## 검사 순서와 오류

1~7, 9~11은 `bg-v2.md`와 같음.

| 순서 | 검사 | 오류 코드 |
|---|---|---|
| 8 | 필드 규칙. 새 필드는 `attachments` 뒤, `policy` 앞에서 `card_template`, `card_sha256` 순 | `invalid_field` |
| 11 | 승인자 수 | `too_few_approvers` |
| 12 | `(action, action_type_version)`의 정의가 있음 | `unknown_action_type` |
| 13 | 다시 만든 카드의 해시가 `card_sha256`과 같음 | `card_mismatch` |

- 모든 오류는 실행 거부. 다른 템플릿이나 다른 버전의 정의로 다시 시도하지 않음
- `card_mismatch`의 `Display`에는 두 해시나 `params`를 넣지 않음. 무엇이 달랐는지는 `card_canonical` 출력과 `bot-approval`이 같은 제안으로 만든 정규 표현을 비교해 찾음

### 템플릿을 바꾸는 절차

- 카드에 담는 값, 키 순서, 화면 문구나 배치를 바꾸면 `card_template`을 올림. 화면만 바꿔도 올리는 이유는 해시가 「이 값을 이 규칙으로 그린 화면」을 가리키기 때문
- 순서: `bot-guard`가 새 번호를 함께 받는 판 배포 → `bot-approval`이 새 번호로 발급 → 옛 문서의 `expires_at`이 지나고 옛 번호로 시작해 끝나지 않은 실행이 없을 때 `bot-guard`에서 옛 번호 삭제

## 파일별 변경

| 파일 | 변경 |
|---|---|
| `src/approval/card.rs` | 새 파일. 위 카드 타입, `ActionDefs`, 정규 표현, 해시 대조 |
| `src/approval/mod.rs` | `Approval` 필드 둘, `verify`의 12·13단계, 내보내기. `Attachment`에 `Serialize` 추가 |
| `src/approval/params.rs` | `ParamValue::List`, 배열 해석, `Serialize` |
| `src/approval/fields.rs` | 배열 규칙, `card_template`, `card_sha256`. 이름·제어 문자·16진 검사 함수를 `card.rs`와 함께 쓰도록 공개 범위 조정 |
| `src/approval/error.rs` | 변형 둘과 코드, 문구 |
| `src/config.rs` | `ApprovalConfig.actions`. toml에서 만들 때는 빈 값 |
| `src/exec/store.rs` | 단위 테스트의 `Approval` 값에 새 필드 둘. `bot-guard#5` 구현이 먼저 병합됐을 때만 |
| `tests/exec_support/mod.rs` | `payload` 함수에 새 필드 둘과 카드 해시. 위와 같은 조건 |
| `src/approval/tests.rs` | 도우미 payload를 15개 필드로 바꾸고 아래 테스트 추가. `params_값_종류`에서 배열은 통과 쪽으로 옮김 |
| `tests/common/mod.rs` | 벡터 파일의 `defs`로 `cfg().actions`를 채우는 도우미. 실행기 테스트도 이 설정을 씀 |
| `tests/approval_vectors.rs` | 새 파일 모양, 이름 목록 61개, 카드 정규 표현 비교 |
| `tests/approval_proptest.rs` | 왕복에 배열과 카드 해시 추가, 임의 `params` 판정에 `CardMismatch` 추가 |
| `testdata/approval/v2/vectors.json` | 부록으로 교체 |
| `Cargo.toml`, `Cargo.lock` | `sha2` |
| `README.md` | 「승인 문서 형식 v2」의 필드 표(15개), 배열 규칙, 검사 순서 12·13, 카드 정규 표현은 이 문서 링크. 「확인한 것과 못 한 것」 갱신 |

- `bg.v2x.impl`의 touches 밖: `src/config.rs`, `src/exec/store.rs`(테스트 모듈만). 작업 정의가 설계 목록을 따르라고 하므로 위 표가 범위
- 나머지는 touches와 공통 예외(`Cargo.toml`, `Cargo.lock`, `README.md`) 안
- `bot-guard#5` 구현과 같은 때 진행됨. 병합 전에 `origin/main`을 합치고 `Approval {`과 payload를 만드는 곳을 다시 찾아 고침
- `docs/design/tasks/bg-v2.md`는 고치지 않음. 설계 시점 기록

## 안전장치와 테스트

안전장치를 빼면 적힌 테스트가 실패해야 함. 단언은 오류 코드까지 비교.

| 안전장치 | 빼는 방법 | 실패해야 하는 테스트(`src/approval/tests.rs`) | 통과로 바뀌는 벡터(`벡터_파일`) |
|---|---|---|---|
| 승인 카드 해시 불일치 거부 | 13단계의 해시 비교 삭제 | `카드_해시_불일치_거부` | `카드 뒤 …` 일곱, `카드의 …` 둘 |
| 승인 카드 해시 불일치 거부 | 정책 승인 문서만 13단계 생략 | `정책_승인도_카드_대조` | `카드 뒤 bound_sha 변경`, `카드 뒤 첨부 변경` |
| 승인 카드 해시 불일치 거부 | 카드에 넣을 때 정의에 없는 파라미터를 조용히 뺌 | `정의에_없는_파라미터_거부` | `정의에 없는 파라미터` |
| 모르는 필드 거부 유지 | `Approval`의 `deny_unknown_fields` 삭제 | `payload_모르는_필드` | `payload 모르는 필드` |
| 모르는 필드 거부 유지 | `Attachment`의 `deny_unknown_fields` 삭제 | `첨부_모르는_필드` | `attachments 모르는 필드` |
| 모르는 필드 거부 유지 | `Envelope`의 `deny_unknown_fields` 삭제 | `봉투_모르는_필드` | `봉투 모르는 필드` |
| 배열 값 규칙 | 개수 확인 삭제 | `params_배열_규칙` | `params 빈 배열` |
| 배열 값 규칙 | 요소 확인 삭제 | `params_배열_규칙` | `params 배열 빈 요소`, `params 배열 줄바꿈 요소` |
| 배열 값 규칙 | 중복 확인 삭제 | `params_배열_규칙` | `params 배열 중복 요소` |

- 위 벡터는 안전장치 하나만 빼면 `ok`가 되도록 나머지 값(서명, 카드 해시)을 모두 맞춘 것. 다른 검사에 먼저 걸려 우연히 거부되는 벡터는 안전장치를 확인하지 못함
- `card_template` 확인을 빼면 벡터 `card_template 3`이 `ok`가 됨. 모르는 템플릿의 카드는 이 저장소가 아는 규칙으로 그린 화면이 아님
- `card_sha256` 형식 확인은 빼도 13단계에서 거부됨. 벡터 `card_sha256 대문자`는 코드가 `card_mismatch`로 바뀌어 실패. 이 검사는 원인을 알려 주는 용도

나머지 테스트.

| 테스트 | 확인하는 것 |
|---|---|
| `카드_해시_불일치_거부` | `params` 한 값, 배열 순서, `target`, `bound_sha`, 첨부 해시, `reason`을 하나씩 바꾸고 다시 서명하면 모두 `CardMismatch` |
| `정의가_다르면_카드_불일치` | 같은 문서를 `description`, `risk`, `revert_kind`, `revert_action`, 파라미터 순서, 파라미터 `kind`가 하나씩 다른 정의로 검증하면 모두 `CardMismatch` |
| `모르는_정의_버전_거부` | `from_toml_str`가 만든 그대로의 빈 `actions`, 버전만 다른 정의에서 `UnknownActionType` |
| `액션_정의_규칙` | `ActionDefs::new` 표의 `field`마다 한 가지 위반과 경계 통과 |
| `params_배열_규칙` | 1개·32개 통과, 0개·33개, 빈 요소, 1024·1025바이트, 제어 문자, 중복. 숫자·`null`·중첩은 `malformed_payload` |
| `카드를_문서의_템플릿으로_만듦` | 템플릿 1과 2의 문서를 받고, 해시를 둔 채 번호만 서로 바꾸면 `CardMismatch` |
| `카드_필드_형식` | `card_template` 0·3·`"1"`, `card_sha256` 63자·65자·대문자·빈 문자열 |
| `payload_필드_누락`(기존) | 15개 필드로 늘림 |
| `reason은_동작_영역을_바꾸지_않는다` | `reason`만 다른 두 카드의 정규 표현에서 `action` 값의 바이트가 같음 |
| `벡터_파일`, `벡터_이름_목록_고정`(기존) | 61개의 `expect`. `ok` 아홉은 다시 서명한 봉투와 `card_canonical` 출력이 파일과 같음 |
| `유효_범위_왕복`(proptest, 기존) | 배열을 포함한 임의 유효 값에 카드 해시를 채우면 그대로 돌아옴 |

## 공유 벡터

- 원본: `testdata/approval/v2/vectors.json`. `bot-approval`은 바이트가 같은 사본을 씀
- 맨 위가 배열에서 객체로 바뀜: `{"defs":[…],"vectors":[…]}`
  - `defs`: 모든 벡터에 함께 쓰는 정의 셋(`create_issue`, `block_ip`, `post_review_comment`). 파일 키는 `action`, `version`, `description`, `risk`, `revert_kind`, `revert_action`, `params[].name`, `params[].type`
  - `vectors`: 기존 다섯 키에 `card`를 더함. `ok`면 카드 정규 표현 문자열, 아니면 빈 문자열
- `defs`의 `zero`, `max`, `min`, `a`는 시험용 파라미터이고 실제 정의에 없음
- 검증기 설정과 키는 그대로(`max_ttl_secs` 86400, `clock_skew_secs` 60, RFC 8032 7.1 TEST 1 공개 시험 키)
- 따로 적지 않으면 `now` 1800000010, `min_approvers` 1

기존 31개. 이름은 모두 유지하고 삭제한 벡터는 없음. `expect`도 그대로. payload에 새 필드가 들어가 31개 중 「해석 불가 payload와 위조 서명」을 뺀 30개의 봉투가 바뀜.

| 기존 이름 | 필드 추가 말고 바뀐 것 |
|---|---|
| 정상 1명, 정상 2명, params 정의 순서, params 정수 경계, 정책 승인과 첨부 | 없음 |
| 문자열 이스케이프 | `body` 끝에 U+0008, U+000C, U+000D, U+001F를 더해 짧은 표기와 `\u00xx` 표기를 고정 |
| params 중첩 | 없음. 객체 값 `{"a":{}}`은 계속 거부 |
| 나머지 | 없음 |

추가한 30개. A는 「정상 1명」, B는 「정책 승인과 첨부」, L은 「params 문자열 배열」. 「변조」는 `sig`를 A의 것으로 두고, 그 밖은 고친 payload에 다시 서명.

| 이름 | 만드는 법 | `expect` |
|---|---|---|
| params 문자열 배열 | A의 `params`를 `{"title":"느린 엔드포인트","labels":["p1","bug"]}`로 | `ok` |
| params 순서 뒤바뀜 | L에서 `labels`를 `title` 앞에 씀. 카드와 해시는 L과 같음 | `ok` |
| card_sha256 변조 | 0 64자로 | `bad_signature` |
| card_template 변조 | 2로 | `bad_signature` |
| action_type_version 변조 | `fedcba9876543210`으로 | `bad_signature` |
| card_sha256 누락 | 키 삭제 | `malformed_payload` |
| card_template 누락 | 키 삭제 | `malformed_payload` |
| action_type_version 누락 | 키 삭제 | `malformed_payload` |
| 보강 전 13개 필드 | A에서 새 필드 둘 삭제 | `malformed_payload` |
| params 배열 숫자 섞임 | L의 배열을 `["p1",1]`로 | `malformed_payload` |
| params 배열 null | `["p1",null]` | `malformed_payload` |
| params 배열 중첩 | `["p1",["bug"]]` | `malformed_payload` |
| params 빈 배열 | `labels`를 `[]`로, 카드 해시도 이 값으로 계산 | `invalid_field` |
| params 배열 빈 요소 | `["p1",""]`, 위와 같음 | `invalid_field` |
| params 배열 중복 요소 | `["p1","p1"]`, 위와 같음 | `invalid_field` |
| params 배열 줄바꿈 요소 | `["p1\nbug"]`, 위와 같음 | `invalid_field` |
| 카드 템플릿 2 | A의 값을 2로, 해시도 이 값으로 계산 | `ok` |
| card_template 3 | A의 값을 3으로, 해시도 이 값으로 계산 | `invalid_field` |
| card_sha256 대문자 | A의 해시를 대문자로 | `invalid_field` |
| 모르는 정의 버전 | A의 버전을 `fedcba9876543210`으로 | `unknown_action_type` |
| 카드 뒤 params 변경 | L의 `title`을 `다른 엔드포인트`로 | `card_mismatch` |
| 카드 뒤 배열 순서 변경 | L의 배열을 `["bug","p1"]`로 | `card_mismatch` |
| 카드 뒤 target 변경 | A의 `target`을 `ai-workkit/ontology`로 | `card_mismatch` |
| 카드 뒤 bound_sha 변경 | B의 `bound_sha`를 `f` 40자로 | `card_mismatch` |
| 카드 뒤 첨부 변경 | B의 첨부 해시 앞 8자를 0으로 | `card_mismatch` |
| 카드 뒤 reason 변경 | A의 `reason`을 `other`로 | `card_mismatch` |
| 카드 뒤 card_template 변경 | A의 값을 2로, 해시는 A 그대로 | `card_mismatch` |
| 카드의 되돌리기 표시 불일치 | A의 해시를 `revert_kind` `none`, `revert_action` `""`인 카드의 해시로 | `card_mismatch` |
| 카드의 위험도 표시 불일치 | A의 해시를 `risk` `low`인 카드의 해시로 | `card_mismatch` |
| 정의에 없는 파라미터 | A의 `params`를 `{"force":"yes"}`로, 해시는 A 그대로 | `card_mismatch` |

- 서명자 쪽 비교: `bad_signature`, `unsupported_version`, `malformed_envelope`를 뺀 52개는 payload에 다시 서명한 봉투가 파일과 같음. `ok` 아홉은 해석한 payload를 다시 직렬화해도 같음

## ontology 문서와 어긋나는 곳

`ai-workkit/ontology` main af4a152의 `docs/design/action-types.md` 기준. 이 작업에서는 고치지 않음.

| 자리 | 지금 | 이 계약에 맞는 값 |
|---|---|---|
| 「필드 규칙」의 `parameters.type` | 배열 타입이 없음. 아래 두 액션은 배열을 씀 | `string_list` 추가. `max_items`(1~32)와 요소 바이트 상한(1024 이하) 필수, 허용 목록은 `values_from` |
| `create_issue`의 `labels` | `enum 배열` | `string_list`와 `values_from`. 라벨이 없으면 키를 뺌 |
| `mute_alert`의 `matchers` | `string 배열` | `string_list`, `required: true` |
| `description` | 길이 규칙 없음 | 1~512바이트, 제어 문자 없음. 카드에 그대로 표시 |
| 「승인 문서와의 관계」의 v2 필드 표 | 13개 필드 | `card_template`, `card_sha256` 추가. 실행기 검사는 카드 재계산과 대조 |
| 「승인 문서와의 관계」의 첫 문단 | 「지금 승인 문서 v1」 | 두 저장소 모두 이미 v2만 있음 |

- `string_list`라는 이름은 벡터의 `defs`에 쓴 값. 검증 코드는 타입 이름을 해석하지 않으므로 정의 스키마가 다른 이름을 골라도 코드와 형식은 그대로
- `mute_alert`의 `reason`은 액션 파라미터라 카드의 `action.params`에 들어감. 제안의 `reason`(`untrusted`)과 이름만 같음

## 검증 명령

```sh
cargo fmt --all --check
cargo clippy --all-targets --locked -- -D warnings
cargo test --all-targets --locked
! grep -rn 'approval/v1' src tests
```

설계 때의 벡터 꺼내기(저장소 루트에서 실행). 부록에는 템플릿 2를 더하며 바꾼 벡터가 없으므로 지금 파일을 이것으로 덮어쓰지 않음.

```sh
sed -n '/^{$/,/^}$/p' docs/design/tasks/bg-v2x.md > testdata/approval/v2/vectors.json
shasum -a 256 testdata/approval/v2/vectors.json
# defef158a0fc4987427eeceb2471f77af6153cac650ea49b9fe1272310d0e3f5
```

## 설계 때 확인한 것

- 이 계약대로 만든 버리는 사본 둘(Rust 1.100.1, Go 1.27.4, macOS arm64)이 부록의 벡터 59개에서 `expect`와 모두 같은 결과
- 벡터는 Go 사본이 만들고 Rust 사본이 따로 계산. `ok` 여덟의 카드 정규 표현, 해시, 봉투가 바이트까지 같음
- Rust 사본에서 「안전장치와 테스트」 표의 안전장치를 하나씩 빼면 표에 적은 벡터만 `ok`로 바뀜
- 사본은 커밋하지 않음

## 확인하지 못한 것

- 구현 코드와 단위·proptest 결과. `bg.v2x.impl`에서 확인
- Linux 결과. 구현 PR의 CI에서 확인
- 실제 `ontology` 정의 파일에서 만든 `ActionDef`. 정의 파일이 아직 없음
- `sha2`, `const-oid`의 `cargo deny check`. `bot-guard#10`의 CI에서 확인
- 승인자가 카드를 실제로 읽고 판단하는지. 해시는 보여 준 내용만 증명함

## 참고한 원문

- 승인을 동작 해시에 묶고, 신뢰된 중개자가 실제 동작으로 화면을 만들고, 에이전트 설명은 신뢰 안 됨으로 표시하는 설계. 바꿔치기 3건 모두 거부이며 저자도 실증이 아닌 정확성 시연으로 적음. 모든 실행이 이 경로를 지난다는 가정이 필요함: https://arxiv.org/html/2606.02668
- JSON 문자열의 결정적 직렬화: https://www.rfc-editor.org/rfc/rfc8785#section-3.2.2.2
- 나머지는 `bg-v2.md`의 「참고한 원문」

## 부록: vectors.json

- 구현 PR이 병합된 뒤에는 `testdata/approval/v2/vectors.json`이 원본. 이 부록은 설계 시점 사본이며 갱신하지 않음

```json
{
"defs":[
  {"action":"create_issue","version":"0123456789abcdef","description":"이슈를 만든다","risk":"medium","revert_kind":"action","revert_action":"close_issue","params":[{"name":"title","type":"string"},{"name":"body","type":"markdown"},{"name":"labels","type":"string_list"},{"name":"zero","type":"int"},{"name":"max","type":"int"},{"name":"min","type":"int"},{"name":"a","type":"int"}]},
  {"action":"block_ip","version":"0123456789abcdef","description":"게이트웨이에서 IP 대역을 만료 시각까지 차단한다","risk":"high","revert_kind":"action_and_expiry","revert_action":"unblock_ip","params":[{"name":"cidr","type":"cidr"},{"name":"ttl","type":"duration"},{"name":"gateway","type":"enum"},{"name":"evidence","type":"object_ref"}]},
  {"action":"post_review_comment","version":"0123456789abcdef","description":"PR에 리뷰 댓글을 올린다","risk":"low","revert_kind":"action","revert_action":"dismiss_review_comment","params":[{"name":"pr","type":"object_ref"},{"name":"head_sha","type":"sha"},{"name":"comments","type":"attachment"},{"name":"summary","type":"markdown"}]}
],
"vectors":[
  {"name":"정상 1명","envelope":"{\"v\":2,\"key_id\":\"bot-approval-test\",\"payload\":\"eyJwcm9wb3NhbF9pZCI6InByb3AtMDAwMSIsImFjdGlvbiI6ImNyZWF0ZV9pc3N1ZSIsInRhcmdldCI6ImFpLXdvcmtraXQvYm90LWd1YXJkIiwicmVhc29uIjoidmVjdG9yIiwiYm91bmRfc2hhIjoiIiwiYXBwcm92ZXJzIjpbImFsaWNlIl0sImFwcHJvdmVkX2F0IjoxODAwMDAwMDAwLCJleHBpcmVzX2F0IjoxODAwMDAzNjAwLCJub25jZSI6IjAwMTEyMjMzNDQ1NTY2Nzc4ODk5YWFiYmNjZGRlZWZmIiwidHJhY2VwYXJlbnQiOiIwMC0wYWY3NjUxOTE2Y2Q0M2RkODQ0OGViMjExYzgwMzE5Yy1iN2FkNmI3MTY5MjAzMzMxLTAxIiwiYWN0aW9uX3R5cGVfdmVyc2lvbiI6IjAxMjM0NTY3ODlhYmNkZWYiLCJwYXJhbXMiOnt9LCJhdHRhY2htZW50cyI6W10sImNhcmRfdGVtcGxhdGUiOjEsImNhcmRfc2hhMjU2IjoiZGNhODQ5YTg5OWJmNzBjODJkZjM1MjNhNWU3NmRjNjk3M2Y1ZjE1YjA1MzRjMDg0ZjQ2YzgwOGQwNWM5ZWE3ZCJ9\",\"sig\":\"XS-Qb52c4MkWF4e4sUn-8W68UW54isdrvgJNvHeXTtuiITltqeIy0AiS4YwiPG1v96Lxlss5Aava4I_VT-94Cw\"}","now":1800000010,"min_approvers":1,"expect":"ok","card":"{\"template\":1,\"action\":{\"id\":\"create_issue\",\"version\":\"0123456789abcdef\",\"description\":\"이슈를 만든다\",\"risk\":\"medium\",\"revert_kind\":\"action\",\"revert_action\":\"close_issue\",\"target\":\"ai-workkit/bot-guard\",\"bound_sha\":\"\",\"params\":[],\"attachments\":[]},\"untrusted\":{\"reason\":\"vector\"}}"},
  {"name":"정상 2명","envelope":"{\"v\":2,\"key_id\":\"bot-approval-test\",\"payload\":\"eyJwcm9wb3NhbF9pZCI6InByb3AtMDAwMSIsImFjdGlvbiI6ImNyZWF0ZV9pc3N1ZSIsInRhcmdldCI6ImFpLXdvcmtraXQvYm90LWd1YXJkIiwicmVhc29uIjoidmVjdG9yIiwiYm91bmRfc2hhIjoiIiwiYXBwcm92ZXJzIjpbImFsaWNlIiwiYm9iIl0sImFwcHJvdmVkX2F0IjoxODAwMDAwMDAwLCJleHBpcmVzX2F0IjoxODAwMDAzNjAwLCJub25jZSI6IjAwMTEyMjMzNDQ1NTY2Nzc4ODk5YWFiYmNjZGRlZWZmIiwidHJhY2VwYXJlbnQiOiIwMC0wYWY3NjUxOTE2Y2Q0M2RkODQ0OGViMjExYzgwMzE5Yy1iN2FkNmI3MTY5MjAzMzMxLTAxIiwiYWN0aW9uX3R5cGVfdmVyc2lvbiI6IjAxMjM0NTY3ODlhYmNkZWYiLCJwYXJhbXMiOnt9LCJhdHRhY2htZW50cyI6W10sImNhcmRfdGVtcGxhdGUiOjEsImNhcmRfc2hhMjU2IjoiZGNhODQ5YTg5OWJmNzBjODJkZjM1MjNhNWU3NmRjNjk3M2Y1ZjE1YjA1MzRjMDg0ZjQ2YzgwOGQwNWM5ZWE3ZCJ9\",\"sig\":\"_XRG5cxJV6pDIw3vyHIUSRxS265QI589KI-vzD2kKH-SzDus7TLa887eLM8o8hXZrtb6Cc94cont1PLKPp4xDA\"}","now":1800000010,"min_approvers":2,"expect":"ok","card":"{\"template\":1,\"action\":{\"id\":\"create_issue\",\"version\":\"0123456789abcdef\",\"description\":\"이슈를 만든다\",\"risk\":\"medium\",\"revert_kind\":\"action\",\"revert_action\":\"close_issue\",\"target\":\"ai-workkit/bot-guard\",\"bound_sha\":\"\",\"params\":[],\"attachments\":[]},\"untrusted\":{\"reason\":\"vector\"}}"},
  {"name":"params 정의 순서","envelope":"{\"v\":2,\"key_id\":\"bot-approval-test\",\"payload\":\"eyJwcm9wb3NhbF9pZCI6InByb3AtMDAwMSIsImFjdGlvbiI6ImJsb2NrX2lwIiwidGFyZ2V0IjoiMjAzLjAuMTEzLjAvMjQiLCJyZWFzb24iOiJ2ZWN0b3IiLCJib3VuZF9zaGEiOiIiLCJhcHByb3ZlcnMiOlsiYWxpY2UiLCJib2IiXSwiYXBwcm92ZWRfYXQiOjE4MDAwMDAwMDAsImV4cGlyZXNfYXQiOjE4MDAwMDM2MDAsIm5vbmNlIjoiMDAxMTIyMzM0NDU1NjY3Nzg4OTlhYWJiY2NkZGVlZmYiLCJ0cmFjZXBhcmVudCI6IjAwLTBhZjc2NTE5MTZjZDQzZGQ4NDQ4ZWIyMTFjODAzMTljLWI3YWQ2YjcxNjkyMDMzMzEtMDEiLCJhY3Rpb25fdHlwZV92ZXJzaW9uIjoiMDEyMzQ1Njc4OWFiY2RlZiIsInBhcmFtcyI6eyJjaWRyIjoiMjAzLjAuMTEzLjAvMjQiLCJ0dGwiOjg2NDAwLCJnYXRld2F5IjoiZ3ctMSIsImV2aWRlbmNlIjoiYWxlcnQ6NDIifSwiYXR0YWNobWVudHMiOltdLCJjYXJkX3RlbXBsYXRlIjoxLCJjYXJkX3NoYTI1NiI6IjQ4ZTBjYWRjZTI5OGRlNTE3MWVkNmE1YzM1ZDYxMTRiZDVjN2Q4YjAxODYxN2ZjZjYzOTRmOWVlMmNlMzY1ZDQifQ\",\"sig\":\"7HUdEv6PKCzDeGCyvk6E2vpNQfI38Bv8h_QbYhNdqqUTd7_LaJLXOwVBC_-UmnYjZV3BtRCbrc5GbVgdkzfKCQ\"}","now":1800000010,"min_approvers":2,"expect":"ok","card":"{\"template\":1,\"action\":{\"id\":\"block_ip\",\"version\":\"0123456789abcdef\",\"description\":\"게이트웨이에서 IP 대역을 만료 시각까지 차단한다\",\"risk\":\"high\",\"revert_kind\":\"action_and_expiry\",\"revert_action\":\"unblock_ip\",\"target\":\"203.0.113.0/24\",\"bound_sha\":\"\",\"params\":[{\"name\":\"cidr\",\"type\":\"cidr\",\"value\":\"203.0.113.0/24\"},{\"name\":\"ttl\",\"type\":\"duration\",\"value\":86400},{\"name\":\"gateway\",\"type\":\"enum\",\"value\":\"gw-1\"},{\"name\":\"evidence\",\"type\":\"object_ref\",\"value\":\"alert:42\"}],\"attachments\":[]},\"untrusted\":{\"reason\":\"vector\"}}"},
  {"name":"params 정수 경계","envelope":"{\"v\":2,\"key_id\":\"bot-approval-test\",\"payload\":\"eyJwcm9wb3NhbF9pZCI6InByb3AtMDAwMSIsImFjdGlvbiI6ImNyZWF0ZV9pc3N1ZSIsInRhcmdldCI6ImFpLXdvcmtraXQvYm90LWd1YXJkIiwicmVhc29uIjoidmVjdG9yIiwiYm91bmRfc2hhIjoiIiwiYXBwcm92ZXJzIjpbImFsaWNlIl0sImFwcHJvdmVkX2F0IjoxODAwMDAwMDAwLCJleHBpcmVzX2F0IjoxODAwMDAzNjAwLCJub25jZSI6IjAwMTEyMjMzNDQ1NTY2Nzc4ODk5YWFiYmNjZGRlZWZmIiwidHJhY2VwYXJlbnQiOiIwMC0wYWY3NjUxOTE2Y2Q0M2RkODQ0OGViMjExYzgwMzE5Yy1iN2FkNmI3MTY5MjAzMzMxLTAxIiwiYWN0aW9uX3R5cGVfdmVyc2lvbiI6IjAxMjM0NTY3ODlhYmNkZWYiLCJwYXJhbXMiOnsiemVybyI6MCwibWF4Ijo5MDA3MTk5MjU0NzQwOTkxLCJtaW4iOi05MDA3MTk5MjU0NzQwOTkxfSwiYXR0YWNobWVudHMiOltdLCJjYXJkX3RlbXBsYXRlIjoxLCJjYXJkX3NoYTI1NiI6IjUwMzI0NzhkNjVjOTZjMWYyZjU3YTEyY2Q3NjVlYmY0MDY1ZjE2NWM1MTcyODhjYjQ0N2E3ZmEyYjZmZTcwNzcifQ\",\"sig\":\"oqHxUNWbjs7fCkqL3vqei7IaBmmB8vz1cwbxkVt89RbMp0Vilv2p2ydDAwKPJ95xyHXoEQfs_YP6L_wGeZwBBg\"}","now":1800000010,"min_approvers":1,"expect":"ok","card":"{\"template\":1,\"action\":{\"id\":\"create_issue\",\"version\":\"0123456789abcdef\",\"description\":\"이슈를 만든다\",\"risk\":\"medium\",\"revert_kind\":\"action\",\"revert_action\":\"close_issue\",\"target\":\"ai-workkit/bot-guard\",\"bound_sha\":\"\",\"params\":[{\"name\":\"zero\",\"type\":\"int\",\"value\":0},{\"name\":\"max\",\"type\":\"int\",\"value\":9007199254740991},{\"name\":\"min\",\"type\":\"int\",\"value\":-9007199254740991}],\"attachments\":[]},\"untrusted\":{\"reason\":\"vector\"}}"},
  {"name":"문자열 이스케이프","envelope":"{\"v\":2,\"key_id\":\"bot-approval-test\",\"payload\":\"eyJwcm9wb3NhbF9pZCI6InByb3AtMDAwMSIsImFjdGlvbiI6ImNyZWF0ZV9pc3N1ZSIsInRhcmdldCI6ImFpLXdvcmtraXQvYm90LWd1YXJkIiwicmVhc29uIjoi7ZWc6riAIDxiPiZcIlxcL1xuXHTigKh_XHUwMDAxIiwiYm91bmRfc2hhIjoiIiwiYXBwcm92ZXJzIjpbImFsaWNlIl0sImFwcHJvdmVkX2F0IjoxODAwMDAwMDAwLCJleHBpcmVzX2F0IjoxODAwMDAzNjAwLCJub25jZSI6IjAwMTEyMjMzNDQ1NTY2Nzc4ODk5YWFiYmNjZGRlZWZmIiwidHJhY2VwYXJlbnQiOiIwMC0wYWY3NjUxOTE2Y2Q0M2RkODQ0OGViMjExYzgwMzE5Yy1iN2FkNmI3MTY5MjAzMzMxLTAxIiwiYWN0aW9uX3R5cGVfdmVyc2lvbiI6IjAxMjM0NTY3ODlhYmNkZWYiLCJwYXJhbXMiOnsidGl0bGUiOiJhPGI-JmMiLCJib2R5Ijoi7LKrIOykhFxu65GY7Ke4IOykhFxiXGZcclx1MDAxZiJ9LCJhdHRhY2htZW50cyI6W10sImNhcmRfdGVtcGxhdGUiOjEsImNhcmRfc2hhMjU2IjoiNzM0YzU4Zjk4YTI3Nzg3MGU0NTA2ZWJmNDE4OTViZGQ5Y2MxOTFkYTZhYzg5MTExODNlOTc5NTRjZjgzMjE0NSJ9\",\"sig\":\"_iIi-aIS7ptv_JghFLCXDAr7ikbh4t9CaSLuHd9OCKMh_4QsIAIcHFHO5WlRevAgjrieBXrtj3VHw76iTS1nDQ\"}","now":1800000010,"min_approvers":1,"expect":"ok","card":"{\"template\":1,\"action\":{\"id\":\"create_issue\",\"version\":\"0123456789abcdef\",\"description\":\"이슈를 만든다\",\"risk\":\"medium\",\"revert_kind\":\"action\",\"revert_action\":\"close_issue\",\"target\":\"ai-workkit/bot-guard\",\"bound_sha\":\"\",\"params\":[{\"name\":\"title\",\"type\":\"string\",\"value\":\"a<b>&c\"},{\"name\":\"body\",\"type\":\"markdown\",\"value\":\"첫 줄\\n둘째 줄\\b\\f\\r\\u001f\"}],\"attachments\":[]},\"untrusted\":{\"reason\":\"한글 <b>&\\\"\\\\/\\n\\t \\u0001\"}}"},
  {"name":"정책 승인과 첨부","envelope":"{\"v\":2,\"key_id\":\"bot-approval-test\",\"payload\":\"eyJwcm9wb3NhbF9pZCI6InByb3AtMDAwMSIsImFjdGlvbiI6InBvc3RfcmV2aWV3X2NvbW1lbnQiLCJ0YXJnZXQiOiJwcjphaS13b3Jra2l0L2JvdC1ndWFyZCMyNCIsInJlYXNvbiI6InZlY3RvciIsImJvdW5kX3NoYSI6IjAxMjM0NTY3ODlhYmNkZWYwMTIzNDU2Nzg5YWJjZGVmMDEyMzQ1NjciLCJhcHByb3ZlcnMiOlsicG9saWN5OnBvc3RfcmV2aWV3X2NvbW1lbnRAMDEyMzQ1Njc4OWFiY2RlZiJdLCJhcHByb3ZlZF9hdCI6MTgwMDAwMDAwMCwiZXhwaXJlc19hdCI6MTgwMDAwMzYwMCwibm9uY2UiOiIwMDExMjIzMzQ0NTU2Njc3ODg5OWFhYmJjY2RkZWVmZiIsInRyYWNlcGFyZW50IjoiMDAtMGFmNzY1MTkxNmNkNDNkZDg0NDhlYjIxMWM4MDMxOWMtYjdhZDZiNzE2OTIwMzMzMS0wMSIsImFjdGlvbl90eXBlX3ZlcnNpb24iOiIwMTIzNDU2Nzg5YWJjZGVmIiwicGFyYW1zIjp7InByIjoicHI6YWktd29ya2tpdC9ib3QtZ3VhcmQjMjQiLCJoZWFkX3NoYSI6IjAxMjM0NTY3ODlhYmNkZWYwMTIzNDU2Nzg5YWJjZGVmMDEyMzQ1NjciLCJjb21tZW50cyI6ImNvbW1lbnRzLmpzb24iLCJzdW1tYXJ5Ijoi7JqU7JW9In0sImF0dGFjaG1lbnRzIjpbeyJuYW1lIjoiY29tbWVudHMuanNvbiIsInNoYTI1NiI6IjRmNTNjZGExOGMyYmFhMGMwMzU0YmI1ZjlhM2VjYmU1ZWQxMmFiNGQ4ZTExYmE4NzNjMmYxMTE2MTIwMmI5NDUiLCJzaXplIjoyfV0sImNhcmRfdGVtcGxhdGUiOjEsImNhcmRfc2hhMjU2IjoiZWFlMGRkZjAwMDc1NjkxMjY4ZjA4Zjc2MjJiN2E0NGJiMWVjYzM2NGY1OTUwMTA0MmJlMjQzMmZjZWRjN2NjMCJ9\",\"sig\":\"qGdq5SN4G13Ru973m8rNduEvdXP0n3XBFEX89mWikfXFG_yrSFFgp7tcChvXNkk3oswEgrodmQuwD2uHDSeaBg\"}","now":1800000010,"min_approvers":1,"expect":"ok","card":"{\"template\":1,\"action\":{\"id\":\"post_review_comment\",\"version\":\"0123456789abcdef\",\"description\":\"PR에 리뷰 댓글을 올린다\",\"risk\":\"low\",\"revert_kind\":\"action\",\"revert_action\":\"dismiss_review_comment\",\"target\":\"pr:ai-workkit/bot-guard#24\",\"bound_sha\":\"0123456789abcdef0123456789abcdef01234567\",\"params\":[{\"name\":\"pr\",\"type\":\"object_ref\",\"value\":\"pr:ai-workkit/bot-guard#24\"},{\"name\":\"head_sha\",\"type\":\"sha\",\"value\":\"0123456789abcdef0123456789abcdef01234567\"},{\"name\":\"comments\",\"type\":\"attachment\",\"value\":\"comments.json\"},{\"name\":\"summary\",\"type\":\"markdown\",\"value\":\"요약\"}],\"attachments\":[{\"name\":\"comments.json\",\"sha256\":\"4f53cda18c2baa0c0354bb5f9a3ecbe5ed12ab4d8e11ba873c2f11161202b945\",\"size\":2}]},\"untrusted\":{\"reason\":\"vector\"}}"},
  {"name":"params 문자열 배열","envelope":"{\"v\":2,\"key_id\":\"bot-approval-test\",\"payload\":\"eyJwcm9wb3NhbF9pZCI6InByb3AtMDAwMSIsImFjdGlvbiI6ImNyZWF0ZV9pc3N1ZSIsInRhcmdldCI6ImFpLXdvcmtraXQvYm90LWd1YXJkIiwicmVhc29uIjoidmVjdG9yIiwiYm91bmRfc2hhIjoiIiwiYXBwcm92ZXJzIjpbImFsaWNlIl0sImFwcHJvdmVkX2F0IjoxODAwMDAwMDAwLCJleHBpcmVzX2F0IjoxODAwMDAzNjAwLCJub25jZSI6IjAwMTEyMjMzNDQ1NTY2Nzc4ODk5YWFiYmNjZGRlZWZmIiwidHJhY2VwYXJlbnQiOiIwMC0wYWY3NjUxOTE2Y2Q0M2RkODQ0OGViMjExYzgwMzE5Yy1iN2FkNmI3MTY5MjAzMzMxLTAxIiwiYWN0aW9uX3R5cGVfdmVyc2lvbiI6IjAxMjM0NTY3ODlhYmNkZWYiLCJwYXJhbXMiOnsidGl0bGUiOiLripDrprAg7JeU65Oc7Y-s7J247Yq4IiwibGFiZWxzIjpbInAxIiwiYnVnIl19LCJhdHRhY2htZW50cyI6W10sImNhcmRfdGVtcGxhdGUiOjEsImNhcmRfc2hhMjU2IjoiZWVjNzBhNDg3Nzc4YjNjZjBiYjJmNmQ1MGM0YTlkYjUzODVkNTVhYTA0OGFhMmEyN2E2ZmJhYjFkY2Q2ODVhMCJ9\",\"sig\":\"kAEsEptXPTzNW6z0BCy-PN8kKuNATnzklwq6HA7B74n7bJUHCiidXjXrSdIf0lFEDfufqVbJKa7-rwkSvoFhBw\"}","now":1800000010,"min_approvers":1,"expect":"ok","card":"{\"template\":1,\"action\":{\"id\":\"create_issue\",\"version\":\"0123456789abcdef\",\"description\":\"이슈를 만든다\",\"risk\":\"medium\",\"revert_kind\":\"action\",\"revert_action\":\"close_issue\",\"target\":\"ai-workkit/bot-guard\",\"bound_sha\":\"\",\"params\":[{\"name\":\"title\",\"type\":\"string\",\"value\":\"느린 엔드포인트\"},{\"name\":\"labels\",\"type\":\"string_list\",\"value\":[\"p1\",\"bug\"]}],\"attachments\":[]},\"untrusted\":{\"reason\":\"vector\"}}"},
  {"name":"params 순서 뒤바뀜","envelope":"{\"v\":2,\"key_id\":\"bot-approval-test\",\"payload\":\"eyJwcm9wb3NhbF9pZCI6InByb3AtMDAwMSIsImFjdGlvbiI6ImNyZWF0ZV9pc3N1ZSIsInRhcmdldCI6ImFpLXdvcmtraXQvYm90LWd1YXJkIiwicmVhc29uIjoidmVjdG9yIiwiYm91bmRfc2hhIjoiIiwiYXBwcm92ZXJzIjpbImFsaWNlIl0sImFwcHJvdmVkX2F0IjoxODAwMDAwMDAwLCJleHBpcmVzX2F0IjoxODAwMDAzNjAwLCJub25jZSI6IjAwMTEyMjMzNDQ1NTY2Nzc4ODk5YWFiYmNjZGRlZWZmIiwidHJhY2VwYXJlbnQiOiIwMC0wYWY3NjUxOTE2Y2Q0M2RkODQ0OGViMjExYzgwMzE5Yy1iN2FkNmI3MTY5MjAzMzMxLTAxIiwiYWN0aW9uX3R5cGVfdmVyc2lvbiI6IjAxMjM0NTY3ODlhYmNkZWYiLCJwYXJhbXMiOnsibGFiZWxzIjpbInAxIiwiYnVnIl0sInRpdGxlIjoi64qQ66awIOyXlOuTnO2PrOyduO2KuCJ9LCJhdHRhY2htZW50cyI6W10sImNhcmRfdGVtcGxhdGUiOjEsImNhcmRfc2hhMjU2IjoiZWVjNzBhNDg3Nzc4YjNjZjBiYjJmNmQ1MGM0YTlkYjUzODVkNTVhYTA0OGFhMmEyN2E2ZmJhYjFkY2Q2ODVhMCJ9\",\"sig\":\"8jEbqw_m9VUUGnwD38PFMy9i2SmzyehV37UfGyOkeCZUmDWxdZWIUdaY0DU-O9ZOLQTsmy-UC3FK2aKeY0veAA\"}","now":1800000010,"min_approvers":1,"expect":"ok","card":"{\"template\":1,\"action\":{\"id\":\"create_issue\",\"version\":\"0123456789abcdef\",\"description\":\"이슈를 만든다\",\"risk\":\"medium\",\"revert_kind\":\"action\",\"revert_action\":\"close_issue\",\"target\":\"ai-workkit/bot-guard\",\"bound_sha\":\"\",\"params\":[{\"name\":\"title\",\"type\":\"string\",\"value\":\"느린 엔드포인트\"},{\"name\":\"labels\",\"type\":\"string_list\",\"value\":[\"p1\",\"bug\"]}],\"attachments\":[]},\"untrusted\":{\"reason\":\"vector\"}}"},
  {"name":"필드 변조","envelope":"{\"v\":2,\"key_id\":\"bot-approval-test\",\"payload\":\"eyJwcm9wb3NhbF9pZCI6InByb3AtMDAwMSIsImFjdGlvbiI6ImNyZWF0ZV9pc3N1ZSIsInRhcmdldCI6ImFpLXdvcmtraXQvYm90LWd1YXJEIiwicmVhc29uIjoidmVjdG9yIiwiYm91bmRfc2hhIjoiIiwiYXBwcm92ZXJzIjpbImFsaWNlIl0sImFwcHJvdmVkX2F0IjoxODAwMDAwMDAwLCJleHBpcmVzX2F0IjoxODAwMDAzNjAwLCJub25jZSI6IjAwMTEyMjMzNDQ1NTY2Nzc4ODk5YWFiYmNjZGRlZWZmIiwidHJhY2VwYXJlbnQiOiIwMC0wYWY3NjUxOTE2Y2Q0M2RkODQ0OGViMjExYzgwMzE5Yy1iN2FkNmI3MTY5MjAzMzMxLTAxIiwiYWN0aW9uX3R5cGVfdmVyc2lvbiI6IjAxMjM0NTY3ODlhYmNkZWYiLCJwYXJhbXMiOnt9LCJhdHRhY2htZW50cyI6W10sImNhcmRfdGVtcGxhdGUiOjEsImNhcmRfc2hhMjU2IjoiZGNhODQ5YTg5OWJmNzBjODJkZjM1MjNhNWU3NmRjNjk3M2Y1ZjE1YjA1MzRjMDg0ZjQ2YzgwOGQwNWM5ZWE3ZCJ9\",\"sig\":\"XS-Qb52c4MkWF4e4sUn-8W68UW54isdrvgJNvHeXTtuiITltqeIy0AiS4YwiPG1v96Lxlss5Aava4I_VT-94Cw\"}","now":1800000010,"min_approvers":1,"expect":"bad_signature","card":""},
  {"name":"card_sha256 변조","envelope":"{\"v\":2,\"key_id\":\"bot-approval-test\",\"payload\":\"eyJwcm9wb3NhbF9pZCI6InByb3AtMDAwMSIsImFjdGlvbiI6ImNyZWF0ZV9pc3N1ZSIsInRhcmdldCI6ImFpLXdvcmtraXQvYm90LWd1YXJkIiwicmVhc29uIjoidmVjdG9yIiwiYm91bmRfc2hhIjoiIiwiYXBwcm92ZXJzIjpbImFsaWNlIl0sImFwcHJvdmVkX2F0IjoxODAwMDAwMDAwLCJleHBpcmVzX2F0IjoxODAwMDAzNjAwLCJub25jZSI6IjAwMTEyMjMzNDQ1NTY2Nzc4ODk5YWFiYmNjZGRlZWZmIiwidHJhY2VwYXJlbnQiOiIwMC0wYWY3NjUxOTE2Y2Q0M2RkODQ0OGViMjExYzgwMzE5Yy1iN2FkNmI3MTY5MjAzMzMxLTAxIiwiYWN0aW9uX3R5cGVfdmVyc2lvbiI6IjAxMjM0NTY3ODlhYmNkZWYiLCJwYXJhbXMiOnt9LCJhdHRhY2htZW50cyI6W10sImNhcmRfdGVtcGxhdGUiOjEsImNhcmRfc2hhMjU2IjoiMDAwMDAwMDAwMDAwMDAwMDAwMDAwMDAwMDAwMDAwMDAwMDAwMDAwMDAwMDAwMDAwMDAwMDAwMDAwMDAwMDAwMCJ9\",\"sig\":\"XS-Qb52c4MkWF4e4sUn-8W68UW54isdrvgJNvHeXTtuiITltqeIy0AiS4YwiPG1v96Lxlss5Aava4I_VT-94Cw\"}","now":1800000010,"min_approvers":1,"expect":"bad_signature","card":""},
  {"name":"card_template 변조","envelope":"{\"v\":2,\"key_id\":\"bot-approval-test\",\"payload\":\"eyJwcm9wb3NhbF9pZCI6InByb3AtMDAwMSIsImFjdGlvbiI6ImNyZWF0ZV9pc3N1ZSIsInRhcmdldCI6ImFpLXdvcmtraXQvYm90LWd1YXJkIiwicmVhc29uIjoidmVjdG9yIiwiYm91bmRfc2hhIjoiIiwiYXBwcm92ZXJzIjpbImFsaWNlIl0sImFwcHJvdmVkX2F0IjoxODAwMDAwMDAwLCJleHBpcmVzX2F0IjoxODAwMDAzNjAwLCJub25jZSI6IjAwMTEyMjMzNDQ1NTY2Nzc4ODk5YWFiYmNjZGRlZWZmIiwidHJhY2VwYXJlbnQiOiIwMC0wYWY3NjUxOTE2Y2Q0M2RkODQ0OGViMjExYzgwMzE5Yy1iN2FkNmI3MTY5MjAzMzMxLTAxIiwiYWN0aW9uX3R5cGVfdmVyc2lvbiI6IjAxMjM0NTY3ODlhYmNkZWYiLCJwYXJhbXMiOnt9LCJhdHRhY2htZW50cyI6W10sImNhcmRfdGVtcGxhdGUiOjIsImNhcmRfc2hhMjU2IjoiZGNhODQ5YTg5OWJmNzBjODJkZjM1MjNhNWU3NmRjNjk3M2Y1ZjE1YjA1MzRjMDg0ZjQ2YzgwOGQwNWM5ZWE3ZCJ9\",\"sig\":\"XS-Qb52c4MkWF4e4sUn-8W68UW54isdrvgJNvHeXTtuiITltqeIy0AiS4YwiPG1v96Lxlss5Aava4I_VT-94Cw\"}","now":1800000010,"min_approvers":1,"expect":"bad_signature","card":""},
  {"name":"action_type_version 변조","envelope":"{\"v\":2,\"key_id\":\"bot-approval-test\",\"payload\":\"eyJwcm9wb3NhbF9pZCI6InByb3AtMDAwMSIsImFjdGlvbiI6ImNyZWF0ZV9pc3N1ZSIsInRhcmdldCI6ImFpLXdvcmtraXQvYm90LWd1YXJkIiwicmVhc29uIjoidmVjdG9yIiwiYm91bmRfc2hhIjoiIiwiYXBwcm92ZXJzIjpbImFsaWNlIl0sImFwcHJvdmVkX2F0IjoxODAwMDAwMDAwLCJleHBpcmVzX2F0IjoxODAwMDAzNjAwLCJub25jZSI6IjAwMTEyMjMzNDQ1NTY2Nzc4ODk5YWFiYmNjZGRlZWZmIiwidHJhY2VwYXJlbnQiOiIwMC0wYWY3NjUxOTE2Y2Q0M2RkODQ0OGViMjExYzgwMzE5Yy1iN2FkNmI3MTY5MjAzMzMxLTAxIiwiYWN0aW9uX3R5cGVfdmVyc2lvbiI6ImZlZGNiYTk4NzY1NDMyMTAiLCJwYXJhbXMiOnt9LCJhdHRhY2htZW50cyI6W10sImNhcmRfdGVtcGxhdGUiOjEsImNhcmRfc2hhMjU2IjoiZGNhODQ5YTg5OWJmNzBjODJkZjM1MjNhNWU3NmRjNjk3M2Y1ZjE1YjA1MzRjMDg0ZjQ2YzgwOGQwNWM5ZWE3ZCJ9\",\"sig\":\"XS-Qb52c4MkWF4e4sUn-8W68UW54isdrvgJNvHeXTtuiITltqeIy0AiS4YwiPG1v96Lxlss5Aava4I_VT-94Cw\"}","now":1800000010,"min_approvers":1,"expect":"bad_signature","card":""},
  {"name":"v1 접두사로 서명","envelope":"{\"v\":2,\"key_id\":\"bot-approval-test\",\"payload\":\"eyJwcm9wb3NhbF9pZCI6InByb3AtMDAwMSIsImFjdGlvbiI6ImNyZWF0ZV9pc3N1ZSIsInRhcmdldCI6ImFpLXdvcmtraXQvYm90LWd1YXJkIiwicmVhc29uIjoidmVjdG9yIiwiYm91bmRfc2hhIjoiIiwiYXBwcm92ZXJzIjpbImFsaWNlIl0sImFwcHJvdmVkX2F0IjoxODAwMDAwMDAwLCJleHBpcmVzX2F0IjoxODAwMDAzNjAwLCJub25jZSI6IjAwMTEyMjMzNDQ1NTY2Nzc4ODk5YWFiYmNjZGRlZWZmIiwidHJhY2VwYXJlbnQiOiIwMC0wYWY3NjUxOTE2Y2Q0M2RkODQ0OGViMjExYzgwMzE5Yy1iN2FkNmI3MTY5MjAzMzMxLTAxIiwiYWN0aW9uX3R5cGVfdmVyc2lvbiI6IjAxMjM0NTY3ODlhYmNkZWYiLCJwYXJhbXMiOnt9LCJhdHRhY2htZW50cyI6W10sImNhcmRfdGVtcGxhdGUiOjEsImNhcmRfc2hhMjU2IjoiZGNhODQ5YTg5OWJmNzBjODJkZjM1MjNhNWU3NmRjNjk3M2Y1ZjE1YjA1MzRjMDg0ZjQ2YzgwOGQwNWM5ZWE3ZCJ9\",\"sig\":\"bQse5p7wXx1N3xGnbgtQZMdMIX0fJM8OCmPVcKqXLKPwEDw4QjFYkJX3jNs73AzvnKq9nF1fBTNDE6JO02xcDw\"}","now":1800000010,"min_approvers":1,"expect":"bad_signature","card":""},
  {"name":"봉투 버전 1","envelope":"{\"v\":1,\"key_id\":\"bot-approval-test\",\"payload\":\"eyJwcm9wb3NhbF9pZCI6InByb3AtMDAwMSIsImFjdGlvbiI6ImNyZWF0ZV9pc3N1ZSIsInRhcmdldCI6ImFpLXdvcmtraXQvYm90LWd1YXJkIiwicmVhc29uIjoidmVjdG9yIiwiYm91bmRfc2hhIjoiIiwiYXBwcm92ZXJzIjpbImFsaWNlIl0sImFwcHJvdmVkX2F0IjoxODAwMDAwMDAwLCJleHBpcmVzX2F0IjoxODAwMDAzNjAwLCJub25jZSI6IjAwMTEyMjMzNDQ1NTY2Nzc4ODk5YWFiYmNjZGRlZWZmIiwidHJhY2VwYXJlbnQiOiIwMC0wYWY3NjUxOTE2Y2Q0M2RkODQ0OGViMjExYzgwMzE5Yy1iN2FkNmI3MTY5MjAzMzMxLTAxIiwiYWN0aW9uX3R5cGVfdmVyc2lvbiI6IjAxMjM0NTY3ODlhYmNkZWYiLCJwYXJhbXMiOnt9LCJhdHRhY2htZW50cyI6W10sImNhcmRfdGVtcGxhdGUiOjEsImNhcmRfc2hhMjU2IjoiZGNhODQ5YTg5OWJmNzBjODJkZjM1MjNhNWU3NmRjNjk3M2Y1ZjE1YjA1MzRjMDg0ZjQ2YzgwOGQwNWM5ZWE3ZCJ9\",\"sig\":\"bQse5p7wXx1N3xGnbgtQZMdMIX0fJM8OCmPVcKqXLKPwEDw4QjFYkJX3jNs73AzvnKq9nF1fBTNDE6JO02xcDw\"}","now":1800000010,"min_approvers":1,"expect":"unsupported_version","card":""},
  {"name":"만료","envelope":"{\"v\":2,\"key_id\":\"bot-approval-test\",\"payload\":\"eyJwcm9wb3NhbF9pZCI6InByb3AtMDAwMSIsImFjdGlvbiI6ImNyZWF0ZV9pc3N1ZSIsInRhcmdldCI6ImFpLXdvcmtraXQvYm90LWd1YXJkIiwicmVhc29uIjoidmVjdG9yIiwiYm91bmRfc2hhIjoiIiwiYXBwcm92ZXJzIjpbImFsaWNlIl0sImFwcHJvdmVkX2F0IjoxODAwMDAwMDAwLCJleHBpcmVzX2F0IjoxODAwMDAzNjAwLCJub25jZSI6IjAwMTEyMjMzNDQ1NTY2Nzc4ODk5YWFiYmNjZGRlZWZmIiwidHJhY2VwYXJlbnQiOiIwMC0wYWY3NjUxOTE2Y2Q0M2RkODQ0OGViMjExYzgwMzE5Yy1iN2FkNmI3MTY5MjAzMzMxLTAxIiwiYWN0aW9uX3R5cGVfdmVyc2lvbiI6IjAxMjM0NTY3ODlhYmNkZWYiLCJwYXJhbXMiOnt9LCJhdHRhY2htZW50cyI6W10sImNhcmRfdGVtcGxhdGUiOjEsImNhcmRfc2hhMjU2IjoiZGNhODQ5YTg5OWJmNzBjODJkZjM1MjNhNWU3NmRjNjk3M2Y1ZjE1YjA1MzRjMDg0ZjQ2YzgwOGQwNWM5ZWE3ZCJ9\",\"sig\":\"XS-Qb52c4MkWF4e4sUn-8W68UW54isdrvgJNvHeXTtuiITltqeIy0AiS4YwiPG1v96Lxlss5Aava4I_VT-94Cw\"}","now":1800003600,"min_approvers":1,"expect":"expired","card":""},
  {"name":"승인자 부족","envelope":"{\"v\":2,\"key_id\":\"bot-approval-test\",\"payload\":\"eyJwcm9wb3NhbF9pZCI6InByb3AtMDAwMSIsImFjdGlvbiI6ImNyZWF0ZV9pc3N1ZSIsInRhcmdldCI6ImFpLXdvcmtraXQvYm90LWd1YXJkIiwicmVhc29uIjoidmVjdG9yIiwiYm91bmRfc2hhIjoiIiwiYXBwcm92ZXJzIjpbImFsaWNlIl0sImFwcHJvdmVkX2F0IjoxODAwMDAwMDAwLCJleHBpcmVzX2F0IjoxODAwMDAzNjAwLCJub25jZSI6IjAwMTEyMjMzNDQ1NTY2Nzc4ODk5YWFiYmNjZGRlZWZmIiwidHJhY2VwYXJlbnQiOiIwMC0wYWY3NjUxOTE2Y2Q0M2RkODQ0OGViMjExYzgwMzE5Yy1iN2FkNmI3MTY5MjAzMzMxLTAxIiwiYWN0aW9uX3R5cGVfdmVyc2lvbiI6IjAxMjM0NTY3ODlhYmNkZWYiLCJwYXJhbXMiOnt9LCJhdHRhY2htZW50cyI6W10sImNhcmRfdGVtcGxhdGUiOjEsImNhcmRfc2hhMjU2IjoiZGNhODQ5YTg5OWJmNzBjODJkZjM1MjNhNWU3NmRjNjk3M2Y1ZjE1YjA1MzRjMDg0ZjQ2YzgwOGQwNWM5ZWE3ZCJ9\",\"sig\":\"XS-Qb52c4MkWF4e4sUn-8W68UW54isdrvgJNvHeXTtuiITltqeIy0AiS4YwiPG1v96Lxlss5Aava4I_VT-94Cw\"}","now":1800000010,"min_approvers":2,"expect":"too_few_approvers","card":""},
  {"name":"payload 모르는 필드","envelope":"{\"v\":2,\"key_id\":\"bot-approval-test\",\"payload\":\"eyJleHRyYSI6MSwicHJvcG9zYWxfaWQiOiJwcm9wLTAwMDEiLCJhY3Rpb24iOiJjcmVhdGVfaXNzdWUiLCJ0YXJnZXQiOiJhaS13b3Jra2l0L2JvdC1ndWFyZCIsInJlYXNvbiI6InZlY3RvciIsImJvdW5kX3NoYSI6IiIsImFwcHJvdmVycyI6WyJhbGljZSJdLCJhcHByb3ZlZF9hdCI6MTgwMDAwMDAwMCwiZXhwaXJlc19hdCI6MTgwMDAwMzYwMCwibm9uY2UiOiIwMDExMjIzMzQ0NTU2Njc3ODg5OWFhYmJjY2RkZWVmZiIsInRyYWNlcGFyZW50IjoiMDAtMGFmNzY1MTkxNmNkNDNkZDg0NDhlYjIxMWM4MDMxOWMtYjdhZDZiNzE2OTIwMzMzMS0wMSIsImFjdGlvbl90eXBlX3ZlcnNpb24iOiIwMTIzNDU2Nzg5YWJjZGVmIiwicGFyYW1zIjp7fSwiYXR0YWNobWVudHMiOltdLCJjYXJkX3RlbXBsYXRlIjoxLCJjYXJkX3NoYTI1NiI6ImRjYTg0OWE4OTliZjcwYzgyZGYzNTIzYTVlNzZkYzY5NzNmNWYxNWIwNTM0YzA4NGY0NmM4MDhkMDVjOWVhN2QifQ\",\"sig\":\"dSRy-xsXvpvIjECYDIMUJqtklLuijaUt_I6b0tF8vGJiqc03hN9vN6CLNgjROCwobaeEHXatjT9XXiQHBuEcDg\"}","now":1800000010,"min_approvers":1,"expect":"malformed_payload","card":""},
  {"name":"payload 필드 누락","envelope":"{\"v\":2,\"key_id\":\"bot-approval-test\",\"payload\":\"eyJwcm9wb3NhbF9pZCI6InByb3AtMDAwMSIsImFjdGlvbiI6ImNyZWF0ZV9pc3N1ZSIsInRhcmdldCI6ImFpLXdvcmtraXQvYm90LWd1YXJkIiwicmVhc29uIjoidmVjdG9yIiwiYm91bmRfc2hhIjoiIiwiYXBwcm92ZXJzIjpbImFsaWNlIl0sImFwcHJvdmVkX2F0IjoxODAwMDAwMDAwLCJleHBpcmVzX2F0IjoxODAwMDAzNjAwLCJub25jZSI6IjAwMTEyMjMzNDQ1NTY2Nzc4ODk5YWFiYmNjZGRlZWZmIiwidHJhY2VwYXJlbnQiOiIwMC0wYWY3NjUxOTE2Y2Q0M2RkODQ0OGViMjExYzgwMzE5Yy1iN2FkNmI3MTY5MjAzMzMxLTAxIiwiYWN0aW9uX3R5cGVfdmVyc2lvbiI6IjAxMjM0NTY3ODlhYmNkZWYiLCJwYXJhbXMiOnt9LCJjYXJkX3RlbXBsYXRlIjoxLCJjYXJkX3NoYTI1NiI6ImRjYTg0OWE4OTliZjcwYzgyZGYzNTIzYTVlNzZkYzY5NzNmNWYxNWIwNTM0YzA4NGY0NmM4MDhkMDVjOWVhN2QifQ\",\"sig\":\"ymxnyAaob7J0pE3VZjy9tAPQ3xfFXm2GLd-gXOqbeANzNUmuuN0Pjl0Z2inJgy6KoF7bW0AU4jZXwlgtdLsNCA\"}","now":1800000010,"min_approvers":1,"expect":"malformed_payload","card":""},
  {"name":"card_sha256 누락","envelope":"{\"v\":2,\"key_id\":\"bot-approval-test\",\"payload\":\"eyJwcm9wb3NhbF9pZCI6InByb3AtMDAwMSIsImFjdGlvbiI6ImNyZWF0ZV9pc3N1ZSIsInRhcmdldCI6ImFpLXdvcmtraXQvYm90LWd1YXJkIiwicmVhc29uIjoidmVjdG9yIiwiYm91bmRfc2hhIjoiIiwiYXBwcm92ZXJzIjpbImFsaWNlIl0sImFwcHJvdmVkX2F0IjoxODAwMDAwMDAwLCJleHBpcmVzX2F0IjoxODAwMDAzNjAwLCJub25jZSI6IjAwMTEyMjMzNDQ1NTY2Nzc4ODk5YWFiYmNjZGRlZWZmIiwidHJhY2VwYXJlbnQiOiIwMC0wYWY3NjUxOTE2Y2Q0M2RkODQ0OGViMjExYzgwMzE5Yy1iN2FkNmI3MTY5MjAzMzMxLTAxIiwiYWN0aW9uX3R5cGVfdmVyc2lvbiI6IjAxMjM0NTY3ODlhYmNkZWYiLCJwYXJhbXMiOnt9LCJhdHRhY2htZW50cyI6W10sImNhcmRfdGVtcGxhdGUiOjF9\",\"sig\":\"kJ9EwR0dG0DsAcLKOXGRHU_cwWubgB5HAlBsGENMrmQGMAJ9dIJUFCLi3dO-4tntJa0s7cj0HyDEZ5qeEFwuAg\"}","now":1800000010,"min_approvers":1,"expect":"malformed_payload","card":""},
  {"name":"card_template 누락","envelope":"{\"v\":2,\"key_id\":\"bot-approval-test\",\"payload\":\"eyJwcm9wb3NhbF9pZCI6InByb3AtMDAwMSIsImFjdGlvbiI6ImNyZWF0ZV9pc3N1ZSIsInRhcmdldCI6ImFpLXdvcmtraXQvYm90LWd1YXJkIiwicmVhc29uIjoidmVjdG9yIiwiYm91bmRfc2hhIjoiIiwiYXBwcm92ZXJzIjpbImFsaWNlIl0sImFwcHJvdmVkX2F0IjoxODAwMDAwMDAwLCJleHBpcmVzX2F0IjoxODAwMDAzNjAwLCJub25jZSI6IjAwMTEyMjMzNDQ1NTY2Nzc4ODk5YWFiYmNjZGRlZWZmIiwidHJhY2VwYXJlbnQiOiIwMC0wYWY3NjUxOTE2Y2Q0M2RkODQ0OGViMjExYzgwMzE5Yy1iN2FkNmI3MTY5MjAzMzMxLTAxIiwiYWN0aW9uX3R5cGVfdmVyc2lvbiI6IjAxMjM0NTY3ODlhYmNkZWYiLCJwYXJhbXMiOnt9LCJhdHRhY2htZW50cyI6W10sImNhcmRfc2hhMjU2IjoiZGNhODQ5YTg5OWJmNzBjODJkZjM1MjNhNWU3NmRjNjk3M2Y1ZjE1YjA1MzRjMDg0ZjQ2YzgwOGQwNWM5ZWE3ZCJ9\",\"sig\":\"HQLsfwgxw7kDmxM8wN7Zk056mSlG4KhaVR5i-tuPTDa2l6ONMLoLcC2ilFv86NBzBUt8Kkk1r2ab8aCD4oAKDA\"}","now":1800000010,"min_approvers":1,"expect":"malformed_payload","card":""},
  {"name":"action_type_version 누락","envelope":"{\"v\":2,\"key_id\":\"bot-approval-test\",\"payload\":\"eyJwcm9wb3NhbF9pZCI6InByb3AtMDAwMSIsImFjdGlvbiI6ImNyZWF0ZV9pc3N1ZSIsInRhcmdldCI6ImFpLXdvcmtraXQvYm90LWd1YXJkIiwicmVhc29uIjoidmVjdG9yIiwiYm91bmRfc2hhIjoiIiwiYXBwcm92ZXJzIjpbImFsaWNlIl0sImFwcHJvdmVkX2F0IjoxODAwMDAwMDAwLCJleHBpcmVzX2F0IjoxODAwMDAzNjAwLCJub25jZSI6IjAwMTEyMjMzNDQ1NTY2Nzc4ODk5YWFiYmNjZGRlZWZmIiwidHJhY2VwYXJlbnQiOiIwMC0wYWY3NjUxOTE2Y2Q0M2RkODQ0OGViMjExYzgwMzE5Yy1iN2FkNmI3MTY5MjAzMzMxLTAxIiwicGFyYW1zIjp7fSwiYXR0YWNobWVudHMiOltdLCJjYXJkX3RlbXBsYXRlIjoxLCJjYXJkX3NoYTI1NiI6ImRjYTg0OWE4OTliZjcwYzgyZGYzNTIzYTVlNzZkYzY5NzNmNWYxNWIwNTM0YzA4NGY0NmM4MDhkMDVjOWVhN2QifQ\",\"sig\":\"29D5DgLQCfuAylwpvH7Hy-2V0bKnDXigG6CNkjq_yez52XjiijVkcWts6H4h4bh_YuKtaJulfatnrPZj67qUBg\"}","now":1800000010,"min_approvers":1,"expect":"malformed_payload","card":""},
  {"name":"보강 전 13개 필드","envelope":"{\"v\":2,\"key_id\":\"bot-approval-test\",\"payload\":\"eyJwcm9wb3NhbF9pZCI6InByb3AtMDAwMSIsImFjdGlvbiI6ImNyZWF0ZV9pc3N1ZSIsInRhcmdldCI6ImFpLXdvcmtraXQvYm90LWd1YXJkIiwicmVhc29uIjoidmVjdG9yIiwiYm91bmRfc2hhIjoiIiwiYXBwcm92ZXJzIjpbImFsaWNlIl0sImFwcHJvdmVkX2F0IjoxODAwMDAwMDAwLCJleHBpcmVzX2F0IjoxODAwMDAzNjAwLCJub25jZSI6IjAwMTEyMjMzNDQ1NTY2Nzc4ODk5YWFiYmNjZGRlZWZmIiwidHJhY2VwYXJlbnQiOiIwMC0wYWY3NjUxOTE2Y2Q0M2RkODQ0OGViMjExYzgwMzE5Yy1iN2FkNmI3MTY5MjAzMzMxLTAxIiwiYWN0aW9uX3R5cGVfdmVyc2lvbiI6IjAxMjM0NTY3ODlhYmNkZWYiLCJwYXJhbXMiOnt9LCJhdHRhY2htZW50cyI6W119\",\"sig\":\"5AHR9XbP4kiT3OScRe1uSCk-_0ZcA_xX8eEK_tQKrVkgoHecOrhcvjDvZspik__INnTP2qnaCItAY5rSSXDrBg\"}","now":1800000010,"min_approvers":1,"expect":"malformed_payload","card":""},
  {"name":"attachments 모르는 필드","envelope":"{\"v\":2,\"key_id\":\"bot-approval-test\",\"payload\":\"eyJwcm9wb3NhbF9pZCI6InByb3AtMDAwMSIsImFjdGlvbiI6InBvc3RfcmV2aWV3X2NvbW1lbnQiLCJ0YXJnZXQiOiJwcjphaS13b3Jra2l0L2JvdC1ndWFyZCMyNCIsInJlYXNvbiI6InZlY3RvciIsImJvdW5kX3NoYSI6IjAxMjM0NTY3ODlhYmNkZWYwMTIzNDU2Nzg5YWJjZGVmMDEyMzQ1NjciLCJhcHByb3ZlcnMiOlsicG9saWN5OnBvc3RfcmV2aWV3X2NvbW1lbnRAMDEyMzQ1Njc4OWFiY2RlZiJdLCJhcHByb3ZlZF9hdCI6MTgwMDAwMDAwMCwiZXhwaXJlc19hdCI6MTgwMDAwMzYwMCwibm9uY2UiOiIwMDExMjIzMzQ0NTU2Njc3ODg5OWFhYmJjY2RkZWVmZiIsInRyYWNlcGFyZW50IjoiMDAtMGFmNzY1MTkxNmNkNDNkZDg0NDhlYjIxMWM4MDMxOWMtYjdhZDZiNzE2OTIwMzMzMS0wMSIsImFjdGlvbl90eXBlX3ZlcnNpb24iOiIwMTIzNDU2Nzg5YWJjZGVmIiwicGFyYW1zIjp7InByIjoicHI6YWktd29ya2tpdC9ib3QtZ3VhcmQjMjQiLCJoZWFkX3NoYSI6IjAxMjM0NTY3ODlhYmNkZWYwMTIzNDU2Nzg5YWJjZGVmMDEyMzQ1NjciLCJjb21tZW50cyI6ImNvbW1lbnRzLmpzb24iLCJzdW1tYXJ5Ijoi7JqU7JW9In0sImF0dGFjaG1lbnRzIjpbeyJuYW1lIjoiY29tbWVudHMuanNvbiIsInNoYTI1NiI6IjRmNTNjZGExOGMyYmFhMGMwMzU0YmI1ZjlhM2VjYmU1ZWQxMmFiNGQ4ZTExYmE4NzNjMmYxMTE2MTIwMmI5NDUiLCJzaXplIjoyLCJ1cmwiOiJ4In1dLCJjYXJkX3RlbXBsYXRlIjoxLCJjYXJkX3NoYTI1NiI6ImVhZTBkZGYwMDA3NTY5MTI2OGYwOGY3NjIyYjdhNDRiYjFlY2MzNjRmNTk1MDEwNDJiZTI0MzJmY2VkYzdjYzAifQ\",\"sig\":\"c1bFlAw-PeziaJ6BWHe7B2WpI96XkuIz9-TIdZQspnEYavb_O8DEPYIU_an9PswsvxJJ-C8cndnjqyvK-K8DDw\"}","now":1800000010,"min_approvers":1,"expect":"malformed_payload","card":""},
  {"name":"params 중복 키","envelope":"{\"v\":2,\"key_id\":\"bot-approval-test\",\"payload\":\"eyJwcm9wb3NhbF9pZCI6InByb3AtMDAwMSIsImFjdGlvbiI6ImNyZWF0ZV9pc3N1ZSIsInRhcmdldCI6ImFpLXdvcmtraXQvYm90LWd1YXJkIiwicmVhc29uIjoidmVjdG9yIiwiYm91bmRfc2hhIjoiIiwiYXBwcm92ZXJzIjpbImFsaWNlIl0sImFwcHJvdmVkX2F0IjoxODAwMDAwMDAwLCJleHBpcmVzX2F0IjoxODAwMDAzNjAwLCJub25jZSI6IjAwMTEyMjMzNDQ1NTY2Nzc4ODk5YWFiYmNjZGRlZWZmIiwidHJhY2VwYXJlbnQiOiIwMC0wYWY3NjUxOTE2Y2Q0M2RkODQ0OGViMjExYzgwMzE5Yy1iN2FkNmI3MTY5MjAzMzMxLTAxIiwiYWN0aW9uX3R5cGVfdmVyc2lvbiI6IjAxMjM0NTY3ODlhYmNkZWYiLCJwYXJhbXMiOnsiYSI6MSwiYSI6Mn0sImF0dGFjaG1lbnRzIjpbXSwiY2FyZF90ZW1wbGF0ZSI6MSwiY2FyZF9zaGEyNTYiOiJkY2E4NDlhODk5YmY3MGM4MmRmMzUyM2E1ZTc2ZGM2OTczZjVmMTViMDUzNGMwODRmNDZjODA4ZDA1YzllYTdkIn0\",\"sig\":\"PQzWHxNLQAMtsNX-O-HEo_C1lpMy6B-or1H0QEAB_g0JEdcm-fJ0JBsPxo22eaF5NeN7lIBGaJQpoVWGd9BBAw\"}","now":1800000010,"min_approvers":1,"expect":"malformed_payload","card":""},
  {"name":"params 소수","envelope":"{\"v\":2,\"key_id\":\"bot-approval-test\",\"payload\":\"eyJwcm9wb3NhbF9pZCI6InByb3AtMDAwMSIsImFjdGlvbiI6ImNyZWF0ZV9pc3N1ZSIsInRhcmdldCI6ImFpLXdvcmtraXQvYm90LWd1YXJkIiwicmVhc29uIjoidmVjdG9yIiwiYm91bmRfc2hhIjoiIiwiYXBwcm92ZXJzIjpbImFsaWNlIl0sImFwcHJvdmVkX2F0IjoxODAwMDAwMDAwLCJleHBpcmVzX2F0IjoxODAwMDAzNjAwLCJub25jZSI6IjAwMTEyMjMzNDQ1NTY2Nzc4ODk5YWFiYmNjZGRlZWZmIiwidHJhY2VwYXJlbnQiOiIwMC0wYWY3NjUxOTE2Y2Q0M2RkODQ0OGViMjExYzgwMzE5Yy1iN2FkNmI3MTY5MjAzMzMxLTAxIiwiYWN0aW9uX3R5cGVfdmVyc2lvbiI6IjAxMjM0NTY3ODlhYmNkZWYiLCJwYXJhbXMiOnsiYSI6MS4wfSwiYXR0YWNobWVudHMiOltdLCJjYXJkX3RlbXBsYXRlIjoxLCJjYXJkX3NoYTI1NiI6ImRjYTg0OWE4OTliZjcwYzgyZGYzNTIzYTVlNzZkYzY5NzNmNWYxNWIwNTM0YzA4NGY0NmM4MDhkMDVjOWVhN2QifQ\",\"sig\":\"6Jxj6HbLennuff3Vi-wzF6E45h0E2zDM4SbAjoc_UrJM5hNxBIEDeKw5TEu7pZya_mbLnF5uIHCeuGAYuQsfAg\"}","now":1800000010,"min_approvers":1,"expect":"malformed_payload","card":""},
  {"name":"params 지수","envelope":"{\"v\":2,\"key_id\":\"bot-approval-test\",\"payload\":\"eyJwcm9wb3NhbF9pZCI6InByb3AtMDAwMSIsImFjdGlvbiI6ImNyZWF0ZV9pc3N1ZSIsInRhcmdldCI6ImFpLXdvcmtraXQvYm90LWd1YXJkIiwicmVhc29uIjoidmVjdG9yIiwiYm91bmRfc2hhIjoiIiwiYXBwcm92ZXJzIjpbImFsaWNlIl0sImFwcHJvdmVkX2F0IjoxODAwMDAwMDAwLCJleHBpcmVzX2F0IjoxODAwMDAzNjAwLCJub25jZSI6IjAwMTEyMjMzNDQ1NTY2Nzc4ODk5YWFiYmNjZGRlZWZmIiwidHJhY2VwYXJlbnQiOiIwMC0wYWY3NjUxOTE2Y2Q0M2RkODQ0OGViMjExYzgwMzE5Yy1iN2FkNmI3MTY5MjAzMzMxLTAxIiwiYWN0aW9uX3R5cGVfdmVyc2lvbiI6IjAxMjM0NTY3ODlhYmNkZWYiLCJwYXJhbXMiOnsiYSI6MWUzfSwiYXR0YWNobWVudHMiOltdLCJjYXJkX3RlbXBsYXRlIjoxLCJjYXJkX3NoYTI1NiI6ImRjYTg0OWE4OTliZjcwYzgyZGYzNTIzYTVlNzZkYzY5NzNmNWYxNWIwNTM0YzA4NGY0NmM4MDhkMDVjOWVhN2QifQ\",\"sig\":\"zVJ8bdL7Smsmo2q9HppzpWiy4r7QbDiqDTHgamIv3gJDD3-CR6-Bv2DfNcjVreYLgWEVlilhnmQDzcc_NvejBA\"}","now":1800000010,"min_approvers":1,"expect":"malformed_payload","card":""},
  {"name":"params 음의 영","envelope":"{\"v\":2,\"key_id\":\"bot-approval-test\",\"payload\":\"eyJwcm9wb3NhbF9pZCI6InByb3AtMDAwMSIsImFjdGlvbiI6ImNyZWF0ZV9pc3N1ZSIsInRhcmdldCI6ImFpLXdvcmtraXQvYm90LWd1YXJkIiwicmVhc29uIjoidmVjdG9yIiwiYm91bmRfc2hhIjoiIiwiYXBwcm92ZXJzIjpbImFsaWNlIl0sImFwcHJvdmVkX2F0IjoxODAwMDAwMDAwLCJleHBpcmVzX2F0IjoxODAwMDAzNjAwLCJub25jZSI6IjAwMTEyMjMzNDQ1NTY2Nzc4ODk5YWFiYmNjZGRlZWZmIiwidHJhY2VwYXJlbnQiOiIwMC0wYWY3NjUxOTE2Y2Q0M2RkODQ0OGViMjExYzgwMzE5Yy1iN2FkNmI3MTY5MjAzMzMxLTAxIiwiYWN0aW9uX3R5cGVfdmVyc2lvbiI6IjAxMjM0NTY3ODlhYmNkZWYiLCJwYXJhbXMiOnsiYSI6LTB9LCJhdHRhY2htZW50cyI6W10sImNhcmRfdGVtcGxhdGUiOjEsImNhcmRfc2hhMjU2IjoiZGNhODQ5YTg5OWJmNzBjODJkZjM1MjNhNWU3NmRjNjk3M2Y1ZjE1YjA1MzRjMDg0ZjQ2YzgwOGQwNWM5ZWE3ZCJ9\",\"sig\":\"xw3HqNH6RCIgbgsVRaSgmOlzyzb7JGCP9Rxi-eYmLJBo9amF9wjDrJPZxgmafYZd52MSEUHCcJr9eCtAzoQWBg\"}","now":1800000010,"min_approvers":1,"expect":"malformed_payload","card":""},
  {"name":"params 불리언","envelope":"{\"v\":2,\"key_id\":\"bot-approval-test\",\"payload\":\"eyJwcm9wb3NhbF9pZCI6InByb3AtMDAwMSIsImFjdGlvbiI6ImNyZWF0ZV9pc3N1ZSIsInRhcmdldCI6ImFpLXdvcmtraXQvYm90LWd1YXJkIiwicmVhc29uIjoidmVjdG9yIiwiYm91bmRfc2hhIjoiIiwiYXBwcm92ZXJzIjpbImFsaWNlIl0sImFwcHJvdmVkX2F0IjoxODAwMDAwMDAwLCJleHBpcmVzX2F0IjoxODAwMDAzNjAwLCJub25jZSI6IjAwMTEyMjMzNDQ1NTY2Nzc4ODk5YWFiYmNjZGRlZWZmIiwidHJhY2VwYXJlbnQiOiIwMC0wYWY3NjUxOTE2Y2Q0M2RkODQ0OGViMjExYzgwMzE5Yy1iN2FkNmI3MTY5MjAzMzMxLTAxIiwiYWN0aW9uX3R5cGVfdmVyc2lvbiI6IjAxMjM0NTY3ODlhYmNkZWYiLCJwYXJhbXMiOnsiYSI6dHJ1ZX0sImF0dGFjaG1lbnRzIjpbXSwiY2FyZF90ZW1wbGF0ZSI6MSwiY2FyZF9zaGEyNTYiOiJkY2E4NDlhODk5YmY3MGM4MmRmMzUyM2E1ZTc2ZGM2OTczZjVmMTViMDUzNGMwODRmNDZjODA4ZDA1YzllYTdkIn0\",\"sig\":\"crVcJEremtMy73UbWz8wLFRk7_PFEfEMdlR6ABLLcgL3YVxvCwPU0Hp_TYAgJhoVIxXwtggSK8C-W22iWKMZDA\"}","now":1800000010,"min_approvers":1,"expect":"malformed_payload","card":""},
  {"name":"params null","envelope":"{\"v\":2,\"key_id\":\"bot-approval-test\",\"payload\":\"eyJwcm9wb3NhbF9pZCI6InByb3AtMDAwMSIsImFjdGlvbiI6ImNyZWF0ZV9pc3N1ZSIsInRhcmdldCI6ImFpLXdvcmtraXQvYm90LWd1YXJkIiwicmVhc29uIjoidmVjdG9yIiwiYm91bmRfc2hhIjoiIiwiYXBwcm92ZXJzIjpbImFsaWNlIl0sImFwcHJvdmVkX2F0IjoxODAwMDAwMDAwLCJleHBpcmVzX2F0IjoxODAwMDAzNjAwLCJub25jZSI6IjAwMTEyMjMzNDQ1NTY2Nzc4ODk5YWFiYmNjZGRlZWZmIiwidHJhY2VwYXJlbnQiOiIwMC0wYWY3NjUxOTE2Y2Q0M2RkODQ0OGViMjExYzgwMzE5Yy1iN2FkNmI3MTY5MjAzMzMxLTAxIiwiYWN0aW9uX3R5cGVfdmVyc2lvbiI6IjAxMjM0NTY3ODlhYmNkZWYiLCJwYXJhbXMiOnsiYSI6bnVsbH0sImF0dGFjaG1lbnRzIjpbXSwiY2FyZF90ZW1wbGF0ZSI6MSwiY2FyZF9zaGEyNTYiOiJkY2E4NDlhODk5YmY3MGM4MmRmMzUyM2E1ZTc2ZGM2OTczZjVmMTViMDUzNGMwODRmNDZjODA4ZDA1YzllYTdkIn0\",\"sig\":\"fTOSykC-liJVYKqTU62KCCpGGlolL8_NHWCzkUA7itdCZBcTlm86H8qr5i31mmb62TlEFC9VevhEU-e3gR6zAw\"}","now":1800000010,"min_approvers":1,"expect":"malformed_payload","card":""},
  {"name":"params 중첩","envelope":"{\"v\":2,\"key_id\":\"bot-approval-test\",\"payload\":\"eyJwcm9wb3NhbF9pZCI6InByb3AtMDAwMSIsImFjdGlvbiI6ImNyZWF0ZV9pc3N1ZSIsInRhcmdldCI6ImFpLXdvcmtraXQvYm90LWd1YXJkIiwicmVhc29uIjoidmVjdG9yIiwiYm91bmRfc2hhIjoiIiwiYXBwcm92ZXJzIjpbImFsaWNlIl0sImFwcHJvdmVkX2F0IjoxODAwMDAwMDAwLCJleHBpcmVzX2F0IjoxODAwMDAzNjAwLCJub25jZSI6IjAwMTEyMjMzNDQ1NTY2Nzc4ODk5YWFiYmNjZGRlZWZmIiwidHJhY2VwYXJlbnQiOiIwMC0wYWY3NjUxOTE2Y2Q0M2RkODQ0OGViMjExYzgwMzE5Yy1iN2FkNmI3MTY5MjAzMzMxLTAxIiwiYWN0aW9uX3R5cGVfdmVyc2lvbiI6IjAxMjM0NTY3ODlhYmNkZWYiLCJwYXJhbXMiOnsiYSI6e319LCJhdHRhY2htZW50cyI6W10sImNhcmRfdGVtcGxhdGUiOjEsImNhcmRfc2hhMjU2IjoiZGNhODQ5YTg5OWJmNzBjODJkZjM1MjNhNWU3NmRjNjk3M2Y1ZjE1YjA1MzRjMDg0ZjQ2YzgwOGQwNWM5ZWE3ZCJ9\",\"sig\":\"BOeegOBrHZnnSpvcXg0KeMNzwAKOwRBJ6XLj0BaIB0pJ800CwrAhnbj_Stmhsk0rK8NTZjP1a2iNzjSXlXRnDA\"}","now":1800000010,"min_approvers":1,"expect":"malformed_payload","card":""},
  {"name":"params 배열 숫자 섞임","envelope":"{\"v\":2,\"key_id\":\"bot-approval-test\",\"payload\":\"eyJwcm9wb3NhbF9pZCI6InByb3AtMDAwMSIsImFjdGlvbiI6ImNyZWF0ZV9pc3N1ZSIsInRhcmdldCI6ImFpLXdvcmtraXQvYm90LWd1YXJkIiwicmVhc29uIjoidmVjdG9yIiwiYm91bmRfc2hhIjoiIiwiYXBwcm92ZXJzIjpbImFsaWNlIl0sImFwcHJvdmVkX2F0IjoxODAwMDAwMDAwLCJleHBpcmVzX2F0IjoxODAwMDAzNjAwLCJub25jZSI6IjAwMTEyMjMzNDQ1NTY2Nzc4ODk5YWFiYmNjZGRlZWZmIiwidHJhY2VwYXJlbnQiOiIwMC0wYWY3NjUxOTE2Y2Q0M2RkODQ0OGViMjExYzgwMzE5Yy1iN2FkNmI3MTY5MjAzMzMxLTAxIiwiYWN0aW9uX3R5cGVfdmVyc2lvbiI6IjAxMjM0NTY3ODlhYmNkZWYiLCJwYXJhbXMiOnsidGl0bGUiOiLripDrprAg7JeU65Oc7Y-s7J247Yq4IiwibGFiZWxzIjpbInAxIiwxXX0sImF0dGFjaG1lbnRzIjpbXSwiY2FyZF90ZW1wbGF0ZSI6MSwiY2FyZF9zaGEyNTYiOiJlZWM3MGE0ODc3NzhiM2NmMGJiMmY2ZDUwYzRhOWRiNTM4NWQ1NWFhMDQ4YWEyYTI3YTZmYmFiMWRjZDY4NWEwIn0\",\"sig\":\"2I0DFSLaPr1w42Icnlo2Zt6KvrlFdNeHWxBu8HJhpSTdutPLcoroNMH0h6SBEVaA1MKc3iO4D58EjUP12dG8DA\"}","now":1800000010,"min_approvers":1,"expect":"malformed_payload","card":""},
  {"name":"params 배열 null","envelope":"{\"v\":2,\"key_id\":\"bot-approval-test\",\"payload\":\"eyJwcm9wb3NhbF9pZCI6InByb3AtMDAwMSIsImFjdGlvbiI6ImNyZWF0ZV9pc3N1ZSIsInRhcmdldCI6ImFpLXdvcmtraXQvYm90LWd1YXJkIiwicmVhc29uIjoidmVjdG9yIiwiYm91bmRfc2hhIjoiIiwiYXBwcm92ZXJzIjpbImFsaWNlIl0sImFwcHJvdmVkX2F0IjoxODAwMDAwMDAwLCJleHBpcmVzX2F0IjoxODAwMDAzNjAwLCJub25jZSI6IjAwMTEyMjMzNDQ1NTY2Nzc4ODk5YWFiYmNjZGRlZWZmIiwidHJhY2VwYXJlbnQiOiIwMC0wYWY3NjUxOTE2Y2Q0M2RkODQ0OGViMjExYzgwMzE5Yy1iN2FkNmI3MTY5MjAzMzMxLTAxIiwiYWN0aW9uX3R5cGVfdmVyc2lvbiI6IjAxMjM0NTY3ODlhYmNkZWYiLCJwYXJhbXMiOnsidGl0bGUiOiLripDrprAg7JeU65Oc7Y-s7J247Yq4IiwibGFiZWxzIjpbInAxIixudWxsXX0sImF0dGFjaG1lbnRzIjpbXSwiY2FyZF90ZW1wbGF0ZSI6MSwiY2FyZF9zaGEyNTYiOiJlZWM3MGE0ODc3NzhiM2NmMGJiMmY2ZDUwYzRhOWRiNTM4NWQ1NWFhMDQ4YWEyYTI3YTZmYmFiMWRjZDY4NWEwIn0\",\"sig\":\"-eusDFrmNswI8tWKfg2GJeHqldUeHlgp05_WlBimpsNymOk0VAEagwquuORvHZ_J-Mn81xJrX3A8nxBPuiA5CA\"}","now":1800000010,"min_approvers":1,"expect":"malformed_payload","card":""},
  {"name":"params 배열 중첩","envelope":"{\"v\":2,\"key_id\":\"bot-approval-test\",\"payload\":\"eyJwcm9wb3NhbF9pZCI6InByb3AtMDAwMSIsImFjdGlvbiI6ImNyZWF0ZV9pc3N1ZSIsInRhcmdldCI6ImFpLXdvcmtraXQvYm90LWd1YXJkIiwicmVhc29uIjoidmVjdG9yIiwiYm91bmRfc2hhIjoiIiwiYXBwcm92ZXJzIjpbImFsaWNlIl0sImFwcHJvdmVkX2F0IjoxODAwMDAwMDAwLCJleHBpcmVzX2F0IjoxODAwMDAzNjAwLCJub25jZSI6IjAwMTEyMjMzNDQ1NTY2Nzc4ODk5YWFiYmNjZGRlZWZmIiwidHJhY2VwYXJlbnQiOiIwMC0wYWY3NjUxOTE2Y2Q0M2RkODQ0OGViMjExYzgwMzE5Yy1iN2FkNmI3MTY5MjAzMzMxLTAxIiwiYWN0aW9uX3R5cGVfdmVyc2lvbiI6IjAxMjM0NTY3ODlhYmNkZWYiLCJwYXJhbXMiOnsidGl0bGUiOiLripDrprAg7JeU65Oc7Y-s7J247Yq4IiwibGFiZWxzIjpbInAxIixbImJ1ZyJdXX0sImF0dGFjaG1lbnRzIjpbXSwiY2FyZF90ZW1wbGF0ZSI6MSwiY2FyZF9zaGEyNTYiOiJlZWM3MGE0ODc3NzhiM2NmMGJiMmY2ZDUwYzRhOWRiNTM4NWQ1NWFhMDQ4YWEyYTI3YTZmYmFiMWRjZDY4NWEwIn0\",\"sig\":\"3de-Kg87yOJwXS_Y49QqGZfdybVSZW0dJUwHbn84LMwvVdULxTDawlZXyJufbOb1QOeVfjrEik20Tez-KfegAA\"}","now":1800000010,"min_approvers":1,"expect":"malformed_payload","card":""},
  {"name":"params 정수 범위 밖","envelope":"{\"v\":2,\"key_id\":\"bot-approval-test\",\"payload\":\"eyJwcm9wb3NhbF9pZCI6InByb3AtMDAwMSIsImFjdGlvbiI6ImNyZWF0ZV9pc3N1ZSIsInRhcmdldCI6ImFpLXdvcmtraXQvYm90LWd1YXJkIiwicmVhc29uIjoidmVjdG9yIiwiYm91bmRfc2hhIjoiIiwiYXBwcm92ZXJzIjpbImFsaWNlIl0sImFwcHJvdmVkX2F0IjoxODAwMDAwMDAwLCJleHBpcmVzX2F0IjoxODAwMDAzNjAwLCJub25jZSI6IjAwMTEyMjMzNDQ1NTY2Nzc4ODk5YWFiYmNjZGRlZWZmIiwidHJhY2VwYXJlbnQiOiIwMC0wYWY3NjUxOTE2Y2Q0M2RkODQ0OGViMjExYzgwMzE5Yy1iN2FkNmI3MTY5MjAzMzMxLTAxIiwiYWN0aW9uX3R5cGVfdmVyc2lvbiI6IjAxMjM0NTY3ODlhYmNkZWYiLCJwYXJhbXMiOnsiYSI6OTAwNzE5OTI1NDc0MDk5Mn0sImF0dGFjaG1lbnRzIjpbXSwiY2FyZF90ZW1wbGF0ZSI6MSwiY2FyZF9zaGEyNTYiOiJkY2E4NDlhODk5YmY3MGM4MmRmMzUyM2E1ZTc2ZGM2OTczZjVmMTViMDUzNGMwODRmNDZjODA4ZDA1YzllYTdkIn0\",\"sig\":\"5EGCoG5K9bLsD5n8AtFU53qKtwuoti475gu2qcZcnPuELvumoZhwPoL8kNOhR-v9GqbjNqkBUsrC6WMeV04XBw\"}","now":1800000010,"min_approvers":1,"expect":"invalid_field","card":""},
  {"name":"params i64 밖","envelope":"{\"v\":2,\"key_id\":\"bot-approval-test\",\"payload\":\"eyJwcm9wb3NhbF9pZCI6InByb3AtMDAwMSIsImFjdGlvbiI6ImNyZWF0ZV9pc3N1ZSIsInRhcmdldCI6ImFpLXdvcmtraXQvYm90LWd1YXJkIiwicmVhc29uIjoidmVjdG9yIiwiYm91bmRfc2hhIjoiIiwiYXBwcm92ZXJzIjpbImFsaWNlIl0sImFwcHJvdmVkX2F0IjoxODAwMDAwMDAwLCJleHBpcmVzX2F0IjoxODAwMDAzNjAwLCJub25jZSI6IjAwMTEyMjMzNDQ1NTY2Nzc4ODk5YWFiYmNjZGRlZWZmIiwidHJhY2VwYXJlbnQiOiIwMC0wYWY3NjUxOTE2Y2Q0M2RkODQ0OGViMjExYzgwMzE5Yy1iN2FkNmI3MTY5MjAzMzMxLTAxIiwiYWN0aW9uX3R5cGVfdmVyc2lvbiI6IjAxMjM0NTY3ODlhYmNkZWYiLCJwYXJhbXMiOnsiYSI6OTIyMzM3MjAzNjg1NDc3NTgwOH0sImF0dGFjaG1lbnRzIjpbXSwiY2FyZF90ZW1wbGF0ZSI6MSwiY2FyZF9zaGEyNTYiOiJkY2E4NDlhODk5YmY3MGM4MmRmMzUyM2E1ZTc2ZGM2OTczZjVmMTViMDUzNGMwODRmNDZjODA4ZDA1YzllYTdkIn0\",\"sig\":\"GJGZeNyA-UpEge6AQr-k7k2r2Ofl6S5zj20_j6x4bWpMX_btUBwieoilxD49u6_vsFtnzqvO6eMzj4JGl12JDw\"}","now":1800000010,"min_approvers":1,"expect":"malformed_payload","card":""},
  {"name":"params 빈 배열","envelope":"{\"v\":2,\"key_id\":\"bot-approval-test\",\"payload\":\"eyJwcm9wb3NhbF9pZCI6InByb3AtMDAwMSIsImFjdGlvbiI6ImNyZWF0ZV9pc3N1ZSIsInRhcmdldCI6ImFpLXdvcmtraXQvYm90LWd1YXJkIiwicmVhc29uIjoidmVjdG9yIiwiYm91bmRfc2hhIjoiIiwiYXBwcm92ZXJzIjpbImFsaWNlIl0sImFwcHJvdmVkX2F0IjoxODAwMDAwMDAwLCJleHBpcmVzX2F0IjoxODAwMDAzNjAwLCJub25jZSI6IjAwMTEyMjMzNDQ1NTY2Nzc4ODk5YWFiYmNjZGRlZWZmIiwidHJhY2VwYXJlbnQiOiIwMC0wYWY3NjUxOTE2Y2Q0M2RkODQ0OGViMjExYzgwMzE5Yy1iN2FkNmI3MTY5MjAzMzMxLTAxIiwiYWN0aW9uX3R5cGVfdmVyc2lvbiI6IjAxMjM0NTY3ODlhYmNkZWYiLCJwYXJhbXMiOnsibGFiZWxzIjpbXX0sImF0dGFjaG1lbnRzIjpbXSwiY2FyZF90ZW1wbGF0ZSI6MSwiY2FyZF9zaGEyNTYiOiJmMzA2NTZkNWUxMGI1MTA0MjVjMjU5N2JlMWE1OTVkZTM0Yzc5ZmE1NjNmODRhOTFiYTcxMzM5M2ViZTkxNTk4In0\",\"sig\":\"Az7bcbirbBBZX1hC8S-5OItAKO744LzYTGWDeFsZrKW_DIlIwr9KeInTiqoCAwKVhHhPnUPI9Y2wSBW6KZi-Cw\"}","now":1800000010,"min_approvers":1,"expect":"invalid_field","card":""},
  {"name":"params 배열 빈 요소","envelope":"{\"v\":2,\"key_id\":\"bot-approval-test\",\"payload\":\"eyJwcm9wb3NhbF9pZCI6InByb3AtMDAwMSIsImFjdGlvbiI6ImNyZWF0ZV9pc3N1ZSIsInRhcmdldCI6ImFpLXdvcmtraXQvYm90LWd1YXJkIiwicmVhc29uIjoidmVjdG9yIiwiYm91bmRfc2hhIjoiIiwiYXBwcm92ZXJzIjpbImFsaWNlIl0sImFwcHJvdmVkX2F0IjoxODAwMDAwMDAwLCJleHBpcmVzX2F0IjoxODAwMDAzNjAwLCJub25jZSI6IjAwMTEyMjMzNDQ1NTY2Nzc4ODk5YWFiYmNjZGRlZWZmIiwidHJhY2VwYXJlbnQiOiIwMC0wYWY3NjUxOTE2Y2Q0M2RkODQ0OGViMjExYzgwMzE5Yy1iN2FkNmI3MTY5MjAzMzMxLTAxIiwiYWN0aW9uX3R5cGVfdmVyc2lvbiI6IjAxMjM0NTY3ODlhYmNkZWYiLCJwYXJhbXMiOnsibGFiZWxzIjpbInAxIiwiIl19LCJhdHRhY2htZW50cyI6W10sImNhcmRfdGVtcGxhdGUiOjEsImNhcmRfc2hhMjU2IjoiNWNiZjc3OWFjNGNhNjM3MThjNWRmYzA3MTM5Nzg4OTA4Nzg4ODNmZDZmNmVkZDNiYjU5ODI3NzczYTU2ZWY0ZSJ9\",\"sig\":\"6dHuXLZXYkj3_BuOk99UTbPA-hSv6zeYUCyXGC3wXNN5sDF6NP3-aYrgTaddXaDtl0G2371eF4Qi-lgMmuS7Cw\"}","now":1800000010,"min_approvers":1,"expect":"invalid_field","card":""},
  {"name":"params 배열 중복 요소","envelope":"{\"v\":2,\"key_id\":\"bot-approval-test\",\"payload\":\"eyJwcm9wb3NhbF9pZCI6InByb3AtMDAwMSIsImFjdGlvbiI6ImNyZWF0ZV9pc3N1ZSIsInRhcmdldCI6ImFpLXdvcmtraXQvYm90LWd1YXJkIiwicmVhc29uIjoidmVjdG9yIiwiYm91bmRfc2hhIjoiIiwiYXBwcm92ZXJzIjpbImFsaWNlIl0sImFwcHJvdmVkX2F0IjoxODAwMDAwMDAwLCJleHBpcmVzX2F0IjoxODAwMDAzNjAwLCJub25jZSI6IjAwMTEyMjMzNDQ1NTY2Nzc4ODk5YWFiYmNjZGRlZWZmIiwidHJhY2VwYXJlbnQiOiIwMC0wYWY3NjUxOTE2Y2Q0M2RkODQ0OGViMjExYzgwMzE5Yy1iN2FkNmI3MTY5MjAzMzMxLTAxIiwiYWN0aW9uX3R5cGVfdmVyc2lvbiI6IjAxMjM0NTY3ODlhYmNkZWYiLCJwYXJhbXMiOnsibGFiZWxzIjpbInAxIiwicDEiXX0sImF0dGFjaG1lbnRzIjpbXSwiY2FyZF90ZW1wbGF0ZSI6MSwiY2FyZF9zaGEyNTYiOiIwY2I5NzIyNDI2OTk3NmQ4OTY5ZGU4MTkyMDM0ZDEwMjcxOTlhZjNhOGMyMmM5NzE3ODM5MDMyYzJkMTUxMGZkIn0\",\"sig\":\"VLwXRIh7bIE_lUGqVTX-aL7KUzS7MmlJnFC_kNfZgJn5VXoMkuaLY3kDt5k3B081COaRT-jhOOQqZ9IbSV8jCA\"}","now":1800000010,"min_approvers":1,"expect":"invalid_field","card":""},
  {"name":"params 배열 줄바꿈 요소","envelope":"{\"v\":2,\"key_id\":\"bot-approval-test\",\"payload\":\"eyJwcm9wb3NhbF9pZCI6InByb3AtMDAwMSIsImFjdGlvbiI6ImNyZWF0ZV9pc3N1ZSIsInRhcmdldCI6ImFpLXdvcmtraXQvYm90LWd1YXJkIiwicmVhc29uIjoidmVjdG9yIiwiYm91bmRfc2hhIjoiIiwiYXBwcm92ZXJzIjpbImFsaWNlIl0sImFwcHJvdmVkX2F0IjoxODAwMDAwMDAwLCJleHBpcmVzX2F0IjoxODAwMDAzNjAwLCJub25jZSI6IjAwMTEyMjMzNDQ1NTY2Nzc4ODk5YWFiYmNjZGRlZWZmIiwidHJhY2VwYXJlbnQiOiIwMC0wYWY3NjUxOTE2Y2Q0M2RkODQ0OGViMjExYzgwMzE5Yy1iN2FkNmI3MTY5MjAzMzMxLTAxIiwiYWN0aW9uX3R5cGVfdmVyc2lvbiI6IjAxMjM0NTY3ODlhYmNkZWYiLCJwYXJhbXMiOnsibGFiZWxzIjpbInAxXG5idWciXX0sImF0dGFjaG1lbnRzIjpbXSwiY2FyZF90ZW1wbGF0ZSI6MSwiY2FyZF9zaGEyNTYiOiIzMmU0ZmZmYjczNDFkOGY2ZTA1NzY4MDE2ODBjNTY1N2E0YTRhNjVmMzIzNzY0MTFlZDNhNzZiMWNmYTM1NTZhIn0\",\"sig\":\"VX7CWBalilI7M02ITNOSndGfb6AZ6v_0R5VUOlM1gPpSMpVETSpNWQ5zckAayvyXn7L-JJYAHkwK60KWfvgPDQ\"}","now":1800000010,"min_approvers":1,"expect":"invalid_field","card":""},
  {"name":"action_type_version 형식","envelope":"{\"v\":2,\"key_id\":\"bot-approval-test\",\"payload\":\"eyJwcm9wb3NhbF9pZCI6InByb3AtMDAwMSIsImFjdGlvbiI6ImNyZWF0ZV9pc3N1ZSIsInRhcmdldCI6ImFpLXdvcmtraXQvYm90LWd1YXJkIiwicmVhc29uIjoidmVjdG9yIiwiYm91bmRfc2hhIjoiIiwiYXBwcm92ZXJzIjpbImFsaWNlIl0sImFwcHJvdmVkX2F0IjoxODAwMDAwMDAwLCJleHBpcmVzX2F0IjoxODAwMDAzNjAwLCJub25jZSI6IjAwMTEyMjMzNDQ1NTY2Nzc4ODk5YWFiYmNjZGRlZWZmIiwidHJhY2VwYXJlbnQiOiIwMC0wYWY3NjUxOTE2Y2Q0M2RkODQ0OGViMjExYzgwMzE5Yy1iN2FkNmI3MTY5MjAzMzMxLTAxIiwiYWN0aW9uX3R5cGVfdmVyc2lvbiI6IjAxMjM0NTY3ODlBQkNERUYiLCJwYXJhbXMiOnt9LCJhdHRhY2htZW50cyI6W10sImNhcmRfdGVtcGxhdGUiOjEsImNhcmRfc2hhMjU2IjoiZGNhODQ5YTg5OWJmNzBjODJkZjM1MjNhNWU3NmRjNjk3M2Y1ZjE1YjA1MzRjMDg0ZjQ2YzgwOGQwNWM5ZWE3ZCJ9\",\"sig\":\"oRsnYjqp_C-SrRTjjPhY_-43SMYfWrgorqLc4OOnhbA7iMSlqiLt7Xtgee9aiGBsfx-sXFdbnmVmQoaV4WuhCg\"}","now":1800000010,"min_approvers":1,"expect":"invalid_field","card":""},
  {"name":"card_template 2","envelope":"{\"v\":2,\"key_id\":\"bot-approval-test\",\"payload\":\"eyJwcm9wb3NhbF9pZCI6InByb3AtMDAwMSIsImFjdGlvbiI6ImNyZWF0ZV9pc3N1ZSIsInRhcmdldCI6ImFpLXdvcmtraXQvYm90LWd1YXJkIiwicmVhc29uIjoidmVjdG9yIiwiYm91bmRfc2hhIjoiIiwiYXBwcm92ZXJzIjpbImFsaWNlIl0sImFwcHJvdmVkX2F0IjoxODAwMDAwMDAwLCJleHBpcmVzX2F0IjoxODAwMDAzNjAwLCJub25jZSI6IjAwMTEyMjMzNDQ1NTY2Nzc4ODk5YWFiYmNjZGRlZWZmIiwidHJhY2VwYXJlbnQiOiIwMC0wYWY3NjUxOTE2Y2Q0M2RkODQ0OGViMjExYzgwMzE5Yy1iN2FkNmI3MTY5MjAzMzMxLTAxIiwiYWN0aW9uX3R5cGVfdmVyc2lvbiI6IjAxMjM0NTY3ODlhYmNkZWYiLCJwYXJhbXMiOnt9LCJhdHRhY2htZW50cyI6W10sImNhcmRfdGVtcGxhdGUiOjIsImNhcmRfc2hhMjU2IjoiZGNhODQ5YTg5OWJmNzBjODJkZjM1MjNhNWU3NmRjNjk3M2Y1ZjE1YjA1MzRjMDg0ZjQ2YzgwOGQwNWM5ZWE3ZCJ9\",\"sig\":\"zXRi1ZP4zyNcH2akPFnnOQpIeGLTmLrpLNHqjLNkarC3LyNjsQ5ADgc5CnpM6xK_f1bDfkxWIGLuTRz7iggYBA\"}","now":1800000010,"min_approvers":1,"expect":"invalid_field","card":""},
  {"name":"card_sha256 대문자","envelope":"{\"v\":2,\"key_id\":\"bot-approval-test\",\"payload\":\"eyJwcm9wb3NhbF9pZCI6InByb3AtMDAwMSIsImFjdGlvbiI6ImNyZWF0ZV9pc3N1ZSIsInRhcmdldCI6ImFpLXdvcmtraXQvYm90LWd1YXJkIiwicmVhc29uIjoidmVjdG9yIiwiYm91bmRfc2hhIjoiIiwiYXBwcm92ZXJzIjpbImFsaWNlIl0sImFwcHJvdmVkX2F0IjoxODAwMDAwMDAwLCJleHBpcmVzX2F0IjoxODAwMDAzNjAwLCJub25jZSI6IjAwMTEyMjMzNDQ1NTY2Nzc4ODk5YWFiYmNjZGRlZWZmIiwidHJhY2VwYXJlbnQiOiIwMC0wYWY3NjUxOTE2Y2Q0M2RkODQ0OGViMjExYzgwMzE5Yy1iN2FkNmI3MTY5MjAzMzMxLTAxIiwiYWN0aW9uX3R5cGVfdmVyc2lvbiI6IjAxMjM0NTY3ODlhYmNkZWYiLCJwYXJhbXMiOnt9LCJhdHRhY2htZW50cyI6W10sImNhcmRfdGVtcGxhdGUiOjEsImNhcmRfc2hhMjU2IjoiRENBODQ5QTg5OUJGNzBDODJERjM1MjNBNUU3NkRDNjk3M0Y1RjE1QjA1MzRDMDg0RjQ2QzgwOEQwNUM5RUE3RCJ9\",\"sig\":\"c1yZhrluJw1mtDp7A2stmZrdfRJdT1M3n9h9ejP2FecwsNMpbEerHaBX7j12jZwHMqW_MKX0ZNun431fCkWUBA\"}","now":1800000010,"min_approvers":1,"expect":"invalid_field","card":""},
  {"name":"정책 승인 버전 불일치","envelope":"{\"v\":2,\"key_id\":\"bot-approval-test\",\"payload\":\"eyJwcm9wb3NhbF9pZCI6InByb3AtMDAwMSIsImFjdGlvbiI6InBvc3RfcmV2aWV3X2NvbW1lbnQiLCJ0YXJnZXQiOiJwcjphaS13b3Jra2l0L2JvdC1ndWFyZCMyNCIsInJlYXNvbiI6InZlY3RvciIsImJvdW5kX3NoYSI6IjAxMjM0NTY3ODlhYmNkZWYwMTIzNDU2Nzg5YWJjZGVmMDEyMzQ1NjciLCJhcHByb3ZlcnMiOlsicG9saWN5OnBvc3RfcmV2aWV3X2NvbW1lbnRAZmVkY2JhOTg3NjU0MzIxMCJdLCJhcHByb3ZlZF9hdCI6MTgwMDAwMDAwMCwiZXhwaXJlc19hdCI6MTgwMDAwMzYwMCwibm9uY2UiOiIwMDExMjIzMzQ0NTU2Njc3ODg5OWFhYmJjY2RkZWVmZiIsInRyYWNlcGFyZW50IjoiMDAtMGFmNzY1MTkxNmNkNDNkZDg0NDhlYjIxMWM4MDMxOWMtYjdhZDZiNzE2OTIwMzMzMS0wMSIsImFjdGlvbl90eXBlX3ZlcnNpb24iOiIwMTIzNDU2Nzg5YWJjZGVmIiwicGFyYW1zIjp7InByIjoicHI6YWktd29ya2tpdC9ib3QtZ3VhcmQjMjQiLCJoZWFkX3NoYSI6IjAxMjM0NTY3ODlhYmNkZWYwMTIzNDU2Nzg5YWJjZGVmMDEyMzQ1NjciLCJjb21tZW50cyI6ImNvbW1lbnRzLmpzb24iLCJzdW1tYXJ5Ijoi7JqU7JW9In0sImF0dGFjaG1lbnRzIjpbeyJuYW1lIjoiY29tbWVudHMuanNvbiIsInNoYTI1NiI6IjRmNTNjZGExOGMyYmFhMGMwMzU0YmI1ZjlhM2VjYmU1ZWQxMmFiNGQ4ZTExYmE4NzNjMmYxMTE2MTIwMmI5NDUiLCJzaXplIjoyfV0sImNhcmRfdGVtcGxhdGUiOjEsImNhcmRfc2hhMjU2IjoiZWFlMGRkZjAwMDc1NjkxMjY4ZjA4Zjc2MjJiN2E0NGJiMWVjYzM2NGY1OTUwMTA0MmJlMjQzMmZjZWRjN2NjMCJ9\",\"sig\":\"eNyf6A4cOVYKwMYpw2jBuvWbZneP63bJ9tZ54xLcLeOQPQfNrV1bNyskmOrjw8ZNKQAnYk4DnY3uOz9bkMsmBg\"}","now":1800000010,"min_approvers":1,"expect":"invalid_field","card":""},
  {"name":"정책 승인 금지 액션","envelope":"{\"v\":2,\"key_id\":\"bot-approval-test\",\"payload\":\"eyJwcm9wb3NhbF9pZCI6InByb3AtMDAwMSIsImFjdGlvbiI6ImNyZWF0ZV9pc3N1ZSIsInRhcmdldCI6ImFpLXdvcmtraXQvYm90LWd1YXJkIiwicmVhc29uIjoidmVjdG9yIiwiYm91bmRfc2hhIjoiIiwiYXBwcm92ZXJzIjpbInBvbGljeTpjcmVhdGVfaXNzdWVAMDEyMzQ1Njc4OWFiY2RlZiJdLCJhcHByb3ZlZF9hdCI6MTgwMDAwMDAwMCwiZXhwaXJlc19hdCI6MTgwMDAwMzYwMCwibm9uY2UiOiIwMDExMjIzMzQ0NTU2Njc3ODg5OWFhYmJjY2RkZWVmZiIsInRyYWNlcGFyZW50IjoiMDAtMGFmNzY1MTkxNmNkNDNkZDg0NDhlYjIxMWM4MDMxOWMtYjdhZDZiNzE2OTIwMzMzMS0wMSIsImFjdGlvbl90eXBlX3ZlcnNpb24iOiIwMTIzNDU2Nzg5YWJjZGVmIiwicGFyYW1zIjp7fSwiYXR0YWNobWVudHMiOltdLCJjYXJkX3RlbXBsYXRlIjoxLCJjYXJkX3NoYTI1NiI6ImRjYTg0OWE4OTliZjcwYzgyZGYzNTIzYTVlNzZkYzY5NzNmNWYxNWIwNTM0YzA4NGY0NmM4MDhkMDVjOWVhN2QifQ\",\"sig\":\"XPln6sEVt7GBHVCXwen32vNywETWmjZv8ZdldT6Bm_nNuxFF1NGf0XijWDSI8lq-rynDMD3Gpa8gTL_O_8SvAg\"}","now":1800000010,"min_approvers":1,"expect":"invalid_field","card":""},
  {"name":"모르는 정의 버전","envelope":"{\"v\":2,\"key_id\":\"bot-approval-test\",\"payload\":\"eyJwcm9wb3NhbF9pZCI6InByb3AtMDAwMSIsImFjdGlvbiI6ImNyZWF0ZV9pc3N1ZSIsInRhcmdldCI6ImFpLXdvcmtraXQvYm90LWd1YXJkIiwicmVhc29uIjoidmVjdG9yIiwiYm91bmRfc2hhIjoiIiwiYXBwcm92ZXJzIjpbImFsaWNlIl0sImFwcHJvdmVkX2F0IjoxODAwMDAwMDAwLCJleHBpcmVzX2F0IjoxODAwMDAzNjAwLCJub25jZSI6IjAwMTEyMjMzNDQ1NTY2Nzc4ODk5YWFiYmNjZGRlZWZmIiwidHJhY2VwYXJlbnQiOiIwMC0wYWY3NjUxOTE2Y2Q0M2RkODQ0OGViMjExYzgwMzE5Yy1iN2FkNmI3MTY5MjAzMzMxLTAxIiwiYWN0aW9uX3R5cGVfdmVyc2lvbiI6ImZlZGNiYTk4NzY1NDMyMTAiLCJwYXJhbXMiOnt9LCJhdHRhY2htZW50cyI6W10sImNhcmRfdGVtcGxhdGUiOjEsImNhcmRfc2hhMjU2IjoiZGNhODQ5YTg5OWJmNzBjODJkZjM1MjNhNWU3NmRjNjk3M2Y1ZjE1YjA1MzRjMDg0ZjQ2YzgwOGQwNWM5ZWE3ZCJ9\",\"sig\":\"F7HugB_kGW9bpih5DgU2O6KktADjlBl35x51zEEC116_M35fxI0flTGlw0Vn0fJAYvxky8-5eNLv5TL3CoCXAw\"}","now":1800000010,"min_approvers":1,"expect":"unknown_action_type","card":""},
  {"name":"카드 뒤 params 변경","envelope":"{\"v\":2,\"key_id\":\"bot-approval-test\",\"payload\":\"eyJwcm9wb3NhbF9pZCI6InByb3AtMDAwMSIsImFjdGlvbiI6ImNyZWF0ZV9pc3N1ZSIsInRhcmdldCI6ImFpLXdvcmtraXQvYm90LWd1YXJkIiwicmVhc29uIjoidmVjdG9yIiwiYm91bmRfc2hhIjoiIiwiYXBwcm92ZXJzIjpbImFsaWNlIl0sImFwcHJvdmVkX2F0IjoxODAwMDAwMDAwLCJleHBpcmVzX2F0IjoxODAwMDAzNjAwLCJub25jZSI6IjAwMTEyMjMzNDQ1NTY2Nzc4ODk5YWFiYmNjZGRlZWZmIiwidHJhY2VwYXJlbnQiOiIwMC0wYWY3NjUxOTE2Y2Q0M2RkODQ0OGViMjExYzgwMzE5Yy1iN2FkNmI3MTY5MjAzMzMxLTAxIiwiYWN0aW9uX3R5cGVfdmVyc2lvbiI6IjAxMjM0NTY3ODlhYmNkZWYiLCJwYXJhbXMiOnsidGl0bGUiOiLri6Trpbgg7JeU65Oc7Y-s7J247Yq4IiwibGFiZWxzIjpbInAxIiwiYnVnIl19LCJhdHRhY2htZW50cyI6W10sImNhcmRfdGVtcGxhdGUiOjEsImNhcmRfc2hhMjU2IjoiZWVjNzBhNDg3Nzc4YjNjZjBiYjJmNmQ1MGM0YTlkYjUzODVkNTVhYTA0OGFhMmEyN2E2ZmJhYjFkY2Q2ODVhMCJ9\",\"sig\":\"rvAXCFaiDat0ftZqG-x8uPj4HVsRNJQxk_95bBsg064ts5xBXx5m6jiXxJe2lXPUvgCzHM5XsIXLiGiHh77yBg\"}","now":1800000010,"min_approvers":1,"expect":"card_mismatch","card":""},
  {"name":"카드 뒤 배열 순서 변경","envelope":"{\"v\":2,\"key_id\":\"bot-approval-test\",\"payload\":\"eyJwcm9wb3NhbF9pZCI6InByb3AtMDAwMSIsImFjdGlvbiI6ImNyZWF0ZV9pc3N1ZSIsInRhcmdldCI6ImFpLXdvcmtraXQvYm90LWd1YXJkIiwicmVhc29uIjoidmVjdG9yIiwiYm91bmRfc2hhIjoiIiwiYXBwcm92ZXJzIjpbImFsaWNlIl0sImFwcHJvdmVkX2F0IjoxODAwMDAwMDAwLCJleHBpcmVzX2F0IjoxODAwMDAzNjAwLCJub25jZSI6IjAwMTEyMjMzNDQ1NTY2Nzc4ODk5YWFiYmNjZGRlZWZmIiwidHJhY2VwYXJlbnQiOiIwMC0wYWY3NjUxOTE2Y2Q0M2RkODQ0OGViMjExYzgwMzE5Yy1iN2FkNmI3MTY5MjAzMzMxLTAxIiwiYWN0aW9uX3R5cGVfdmVyc2lvbiI6IjAxMjM0NTY3ODlhYmNkZWYiLCJwYXJhbXMiOnsidGl0bGUiOiLripDrprAg7JeU65Oc7Y-s7J247Yq4IiwibGFiZWxzIjpbImJ1ZyIsInAxIl19LCJhdHRhY2htZW50cyI6W10sImNhcmRfdGVtcGxhdGUiOjEsImNhcmRfc2hhMjU2IjoiZWVjNzBhNDg3Nzc4YjNjZjBiYjJmNmQ1MGM0YTlkYjUzODVkNTVhYTA0OGFhMmEyN2E2ZmJhYjFkY2Q2ODVhMCJ9\",\"sig\":\"iBmAdpJwaABQGUcbmgCOahNUf349W8A3jDbrqfpL3E9W8Q216MfTVNuLaVPYq8qXimpXXD_dhHVnCX0qSTi4CA\"}","now":1800000010,"min_approvers":1,"expect":"card_mismatch","card":""},
  {"name":"카드 뒤 target 변경","envelope":"{\"v\":2,\"key_id\":\"bot-approval-test\",\"payload\":\"eyJwcm9wb3NhbF9pZCI6InByb3AtMDAwMSIsImFjdGlvbiI6ImNyZWF0ZV9pc3N1ZSIsInRhcmdldCI6ImFpLXdvcmtraXQvb250b2xvZ3kiLCJyZWFzb24iOiJ2ZWN0b3IiLCJib3VuZF9zaGEiOiIiLCJhcHByb3ZlcnMiOlsiYWxpY2UiXSwiYXBwcm92ZWRfYXQiOjE4MDAwMDAwMDAsImV4cGlyZXNfYXQiOjE4MDAwMDM2MDAsIm5vbmNlIjoiMDAxMTIyMzM0NDU1NjY3Nzg4OTlhYWJiY2NkZGVlZmYiLCJ0cmFjZXBhcmVudCI6IjAwLTBhZjc2NTE5MTZjZDQzZGQ4NDQ4ZWIyMTFjODAzMTljLWI3YWQ2YjcxNjkyMDMzMzEtMDEiLCJhY3Rpb25fdHlwZV92ZXJzaW9uIjoiMDEyMzQ1Njc4OWFiY2RlZiIsInBhcmFtcyI6e30sImF0dGFjaG1lbnRzIjpbXSwiY2FyZF90ZW1wbGF0ZSI6MSwiY2FyZF9zaGEyNTYiOiJkY2E4NDlhODk5YmY3MGM4MmRmMzUyM2E1ZTc2ZGM2OTczZjVmMTViMDUzNGMwODRmNDZjODA4ZDA1YzllYTdkIn0\",\"sig\":\"_-8qKGKxapI3whjwAt2M4osHJYhFOPJA1v-UxW1na4OUgfB31Q_PZcRY5iq5XdqgIpgIiPdgEeEr9AqkC2uuAg\"}","now":1800000010,"min_approvers":1,"expect":"card_mismatch","card":""},
  {"name":"카드 뒤 bound_sha 변경","envelope":"{\"v\":2,\"key_id\":\"bot-approval-test\",\"payload\":\"eyJwcm9wb3NhbF9pZCI6InByb3AtMDAwMSIsImFjdGlvbiI6InBvc3RfcmV2aWV3X2NvbW1lbnQiLCJ0YXJnZXQiOiJwcjphaS13b3Jra2l0L2JvdC1ndWFyZCMyNCIsInJlYXNvbiI6InZlY3RvciIsImJvdW5kX3NoYSI6ImZmZmZmZmZmZmZmZmZmZmZmZmZmZmZmZmZmZmZmZmZmZmZmZmZmZmYiLCJhcHByb3ZlcnMiOlsicG9saWN5OnBvc3RfcmV2aWV3X2NvbW1lbnRAMDEyMzQ1Njc4OWFiY2RlZiJdLCJhcHByb3ZlZF9hdCI6MTgwMDAwMDAwMCwiZXhwaXJlc19hdCI6MTgwMDAwMzYwMCwibm9uY2UiOiIwMDExMjIzMzQ0NTU2Njc3ODg5OWFhYmJjY2RkZWVmZiIsInRyYWNlcGFyZW50IjoiMDAtMGFmNzY1MTkxNmNkNDNkZDg0NDhlYjIxMWM4MDMxOWMtYjdhZDZiNzE2OTIwMzMzMS0wMSIsImFjdGlvbl90eXBlX3ZlcnNpb24iOiIwMTIzNDU2Nzg5YWJjZGVmIiwicGFyYW1zIjp7InByIjoicHI6YWktd29ya2tpdC9ib3QtZ3VhcmQjMjQiLCJoZWFkX3NoYSI6IjAxMjM0NTY3ODlhYmNkZWYwMTIzNDU2Nzg5YWJjZGVmMDEyMzQ1NjciLCJjb21tZW50cyI6ImNvbW1lbnRzLmpzb24iLCJzdW1tYXJ5Ijoi7JqU7JW9In0sImF0dGFjaG1lbnRzIjpbeyJuYW1lIjoiY29tbWVudHMuanNvbiIsInNoYTI1NiI6IjRmNTNjZGExOGMyYmFhMGMwMzU0YmI1ZjlhM2VjYmU1ZWQxMmFiNGQ4ZTExYmE4NzNjMmYxMTE2MTIwMmI5NDUiLCJzaXplIjoyfV0sImNhcmRfdGVtcGxhdGUiOjEsImNhcmRfc2hhMjU2IjoiZWFlMGRkZjAwMDc1NjkxMjY4ZjA4Zjc2MjJiN2E0NGJiMWVjYzM2NGY1OTUwMTA0MmJlMjQzMmZjZWRjN2NjMCJ9\",\"sig\":\"Le0LMh3pju25WMuTGjK5yCp8eQo6VZ5A-lqZt5dDx-iNVfIGKMEK9S7pFx6CJsrjesOSBvsqlcIIECVQQnFeCQ\"}","now":1800000010,"min_approvers":1,"expect":"card_mismatch","card":""},
  {"name":"카드 뒤 첨부 변경","envelope":"{\"v\":2,\"key_id\":\"bot-approval-test\",\"payload\":\"eyJwcm9wb3NhbF9pZCI6InByb3AtMDAwMSIsImFjdGlvbiI6InBvc3RfcmV2aWV3X2NvbW1lbnQiLCJ0YXJnZXQiOiJwcjphaS13b3Jra2l0L2JvdC1ndWFyZCMyNCIsInJlYXNvbiI6InZlY3RvciIsImJvdW5kX3NoYSI6IjAxMjM0NTY3ODlhYmNkZWYwMTIzNDU2Nzg5YWJjZGVmMDEyMzQ1NjciLCJhcHByb3ZlcnMiOlsicG9saWN5OnBvc3RfcmV2aWV3X2NvbW1lbnRAMDEyMzQ1Njc4OWFiY2RlZiJdLCJhcHByb3ZlZF9hdCI6MTgwMDAwMDAwMCwiZXhwaXJlc19hdCI6MTgwMDAwMzYwMCwibm9uY2UiOiIwMDExMjIzMzQ0NTU2Njc3ODg5OWFhYmJjY2RkZWVmZiIsInRyYWNlcGFyZW50IjoiMDAtMGFmNzY1MTkxNmNkNDNkZDg0NDhlYjIxMWM4MDMxOWMtYjdhZDZiNzE2OTIwMzMzMS0wMSIsImFjdGlvbl90eXBlX3ZlcnNpb24iOiIwMTIzNDU2Nzg5YWJjZGVmIiwicGFyYW1zIjp7InByIjoicHI6YWktd29ya2tpdC9ib3QtZ3VhcmQjMjQiLCJoZWFkX3NoYSI6IjAxMjM0NTY3ODlhYmNkZWYwMTIzNDU2Nzg5YWJjZGVmMDEyMzQ1NjciLCJjb21tZW50cyI6ImNvbW1lbnRzLmpzb24iLCJzdW1tYXJ5Ijoi7JqU7JW9In0sImF0dGFjaG1lbnRzIjpbeyJuYW1lIjoiY29tbWVudHMuanNvbiIsInNoYTI1NiI6IjAwMDAwMDAwOGMyYmFhMGMwMzU0YmI1ZjlhM2VjYmU1ZWQxMmFiNGQ4ZTExYmE4NzNjMmYxMTE2MTIwMmI5NDUiLCJzaXplIjoyfV0sImNhcmRfdGVtcGxhdGUiOjEsImNhcmRfc2hhMjU2IjoiZWFlMGRkZjAwMDc1NjkxMjY4ZjA4Zjc2MjJiN2E0NGJiMWVjYzM2NGY1OTUwMTA0MmJlMjQzMmZjZWRjN2NjMCJ9\",\"sig\":\"01kxMMsjzPLRpotebEZZ2oFw79LFP1-0-jXjDdBCEle3nPkNnvRSd8OnHTG44MfMsB6Hs0s8a1gQ-O2trd9CDA\"}","now":1800000010,"min_approvers":1,"expect":"card_mismatch","card":""},
  {"name":"카드 뒤 reason 변경","envelope":"{\"v\":2,\"key_id\":\"bot-approval-test\",\"payload\":\"eyJwcm9wb3NhbF9pZCI6InByb3AtMDAwMSIsImFjdGlvbiI6ImNyZWF0ZV9pc3N1ZSIsInRhcmdldCI6ImFpLXdvcmtraXQvYm90LWd1YXJkIiwicmVhc29uIjoib3RoZXIiLCJib3VuZF9zaGEiOiIiLCJhcHByb3ZlcnMiOlsiYWxpY2UiXSwiYXBwcm92ZWRfYXQiOjE4MDAwMDAwMDAsImV4cGlyZXNfYXQiOjE4MDAwMDM2MDAsIm5vbmNlIjoiMDAxMTIyMzM0NDU1NjY3Nzg4OTlhYWJiY2NkZGVlZmYiLCJ0cmFjZXBhcmVudCI6IjAwLTBhZjc2NTE5MTZjZDQzZGQ4NDQ4ZWIyMTFjODAzMTljLWI3YWQ2YjcxNjkyMDMzMzEtMDEiLCJhY3Rpb25fdHlwZV92ZXJzaW9uIjoiMDEyMzQ1Njc4OWFiY2RlZiIsInBhcmFtcyI6e30sImF0dGFjaG1lbnRzIjpbXSwiY2FyZF90ZW1wbGF0ZSI6MSwiY2FyZF9zaGEyNTYiOiJkY2E4NDlhODk5YmY3MGM4MmRmMzUyM2E1ZTc2ZGM2OTczZjVmMTViMDUzNGMwODRmNDZjODA4ZDA1YzllYTdkIn0\",\"sig\":\"FawvudT4--tw3qtXyurdNkD4d9mpPeiZ-up-cWBJ0X4Aq55LUHeQsTC-ROCTW78nRPgwU_Liii0SsLH0XOUJCg\"}","now":1800000010,"min_approvers":1,"expect":"card_mismatch","card":""},
  {"name":"카드의 되돌리기 표시 불일치","envelope":"{\"v\":2,\"key_id\":\"bot-approval-test\",\"payload\":\"eyJwcm9wb3NhbF9pZCI6InByb3AtMDAwMSIsImFjdGlvbiI6ImNyZWF0ZV9pc3N1ZSIsInRhcmdldCI6ImFpLXdvcmtraXQvYm90LWd1YXJkIiwicmVhc29uIjoidmVjdG9yIiwiYm91bmRfc2hhIjoiIiwiYXBwcm92ZXJzIjpbImFsaWNlIl0sImFwcHJvdmVkX2F0IjoxODAwMDAwMDAwLCJleHBpcmVzX2F0IjoxODAwMDAzNjAwLCJub25jZSI6IjAwMTEyMjMzNDQ1NTY2Nzc4ODk5YWFiYmNjZGRlZWZmIiwidHJhY2VwYXJlbnQiOiIwMC0wYWY3NjUxOTE2Y2Q0M2RkODQ0OGViMjExYzgwMzE5Yy1iN2FkNmI3MTY5MjAzMzMxLTAxIiwiYWN0aW9uX3R5cGVfdmVyc2lvbiI6IjAxMjM0NTY3ODlhYmNkZWYiLCJwYXJhbXMiOnt9LCJhdHRhY2htZW50cyI6W10sImNhcmRfdGVtcGxhdGUiOjEsImNhcmRfc2hhMjU2IjoiZjM4N2NhNjdkNjc2ZmMxYWI4ZjhiOGI0ZDgyYmJjN2UzM2MwNzlkMTljNGZiY2M2NDBmYWNiZDgxNjU1YzM4OCJ9\",\"sig\":\"mWMDOMAuxKbJcTSa52PCRfsQbutQFckT2dIINUmSEeQjSdiRB6RPTGUFZaN1E3Vn874_k6SAIrnRb0xsLLaPDg\"}","now":1800000010,"min_approvers":1,"expect":"card_mismatch","card":""},
  {"name":"카드의 위험도 표시 불일치","envelope":"{\"v\":2,\"key_id\":\"bot-approval-test\",\"payload\":\"eyJwcm9wb3NhbF9pZCI6InByb3AtMDAwMSIsImFjdGlvbiI6ImNyZWF0ZV9pc3N1ZSIsInRhcmdldCI6ImFpLXdvcmtraXQvYm90LWd1YXJkIiwicmVhc29uIjoidmVjdG9yIiwiYm91bmRfc2hhIjoiIiwiYXBwcm92ZXJzIjpbImFsaWNlIl0sImFwcHJvdmVkX2F0IjoxODAwMDAwMDAwLCJleHBpcmVzX2F0IjoxODAwMDAzNjAwLCJub25jZSI6IjAwMTEyMjMzNDQ1NTY2Nzc4ODk5YWFiYmNjZGRlZWZmIiwidHJhY2VwYXJlbnQiOiIwMC0wYWY3NjUxOTE2Y2Q0M2RkODQ0OGViMjExYzgwMzE5Yy1iN2FkNmI3MTY5MjAzMzMxLTAxIiwiYWN0aW9uX3R5cGVfdmVyc2lvbiI6IjAxMjM0NTY3ODlhYmNkZWYiLCJwYXJhbXMiOnt9LCJhdHRhY2htZW50cyI6W10sImNhcmRfdGVtcGxhdGUiOjEsImNhcmRfc2hhMjU2IjoiYmNhMGMzZTY3ZjYyNmM4NWQwMTg0MjFiOTNiMjJkMWI1YTBlNWU1NGQxMGUzZjc3YWM2MTNlODFkNTg1MGFjOSJ9\",\"sig\":\"F8S1poVlcMkfw7BiBGLmTnennAFTjDuwoxHFUsaU_hXA79kJlPxzCQwfzuml6idtBzu_nKBWjXsG7P8Vx559Cg\"}","now":1800000010,"min_approvers":1,"expect":"card_mismatch","card":""},
  {"name":"정의에 없는 파라미터","envelope":"{\"v\":2,\"key_id\":\"bot-approval-test\",\"payload\":\"eyJwcm9wb3NhbF9pZCI6InByb3AtMDAwMSIsImFjdGlvbiI6ImNyZWF0ZV9pc3N1ZSIsInRhcmdldCI6ImFpLXdvcmtraXQvYm90LWd1YXJkIiwicmVhc29uIjoidmVjdG9yIiwiYm91bmRfc2hhIjoiIiwiYXBwcm92ZXJzIjpbImFsaWNlIl0sImFwcHJvdmVkX2F0IjoxODAwMDAwMDAwLCJleHBpcmVzX2F0IjoxODAwMDAzNjAwLCJub25jZSI6IjAwMTEyMjMzNDQ1NTY2Nzc4ODk5YWFiYmNjZGRlZWZmIiwidHJhY2VwYXJlbnQiOiIwMC0wYWY3NjUxOTE2Y2Q0M2RkODQ0OGViMjExYzgwMzE5Yy1iN2FkNmI3MTY5MjAzMzMxLTAxIiwiYWN0aW9uX3R5cGVfdmVyc2lvbiI6IjAxMjM0NTY3ODlhYmNkZWYiLCJwYXJhbXMiOnsiZm9yY2UiOiJ5ZXMifSwiYXR0YWNobWVudHMiOltdLCJjYXJkX3RlbXBsYXRlIjoxLCJjYXJkX3NoYTI1NiI6ImRjYTg0OWE4OTliZjcwYzgyZGYzNTIzYTVlNzZkYzY5NzNmNWYxNWIwNTM0YzA4NGY0NmM4MDhkMDVjOWVhN2QifQ\",\"sig\":\"A3PSuILZ0v9VZRiJHWH37fp7xxbaQojNCzTU8HtiBI3KluQQMsa1nY70aSAjFvyLQrrreeGlcagHzEKEO9jSBA\"}","now":1800000010,"min_approvers":1,"expect":"card_mismatch","card":""},
  {"name":"해석 불가 payload와 위조 서명","envelope":"{\"v\":2,\"key_id\":\"bot-approval-test\",\"payload\":\"bm90IGpzb24\",\"sig\":\"AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA\"}","now":1800000010,"min_approvers":1,"expect":"bad_signature","card":""},
  {"name":"봉투 모르는 필드","envelope":"{\"alg\":\"none\",\"v\":2,\"key_id\":\"bot-approval-test\",\"payload\":\"eyJwcm9wb3NhbF9pZCI6InByb3AtMDAwMSIsImFjdGlvbiI6ImNyZWF0ZV9pc3N1ZSIsInRhcmdldCI6ImFpLXdvcmtraXQvYm90LWd1YXJkIiwicmVhc29uIjoidmVjdG9yIiwiYm91bmRfc2hhIjoiIiwiYXBwcm92ZXJzIjpbImFsaWNlIl0sImFwcHJvdmVkX2F0IjoxODAwMDAwMDAwLCJleHBpcmVzX2F0IjoxODAwMDAzNjAwLCJub25jZSI6IjAwMTEyMjMzNDQ1NTY2Nzc4ODk5YWFiYmNjZGRlZWZmIiwidHJhY2VwYXJlbnQiOiIwMC0wYWY3NjUxOTE2Y2Q0M2RkODQ0OGViMjExYzgwMzE5Yy1iN2FkNmI3MTY5MjAzMzMxLTAxIiwiYWN0aW9uX3R5cGVfdmVyc2lvbiI6IjAxMjM0NTY3ODlhYmNkZWYiLCJwYXJhbXMiOnt9LCJhdHRhY2htZW50cyI6W10sImNhcmRfdGVtcGxhdGUiOjEsImNhcmRfc2hhMjU2IjoiZGNhODQ5YTg5OWJmNzBjODJkZjM1MjNhNWU3NmRjNjk3M2Y1ZjE1YjA1MzRjMDg0ZjQ2YzgwOGQwNWM5ZWE3ZCJ9\",\"sig\":\"XS-Qb52c4MkWF4e4sUn-8W68UW54isdrvgJNvHeXTtuiITltqeIy0AiS4YwiPG1v96Lxlss5Aava4I_VT-94Cw\"}","now":1800000010,"min_approvers":1,"expect":"malformed_envelope","card":""},
  {"name":"봉투 배열","envelope":"[2,\"bot-approval-test\",\"eyJwcm9wb3NhbF9pZCI6InByb3AtMDAwMSIsImFjdGlvbiI6ImNyZWF0ZV9pc3N1ZSIsInRhcmdldCI6ImFpLXdvcmtraXQvYm90LWd1YXJkIiwicmVhc29uIjoidmVjdG9yIiwiYm91bmRfc2hhIjoiIiwiYXBwcm92ZXJzIjpbImFsaWNlIl0sImFwcHJvdmVkX2F0IjoxODAwMDAwMDAwLCJleHBpcmVzX2F0IjoxODAwMDAzNjAwLCJub25jZSI6IjAwMTEyMjMzNDQ1NTY2Nzc4ODk5YWFiYmNjZGRlZWZmIiwidHJhY2VwYXJlbnQiOiIwMC0wYWY3NjUxOTE2Y2Q0M2RkODQ0OGViMjExYzgwMzE5Yy1iN2FkNmI3MTY5MjAzMzMxLTAxIiwiYWN0aW9uX3R5cGVfdmVyc2lvbiI6IjAxMjM0NTY3ODlhYmNkZWYiLCJwYXJhbXMiOnt9LCJhdHRhY2htZW50cyI6W10sImNhcmRfdGVtcGxhdGUiOjEsImNhcmRfc2hhMjU2IjoiZGNhODQ5YTg5OWJmNzBjODJkZjM1MjNhNWU3NmRjNjk3M2Y1ZjE1YjA1MzRjMDg0ZjQ2YzgwOGQwNWM5ZWE3ZCJ9\",\"XS-Qb52c4MkWF4e4sUn-8W68UW54isdrvgJNvHeXTtuiITltqeIy0AiS4YwiPG1v96Lxlss5Aava4I_VT-94Cw\"]","now":1800000010,"min_approvers":1,"expect":"malformed_envelope","card":""},
  {"name":"payload 배열","envelope":"{\"v\":2,\"key_id\":\"bot-approval-test\",\"payload\":\"WyJwcm9wLTAwMDEiLCJjcmVhdGVfaXNzdWUiLCJhaS13b3Jra2l0L2JvdC1ndWFyZCIsInZlY3RvciIsIiIsWyJhbGljZSJdLDE4MDAwMDAwMDAsMTgwMDAwMzYwMCwiMDAxMTIyMzM0NDU1NjY3Nzg4OTlhYWJiY2NkZGVlZmYiLCIwMC0wYWY3NjUxOTE2Y2Q0M2RkODQ0OGViMjExYzgwMzE5Yy1iN2FkNmI3MTY5MjAzMzMxLTAxIiwiMDEyMzQ1Njc4OWFiY2RlZiIse30sW10sMSwiZGNhODQ5YTg5OWJmNzBjODJkZjM1MjNhNWU3NmRjNjk3M2Y1ZjE1YjA1MzRjMDg0ZjQ2YzgwOGQwNWM5ZWE3ZCJd\",\"sig\":\"J2iORyH87ckycXxChGgkoqacymLuKKFZCsbnNFBl8HNCAIhqZt7ZgzgsjCbROM5GZYIzQ2a65qS_y96_lIGbDg\"}","now":1800000010,"min_approvers":1,"expect":"malformed_payload","card":""},
  {"name":"attachments 배열","envelope":"{\"v\":2,\"key_id\":\"bot-approval-test\",\"payload\":\"eyJwcm9wb3NhbF9pZCI6InByb3AtMDAwMSIsImFjdGlvbiI6InBvc3RfcmV2aWV3X2NvbW1lbnQiLCJ0YXJnZXQiOiJwcjphaS13b3Jra2l0L2JvdC1ndWFyZCMyNCIsInJlYXNvbiI6InZlY3RvciIsImJvdW5kX3NoYSI6IjAxMjM0NTY3ODlhYmNkZWYwMTIzNDU2Nzg5YWJjZGVmMDEyMzQ1NjciLCJhcHByb3ZlcnMiOlsicG9saWN5OnBvc3RfcmV2aWV3X2NvbW1lbnRAMDEyMzQ1Njc4OWFiY2RlZiJdLCJhcHByb3ZlZF9hdCI6MTgwMDAwMDAwMCwiZXhwaXJlc19hdCI6MTgwMDAwMzYwMCwibm9uY2UiOiIwMDExMjIzMzQ0NTU2Njc3ODg5OWFhYmJjY2RkZWVmZiIsInRyYWNlcGFyZW50IjoiMDAtMGFmNzY1MTkxNmNkNDNkZDg0NDhlYjIxMWM4MDMxOWMtYjdhZDZiNzE2OTIwMzMzMS0wMSIsImFjdGlvbl90eXBlX3ZlcnNpb24iOiIwMTIzNDU2Nzg5YWJjZGVmIiwicGFyYW1zIjp7InByIjoicHI6YWktd29ya2tpdC9ib3QtZ3VhcmQjMjQiLCJoZWFkX3NoYSI6IjAxMjM0NTY3ODlhYmNkZWYwMTIzNDU2Nzg5YWJjZGVmMDEyMzQ1NjciLCJjb21tZW50cyI6ImNvbW1lbnRzLmpzb24iLCJzdW1tYXJ5Ijoi7JqU7JW9In0sImF0dGFjaG1lbnRzIjpbWyJjb21tZW50cy5qc29uIiwiNGY1M2NkYTE4YzJiYWEwYzAzNTRiYjVmOWEzZWNiZTVlZDEyYWI0ZDhlMTFiYTg3M2MyZjExMTYxMjAyYjk0NSIsMl1dLCJjYXJkX3RlbXBsYXRlIjoxLCJjYXJkX3NoYTI1NiI6ImVhZTBkZGYwMDA3NTY5MTI2OGYwOGY3NjIyYjdhNDRiYjFlY2MzNjRmNTk1MDEwNDJiZTI0MzJmY2VkYzdjYzAifQ\",\"sig\":\"4JgdFzhufCbN0nMI_KJMLziZ4TxAzdgM_rH20OIeg2UdDsqkfun_1xLv_CQARMO5i4Ib32ZnyKX1G7GKt8_sAw\"}","now":1800000010,"min_approvers":1,"expect":"malformed_payload","card":""}
]
}
```
