//! Slack 스레드 하나의 답글. 방과 스레드는 설정에 적힌 하나뿐이고 호출자가 고르지 못한다.
//! 계약은 `docs/design/v0.3-proxy.md`의 #57 절.

use serde::{Deserialize, Serialize};

use super::allow::is_lower_name;
use super::http::Failure;

pub(super) const REPLIES: &str = "/api/conversations.replies";
/// 설정에 적는 쿼리 키. 셋 모두 있어야 한다.
pub(super) const KEYS: [&str; 3] = ["channel", "ts", "oldest"];
const INFO: &str = "/api/conversations.info";

const PAGE_SIZE: usize = 100;
const MAX_PAGES: usize = 5;
/// 도구 호출 하나가 상류로 보내는 요청의 최대. 방 확인 하나와 답글의 쪽.
pub(super) const MAX_REQUESTS: usize = 1 + MAX_PAGES;
const MAX_CURSOR_BYTES: usize = 512;
/// Slack의 상한은 분 단위라, 기다릴 시간을 읽지 못하면 1분으로 본다.
const DEFAULT_RETRY_SECONDS: u64 = 60;

/// 호출자에게 그대로 알리는 Slack의 오류 코드. 표에 없는 글은 `other`로 바꾼다.
const REASONS: [&str; 15] = [
    "access_denied",
    "account_inactive",
    "channel_not_found",
    "fatal_error",
    "internal_error",
    "invalid_auth",
    "missing_scope",
    "no_permission",
    "not_allowed_token_type",
    "not_authed",
    "not_in_channel",
    "service_unavailable",
    "thread_not_found",
    "token_expired",
    "token_revoked",
];

/// 설정이 고정한 스레드.
#[derive(Debug)]
pub(super) struct Thread {
    channel: String,
    ts: String,
    /// 이보다 뒤에 올라온 답글만 준다.
    oldest: String,
}

/// 호출자에게 주는 답글의 필드. 글, 파일, 프로필은 읽지도 않는다.
#[derive(Serialize)]
struct Reply {
    ts: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    user: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    bot_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    subtype: Option<String>,
}

#[derive(Deserialize)]
struct Outcome {
    ok: bool,
    error: Option<String>,
}

#[derive(Deserialize)]
struct Info {
    channel: Room,
}

#[derive(Deserialize)]
struct Room {
    id: String,
    is_im: bool,
    is_mpim: bool,
    is_ext_shared: bool,
    #[serde(default)]
    is_pending_ext_shared: bool,
}

#[derive(Deserialize)]
struct Page {
    messages: Vec<Message>,
    #[serde(default)]
    has_more: bool,
    response_metadata: Option<Metadata>,
}

#[derive(Deserialize)]
struct Metadata {
    next_cursor: Option<String>,
}

#[derive(Deserialize)]
struct Message {
    ts: String,
    thread_ts: Option<String>,
    user: Option<String>,
    bot_id: Option<String>,
    subtype: Option<String>,
}

impl Thread {
    pub(super) fn new(channel: &str, ts: &str, oldest: &str) -> Option<Thread> {
        // 1:1 대화의 `D`는 여기서, 여럿의 대화는 접두사로 알 수 없어 방을 확인할 때 거부한다
        let room = channel.starts_with(['C', 'G']) && is_id(channel);
        (room && is_ts(ts) && is_ts(oldest) && ts <= oldest).then(|| Thread {
            channel: channel.to_owned(),
            ts: ts.to_owned(),
            oldest: oldest.to_owned(),
        })
    }

    /// 방을 확인하고 `oldest` 뒤의 답글을 모두 읽어 JSON 배열로 준다. 일부만 읽었으면 실패다.
    /// `fetch`는 경로 하나를 상류에서 읽는다.
    pub(super) fn read(
        &self,
        mut fetch: impl FnMut(&str) -> Result<String, Failure>,
    ) -> Result<String, Failure> {
        self.check_room(&fetch(&format!("{INFO}?channel={}", self.channel))?)?;
        let first = format!(
            "{REPLIES}?channel={}&ts={}&oldest={}&limit={PAGE_SIZE}",
            self.channel, self.ts, self.oldest
        );
        let mut target = first.clone();
        let mut replies = Vec::new();
        for _ in 0..MAX_PAGES {
            let next = self.take_page(&fetch(&target)?, &mut replies)?;
            let Some(cursor) = next else {
                return serde_json::to_string(&replies).map_err(|_| Failure::UpstreamInvalid);
            };
            target = format!("{first}&cursor={cursor}");
        }
        Err(Failure::UpstreamTooLarge)
    }

    /// 1:1 대화, 여럿의 대화, 바깥 조직과 함께 쓰거나 그러려고 기다리는 방은 거부한다.
    fn check_room(&self, body: &str) -> Result<(), Failure> {
        let Info { channel: room } = parse(body)?;
        if room.id != self.channel {
            return Err(Failure::UpstreamInvalid);
        }
        if room.is_im || room.is_mpim || room.is_ext_shared || room.is_pending_ext_shared {
            return Err(Failure::RoomRefused);
        }
        Ok(())
    }

    /// 답글을 `replies`에 더하고, 더 있으면 다음 쪽의 커서를 쿼리에 넣을 모양으로 준다.
    fn take_page(&self, body: &str, replies: &mut Vec<Reply>) -> Result<Option<String>, Failure> {
        let page: Page = parse(body)?;
        for message in page.messages {
            let here = message.ts == self.ts || message.thread_ts.as_ref() == Some(&self.ts);
            let well_formed = is_ts(&message.ts)
                && message.user.as_deref().is_none_or(is_id)
                && message.bot_id.as_deref().is_none_or(is_id)
                && message
                    .subtype
                    .as_deref()
                    .is_none_or(|name| is_lower_name(name, 64, b'_'));
            if !here || !well_formed {
                return Err(Failure::UpstreamInvalid);
            }
            // 첫 글은 `oldest`와 상관없이 올 수 있다. 자릿수가 같아 글자 순서가 시각 순서다
            if message.ts > self.oldest {
                replies.push(Reply {
                    ts: message.ts,
                    user: message.user,
                    bot_id: message.bot_id,
                    subtype: message.subtype,
                });
            }
        }
        let cursor = page
            .response_metadata
            .and_then(|m| m.next_cursor)
            .filter(|cursor| !cursor.is_empty());
        match cursor {
            Some(cursor) => encode(&cursor).ok_or(Failure::UpstreamInvalid).map(Some),
            None if page.has_more => Err(Failure::UpstreamInvalid),
            None => Ok(None),
        }
    }
}

/// Slack은 실패도 HTTP 200으로 준다. `ok`가 참일 때만 본문을 읽는다.
fn parse<'a, T: Deserialize<'a>>(body: &'a str) -> Result<T, Failure> {
    let outcome: Outcome = serde_json::from_str(body).map_err(|_| Failure::UpstreamInvalid)?;
    if !outcome.ok {
        let error = outcome.error.unwrap_or_default();
        if error == "ratelimited" {
            return Err(Failure::RateLimited(DEFAULT_RETRY_SECONDS));
        }
        let reason = REASONS.into_iter().find(|known| *known == error);
        return Err(Failure::UpstreamRefused(reason.unwrap_or("other")));
    }
    serde_json::from_str(body).map_err(|_| Failure::UpstreamInvalid)
}

/// 429의 `Retry-After`(초).
pub(super) fn retry_after(header: Option<&str>) -> Failure {
    let seconds = header.and_then(|value| value.trim().parse().ok());
    Failure::RateLimited(seconds.unwrap_or(DEFAULT_RETRY_SECONDS).max(1))
}

/// 커서는 base64라 `+`, `/`, `=`만 바꿔 적는다. 그 밖의 글자가 있으면 None.
fn encode(cursor: &str) -> Option<String> {
    if cursor.len() > MAX_CURSOR_BYTES {
        return None;
    }
    let mut out = String::with_capacity(cursor.len());
    for c in cursor.chars() {
        match c {
            '+' => out.push_str("%2B"),
            '/' => out.push_str("%2F"),
            '=' => out.push_str("%3D"),
            '-' | '_' => out.push(c),
            _ if c.is_ascii_alphanumeric() => out.push(c),
            _ => return None,
        }
    }
    Some(out)
}

/// 방, 사용자, 봇의 id.
fn is_id(id: &str) -> bool {
    (2..=32).contains(&id.len())
        && id.starts_with(|c: char| c.is_ascii_uppercase())
        && id
            .bytes()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
}

/// `^[0-9]{10}\.[0-9]{6}$`
fn is_ts(ts: &str) -> bool {
    ts.split_once('.').is_some_and(|(seconds, rest)| {
        let digits = |part: &str| part.bytes().all(|b| b.is_ascii_digit());
        seconds.len() == 10 && rest.len() == 6 && digits(seconds) && digits(rest)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    const ROOT: &str = "1700000000.000100";
    const CALL: &str = "1700000100.000200";
    const LATER: &str = "1700000200.000300";

    fn thread() -> Thread {
        Thread::new("C0EXAMPLE", ROOT, CALL).unwrap()
    }

    fn room() -> Value {
        json!({"ok": true, "channel": {"id": "C0EXAMPLE", "is_im": false, "is_mpim": false,
            "is_ext_shared": false, "is_pending_ext_shared": false}})
    }

    fn message(ts: &str) -> Value {
        json!({"type": "message", "user": "U0EXAMPLE", "ts": ts, "thread_ts": ROOT})
    }

    /// 방 확인 뒤에 `pages`를 차례로 준다. 결과와 보낸 경로.
    fn read(room: &Value, pages: &[Value]) -> (Result<Value, Failure>, Vec<String>) {
        let mut sent = Vec::new();
        let result = thread().read(|target| {
            let at = sent.len();
            sent.push(target.to_owned());
            Ok(at.checked_sub(1).map_or(room, |i| &pages[i]).to_string())
        });
        (
            result.map(|text| serde_json::from_str(&text).unwrap()),
            sent,
        )
    }

    fn one(page: Value) -> Result<Value, Failure> {
        read(&room(), &[page]).0
    }

    #[test]
    fn thread_is_pinned_by_valid_ids() {
        assert!(Thread::new("G0EXAMPLE", ROOT, ROOT).is_some());
        for channel in [
            "",
            "C",
            "D0EXAMPLE",
            "U0EXAMPLE",
            "c0example",
            "C0/EXAMPLE",
            "#general",
        ] {
            assert!(Thread::new(channel, ROOT, CALL).is_none(), "{channel}");
        }
        for ts in [
            "",
            "1700000000",
            "1700000000.0001",
            "17000000000.000100",
            "170000000a.000100",
            "1700000000,000100",
        ] {
            assert!(Thread::new("C0EXAMPLE", ts, CALL).is_none(), "{ts}");
            assert!(Thread::new("C0EXAMPLE", ROOT, ts).is_none(), "{ts}");
        }
        // 부른 글이 스레드의 첫 글보다 앞일 수 없다
        assert!(Thread::new("C0EXAMPLE", CALL, ROOT).is_none());
    }

    #[test]
    fn only_listed_fields_are_returned() {
        let mut full = message(LATER);
        full["text"] = "marker".into();
        full["blocks"] = json!([{"type": "marker"}]);
        full["files"] = json!([{"url_private": "https://files.example.com/marker"}]);
        full["user_profile"] = json!({"email": "marker@example.com"});
        full["subtype"] = "file_share".into();
        let mut bot = message(LATER);
        bot["user"] = Value::Null;
        bot["bot_id"] = "B0EXAMPLE".into();
        let root = json!({"user": "U0EXAMPLE", "ts": ROOT, "text": "marker"});
        let (result, sent) = read(
            &room(),
            &[json!({"ok": true, "messages": [root, message(CALL), full, bot], "has_more": false})],
        );
        assert_eq!(
            result.unwrap(),
            json!([
                {"ts": LATER, "user": "U0EXAMPLE", "subtype": "file_share"},
                {"ts": LATER, "bot_id": "B0EXAMPLE"},
            ])
        );
        assert_eq!(
            sent,
            [
                "/api/conversations.info?channel=C0EXAMPLE".to_owned(),
                format!(
                    "/api/conversations.replies?channel=C0EXAMPLE&ts={ROOT}&oldest={CALL}&limit=100"
                ),
            ]
        );
    }

    #[test]
    fn closed_rooms_are_refused_before_reading() {
        for flag in ["is_im", "is_mpim", "is_ext_shared", "is_pending_ext_shared"] {
            let mut room = room();
            room["channel"][flag] = true.into();
            let (result, sent) = read(&room, &[]);
            assert_eq!(result, Err(Failure::RoomRefused), "{flag}");
            assert_eq!(sent.len(), 1);
        }
        for (key, value) in [
            ("id", json!("C0OTHER")),
            ("is_im", Value::Null),
            ("is_mpim", Value::Null),
            ("is_ext_shared", Value::Null),
            ("is_ext_shared", json!("false")),
        ] {
            let mut room = room();
            room["channel"][key] = value;
            let (result, sent) = read(&room, &[]);
            assert_eq!(result, Err(Failure::UpstreamInvalid), "{key}");
            assert_eq!(sent.len(), 1);
        }
        for key in ["id", "is_im", "is_mpim", "is_ext_shared"] {
            let mut room = room();
            room["channel"].as_object_mut().unwrap().remove(key);
            assert_eq!(read(&room, &[]).0, Err(Failure::UpstreamInvalid), "{key}");
        }
    }

    #[test]
    fn refusals_are_not_read_as_success() {
        let refused = |error: Value| json!({"ok": false, "error": error, "messages": []});
        assert_eq!(
            one(refused(json!("missing_scope"))),
            Err(Failure::UpstreamRefused("missing_scope"))
        );
        for unknown in [json!("marker"), Value::Null] {
            assert_eq!(
                one(refused(unknown)),
                Err(Failure::UpstreamRefused("other"))
            );
        }
        assert_eq!(
            one(refused(json!("ratelimited"))),
            Err(Failure::RateLimited(60))
        );
        let (result, sent) = read(&refused(json!("channel_not_found")), &[]);
        assert_eq!(result, Err(Failure::UpstreamRefused("channel_not_found")));
        assert_eq!(sent.len(), 1);
        for body in [
            json!({"messages": []}),
            json!({"ok": "true", "messages": []}),
            json!({"ok": true}),
            json!("ok"),
        ] {
            assert_eq!(one(body.clone()), Err(Failure::UpstreamInvalid), "{body}");
        }
    }

    #[test]
    fn malformed_or_foreign_messages_are_refused() {
        for (key, value) in [
            ("ts", json!("marker")),
            ("thread_ts", json!(LATER)),
            ("thread_ts", Value::Null),
            ("user", json!("marker text")),
            ("user", json!({"id": "U0EXAMPLE"})),
            ("bot_id", json!("marker@example.com")),
            ("subtype", json!("Marker text")),
        ] {
            let mut bad = message(LATER);
            bad[key] = value;
            let page = json!({"ok": true, "messages": [message(LATER), bad]});
            assert_eq!(one(page), Err(Failure::UpstreamInvalid), "{key}");
        }
    }

    fn page(next: &str) -> Value {
        json!({"ok": true, "messages": [message(LATER)], "has_more": true,
            "response_metadata": {"next_cursor": next}})
    }

    #[test]
    fn pages_are_followed_to_the_end_or_refused() {
        let last = json!({"ok": true, "messages": [message(LATER)], "has_more": false,
            "response_metadata": {"next_cursor": ""}});
        let mut pages = vec![page("bmV4dA+/="); MAX_PAGES - 1];
        pages.push(last);
        let (result, sent) = read(&room(), &pages);
        assert_eq!(result.unwrap().as_array().unwrap().len(), MAX_PAGES);
        assert_eq!(sent.len(), MAX_REQUESTS);
        assert!(!sent[1].contains("cursor"));
        assert!(
            sent[2..]
                .iter()
                .all(|t| t.starts_with(&sent[1]) && t.ends_with("&cursor=bmV4dA%2B%2F%3D"))
        );

        let (result, sent) = read(&room(), &vec![page("a"); MAX_PAGES]);
        assert_eq!(result, Err(Failure::UpstreamTooLarge));
        assert_eq!(sent.len(), MAX_REQUESTS);

        let long = "a".repeat(MAX_CURSOR_BYTES + 1);
        // 더 있다면서 커서를 주지 않으면 일부만 읽은 것이다
        for cursor in ["", "a&channel=C0OTHER", "a b", "a%20", "가", &long] {
            assert_eq!(one(page(cursor)), Err(Failure::UpstreamInvalid), "{cursor}");
        }
    }

    #[test]
    fn retry_after_rules() {
        for (header, seconds) in [
            (Some("30"), 30),
            (Some("0"), 1),
            (None, 60),
            (Some("-1"), 60),
            (Some("Wed, 21 Oct 2026 07:28:00 GMT"), 60),
        ] {
            assert_eq!(
                retry_after(header),
                Failure::RateLimited(seconds),
                "{header:?}"
            );
        }
    }
}
