//! 프록시가 호출자에게 돌려준 객체의 목록. 상류 본문에서만 읽고 호출자가 보낸 글은 받지 않는다.
//! 계약은 `docs/design/v0.3-proxy.md`의 #115 절.

use std::collections::BTreeSet;

use serde_json::{Map, Value, json};

use super::allow::is_lower_name;

/// bot-runtime `output.v1`의 `evidence_refs`가 받는 수와 길이.
const MAX_OBJECTS: usize = 100;
const MAX_ID_CHARS: usize = 1024;

/// 돌려준 객체를 다 적지 못한 까닭.
const NO_READER: &str = "no_reader";
const BODY_CUT: &str = "body_cut";
const UNKNOWN_SHAPE: &str = "unknown_shape";
const MORE_RESULTS: &str = "more_results";
const TOO_MANY: &str = "too_many";

#[derive(Default)]
pub(super) struct Returned {
    calls: u64,
    objects: Vec<(String, String)>,
    missing: BTreeSet<&'static str>,
}

impl Returned {
    /// 본문을 돌려주지 않은 호출.
    pub(super) fn failed(&mut self) {
        self.calls += 1;
    }

    /// 본문을 돌려준 호출. `template`은 허용 표의 행, `cut`은 앞부분만 준 것.
    pub(super) fn answered(&mut self, tool: &str, template: &str, body: &str, cut: bool) {
        self.calls += 1;
        let Some(read) = reader(template) else {
            self.missing.insert(NO_READER);
            return;
        };
        if cut {
            self.missing.insert(BODY_CUT);
            return;
        }
        let Some((ids, more)) = serde_json::from_str(body).ok().and_then(|v| read(&v)) else {
            self.missing.insert(UNKNOWN_SHAPE);
            return;
        };
        if more {
            self.missing.insert(MORE_RESULTS);
        }
        for id in ids {
            if self.objects.iter().any(|(seen, _)| *seen == id) {
                continue;
            }
            if self.objects.len() == MAX_OBJECTS {
                self.missing.insert(TOO_MANY);
                return;
            }
            self.objects.push((id, tool.to_owned()));
        }
    }

    pub(super) fn to_json(&self) -> Value {
        let objects: Vec<Value> = self
            .objects
            .iter()
            .map(|(id, tool)| json!({ "id": id, "tool": tool }))
            .collect();
        json!({
            "v": 1,
            "calls": self.calls,
            "complete": self.missing.is_empty(),
            "missing": self.missing,
            "objects": objects,
        })
    }
}

/// 본문의 객체 전부와 결과가 더 있는지. 모르는 모양이면 None.
type Read = fn(&Value) -> Option<(Vec<String>, bool)>;

/// 여기 없는 행은 어떤 객체를 돌려줬는지 모르는 것으로 본다.
fn reader(template: &str) -> Option<Read> {
    match template {
        "/repos/{repo}/issues/{number}" => Some(issue),
        "/repos/{repo}/pulls/{number}" => Some(pull_request),
        "/v1/queries/{query}" => Some(stored_query),
        "/v1/queries/search" => Some(search),
        _ => None,
    }
}

/// 이슈 경로는 PR도 돌려주는데, 그 응답에는 PR의 id에 넣을 저장소의 `node_id`가 없다.
fn issue(body: &Value) -> Option<(Vec<String>, bool)> {
    if body.get("pull_request").is_some() {
        return None;
    }
    Some((vec![format!("issue:{}", node_id(body)?)], false))
}

fn pull_request(body: &Value) -> Option<(Vec<String>, bool)> {
    let repo = node_id(body.get("base")?.get("repo")?)?;
    let number = body.get("number")?.as_u64().filter(|n| *n > 0)?;
    Some((vec![format!("pr:{repo}#{number}")], false))
}

/// 모르는 필드에는 다른 객체가 들어 있을 수 있다. `evidence`에는 링크로 이어진 객체의 id가 있다.
fn stored_query(body: &Value) -> Option<(Vec<String>, bool)> {
    let body = only(body, &["objects", "next"])?;
    let known = ["branch", "type", "id", "observed_at", "stale", "properties"];
    let ids = object_ids(body.get("objects")?, &known)?;
    Some((ids, !body.get("next")?.as_str()?.is_empty()))
}

fn search(body: &Value) -> Option<(Vec<String>, bool)> {
    let body = only(body, &["results", "more", "index"])?;
    let ids = object_ids(body.get("results")?, &["type", "id", "title"])?;
    Some((ids, body.get("more")?.as_bool()?))
}

fn object_ids(list: &Value, known: &[&str]) -> Option<Vec<String>> {
    list.as_array()?
        .iter()
        .map(|item| {
            let id = only(item, known)?.get("id")?.as_str()?;
            is_object_id(id).then(|| id.to_owned())
        })
        .collect()
}

fn only<'a>(value: &'a Value, known: &[&str]) -> Option<&'a Map<String, Value>> {
    value
        .as_object()
        .filter(|map| map.keys().all(|key| known.contains(&key.as_str())))
}

fn node_id(value: &Value) -> Option<&str> {
    value.get("node_id")?.as_str().filter(|id| {
        (1..=128).contains(&id.len())
            && id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"_=-".contains(&b))
    })
}

/// `output.v1`의 `evidence_refs`와 같은 형식. `<유형>:<제어 문자가 없는 글>`.
fn is_object_id(id: &str) -> bool {
    id.chars().count() <= MAX_ID_CHARS
        && id.split_once(':').is_some_and(|(kind, rest)| {
            is_lower_name(kind, 32, b'_') && !rest.is_empty() && !rest.contains(char::is_control)
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::proxy::allow::ENDPOINTS;

    const ISSUE: &str = "/repos/{repo}/issues/{number}";
    const PULL: &str = "/repos/{repo}/pulls/{number}";
    const QUERY: &str = "/v1/queries/{query}";
    const SEARCH: &str = "/v1/queries/search";

    fn read(template: &str, body: &Value) -> Value {
        let mut returned = Returned::default();
        returned.answered("t", template, &body.to_string(), false);
        returned.to_json()
    }

    fn assert_list(template: &str, body: &Value, ids: &[&str], missing: &[&str]) {
        let objects: Vec<Value> = ids
            .iter()
            .map(|id| json!({"id": id, "tool": "t"}))
            .collect();
        assert_eq!(
            read(template, body),
            json!({"v": 1, "calls": 1, "complete": missing.is_empty(), "missing": missing, "objects": objects}),
            "{template} {body}"
        );
    }

    fn found(ids: &[String]) -> Value {
        let results: Vec<Value> = ids
            .iter()
            .map(|id| json!({"type": "Doc", "id": id, "title": "t"}))
            .collect();
        json!({"results": results, "more": false, "index": "ok"})
    }

    #[test]
    fn every_row_is_read_or_unknown() {
        let read: Vec<&str> = ENDPOINTS
            .iter()
            .map(|row| row.template)
            .filter(|template| reader(template).is_some())
            .collect();
        assert_eq!(read, [ISSUE, PULL, QUERY, SEARCH]);
    }

    #[test]
    fn known_shapes() {
        assert_list(ISSUE, &json!({"node_id": "I_a=-"}), &["issue:I_a=-"], &[]);
        let pull = json!({"node_id": "PR_1", "number": 7, "base": {"repo": {"node_id": "R_1"}}});
        assert_list(PULL, &pull, &["pr:R_1#7"], &[]);
        assert_list(QUERY, &json!({"objects": [], "next": ""}), &[], &[]);
        let branch = json!({"branch": "b", "type": "Doc", "id": "doc:가 나", "properties": {}});
        let query = |next: &str| json!({"objects": [branch], "next": next});
        assert_list(QUERY, &query(""), &["doc:가 나"], &[]);
        assert_list(QUERY, &query("n"), &["doc:가 나"], &[MORE_RESULTS]);
        let mut more = found(&["doc:1".into()]);
        more["more"] = json!(true);
        assert_list(SEARCH, &more, &["doc:1"], &[MORE_RESULTS]);
    }

    #[test]
    fn unknown_shapes_list_nothing() {
        let linked = json!({"type": "Person", "id": "person:2", "properties": {},
            "evidence": {"total": 1, "links": [{"link": "authored", "id": "pr:R_1#16"}]}});
        let extra = json!({"results": [], "more": false, "index": "ok", "also": ["doc:2"]});
        for (template, body) in [
            (
                ISSUE,
                json!({"node_id": "I_1", "pull_request": {"url": "x"}}),
            ),
            (ISSUE, json!({"node_id": "I_1\n"})),
            (ISSUE, json!({"node_id": ""})),
            (ISSUE, json!({"node_id": "a".repeat(129)})),
            (ISSUE, json!({"title": "issue:I_1"})),
            (ISSUE, json!(["I_1"])),
            (PULL, json!({"node_id": "PR_1", "number": 7})),
            (
                PULL,
                json!({"number": 0, "base": {"repo": {"node_id": "R_1"}}}),
            ),
            (QUERY, json!({"objects": [{"type": "Doc", "id": "doc:1"}]})),
            (QUERY, json!({"counts": []})),
            (
                QUERY,
                json!({"objects": [{"id": "doc:1"}, linked], "next": ""}),
            ),
            (QUERY, json!({"objects": [["doc:1"]], "next": ""})),
            (SEARCH, extra),
            (SEARCH, json!({"results": [], "index": "ok"})),
            (SEARCH, found(&["doc:1".into(), "doc".into()])),
            (SEARCH, found(&["Doc:1".into()])),
            (SEARCH, found(&["doc:".into()])),
            (SEARCH, found(&["doc:a\u{85}".into()])),
        ] {
            assert_list(template, &body, &[], &[UNKNOWN_SHAPE]);
        }
        // 잘리거나 JSON이 아닌 본문
        for body in ["", "diff --git a/x b/x", "{\"node_id\":\"I_1\""] {
            let mut returned = Returned::default();
            returned.answered("t", ISSUE, body, false);
            assert_eq!(
                returned.to_json()["missing"],
                json!([UNKNOWN_SHAPE]),
                "{body}"
            );
        }
    }

    #[test]
    fn count_and_length_are_capped() {
        let ids: Vec<String> = (0..=MAX_OBJECTS).map(|i| format!("doc:{i}")).collect();
        let refs: Vec<&str> = ids.iter().map(String::as_str).collect();
        assert_list(
            SEARCH,
            &found(&ids[..MAX_OBJECTS]),
            &refs[..MAX_OBJECTS],
            &[],
        );
        assert_list(SEARCH, &found(&ids), &refs[..MAX_OBJECTS], &[TOO_MANY]);

        // 꽉 찬 뒤에 이미 적은 객체를 다시 받는 것은 넘친 것이 아니다
        let mut returned = Returned::default();
        returned.answered("t", SEARCH, &found(&ids[..MAX_OBJECTS]).to_string(), false);
        returned.answered("t", SEARCH, &found(&ids[..1]).to_string(), false);
        assert_eq!(returned.to_json()["complete"], json!(true));

        let longest = format!("doc:{}", "가".repeat(MAX_ID_CHARS - 4));
        assert_list(
            SEARCH,
            &found(std::slice::from_ref(&longest)),
            &[&longest],
            &[],
        );
        assert_list(SEARCH, &found(&[longest + "가"]), &[], &[UNKNOWN_SHAPE]);
    }
}
