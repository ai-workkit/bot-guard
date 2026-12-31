//! ontology와 공유하는 규칙 벡터. 같은 파일로 Go 쪽도 같은 판정을 내야 한다.
//! 원본은 ontology의 `testdata/rules/vectors.json`이고 `scripts/pins.sh`가 고정한 커밋에서 옮긴다.

mod common;

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD as B64;
use bot_guard::actions::CheckSpec;
use bot_guard::actions::rules::Rule;
use bot_guard::approval::ParamValue;
use bot_guard::config::{GuardConfig, Lists};
use serde::Deserialize;
use serde_json::{Map, Value};

const VECTORS: &str = include_str!("../testdata/rules/vectors.json");

/// 실행 직전에 도는 규칙. `Rule`과 같아야 한다.
const EXECUTED: [&str; 5] = [
    "cidr_disjoint",
    "cidr_not_in",
    "cidr_prefix_min",
    "in_config",
    "outside_window",
];

/// 실행기가 돌리지 않는 규칙. 객체 저장소를 읽거나 게시기만 쓴다.
/// ontology에 규칙이 생기면 어느 목록에 넣을지 정해야 테스트가 통과한다.
const ELSEWHERE: [&str; 17] = [
    "active_mutes_max",
    "attachment_items_max",
    "attachment_paths_changed",
    "check_run_passed",
    "digest_deployed_before",
    "digest_running",
    "evidence_not_marked",
    "head_sha_current",
    "matchers_single_alert",
    "mute_of_alert",
    "no_active_overlap",
    "no_open_duplicate",
    "no_open_incident",
    "once_per_run",
    "pr_of_run",
    "review_of_pr",
    "slo_alert_has_incident",
];

#[derive(Deserialize)]
struct Vector {
    name: String,
    rule: String,
    args: Map<String, Value>,
    params: BTreeMap<String, Value>,
    now: Option<String>,
    #[serde(default)]
    config: VectorConfig,
    pass: bool,
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct VectorConfig {
    #[serde(default)]
    lists: BTreeMap<String, Vec<String>>,
    #[serde(default)]
    windows: BTreeMap<String, Vec<VectorWindow>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct VectorWindow {
    start: String,
    end: String,
}

impl VectorConfig {
    /// 운영과 같은 길로 읽도록 `guard.toml`로 옮긴다.
    fn lists(&self) -> Lists {
        let key = B64.encode(common::signing_key().verifying_key().to_bytes());
        let mut toml = format!(
            "[approval]\nmin_approvers = 1\nmax_ttl_secs = 60\nclock_skew_secs = 0\n\
             [[approval.keys]]\nid = \"k\"\npublic_key = \"{key}\"\n[exec.lists]\n"
        );
        for (name, items) in &self.lists {
            writeln!(toml, "{name} = {items:?}").unwrap();
        }
        toml += "[exec.windows]\n";
        for (name, windows) in &self.windows {
            let windows: Vec<_> = windows
                .iter()
                .map(|w| format!("{{ start = {}, end = {} }}", w.start, w.end))
                .collect();
            writeln!(toml, "{name} = [{}]", windows.join(", ")).unwrap();
        }
        GuardConfig::from_toml_str(&toml)
            .unwrap()
            .exec
            .unwrap()
            .lists
    }
}

impl Vector {
    fn holds(&self) -> bool {
        let check = CheckSpec {
            id: "id_of_check".into(),
            rule: self.rule.clone(),
            args: self.args.clone(),
        };
        let rule = Rule::compile(&check, &self.config.lists()).unwrap();
        let params = self
            .params
            .iter()
            .map(|(k, v)| (k.clone(), ParamValue::deserialize(v).unwrap()))
            .collect();
        // 시각을 보는 규칙만 `now`를 적는다.
        let now = self
            .now
            .as_ref()
            .map_or(0, |t| t.parse::<jiff::Timestamp>().unwrap().as_second());
        rule.holds(&params, now)
    }
}

fn vectors() -> Vec<Vector> {
    serde_json::from_str(VECTORS).unwrap()
}

#[test]
fn verdicts_match_ontology() {
    let wrong: Vec<_> = vectors()
        .iter()
        .filter(|v| EXECUTED.contains(&v.rule.as_str()))
        .filter(|v| v.holds() != v.pass)
        .map(|v| format!("{}/{}: ontology는 pass={}", v.rule, v.name, v.pass))
        .collect();
    assert!(wrong.is_empty(), "{wrong:#?}");
}

#[test]
fn every_rule_is_covered_or_listed() {
    let vectors = vectors();
    let rules: BTreeSet<_> = vectors.iter().map(|v| v.rule.as_str()).collect();
    let known: BTreeSet<_> = EXECUTED.into_iter().chain(ELSEWHERE).collect();
    assert_eq!(rules, known);
    for rule in EXECUTED {
        for pass in [true, false] {
            let covered = vectors.iter().any(|v| v.rule == rule && v.pass == pass);
            assert!(covered, "{rule}: pass={pass} 사례가 없음");
        }
    }
    // 실행기가 새로 돌리게 된 규칙은 EXECUTED로 옮긴다.
    for rule in ELSEWHERE {
        let check = CheckSpec {
            id: "c".into(),
            rule: rule.into(),
            args: Map::new(),
        };
        assert_eq!(
            Rule::compile(&check, &Lists::default()),
            Err("unknown_rule")
        );
    }
}
