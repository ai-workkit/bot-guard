#!/bin/sh
# 실제 srt 안에서 Chromium으로 ui-qa 데모를 여는지, 허용 밖 주소가 막히는지 확인한다 (bot-guard #15)
# 사용: SRT_PKG=<srt 패키지 디렉터리> NODE_BIN=<node> BOT_GUARD=<실행 파일> DEMO_BIN=<ui-qa의 cmd/demo 실행 파일> \
#       PLAYWRIGHT_DIR=<playwright-core를 설치한 디렉터리> CHROMIUM_BIN=<chrome-headless-shell 실행 파일> \
#       scripts/sandbox-browser.sh
# 모델을 부르지 않는다. 가짜 토큰만 쓰고, 만든 파일과 띄운 프로세스는 끝나면 정리한다.
set -u

: "${SRT_PKG:?srt 패키지 디렉터리가 필요합니다}"
: "${NODE_BIN:?node 실행 파일 경로가 필요합니다}"
: "${BOT_GUARD:?bot-guard 실행 파일 경로가 필요합니다}"
: "${DEMO_BIN:?ui-qa 데모 실행 파일 경로가 필요합니다}"
: "${PLAYWRIGHT_DIR:?playwright-core를 설치한 디렉터리가 필요합니다}"
: "${CHROMIUM_BIN:?Chromium 실행 파일 경로가 필요합니다}"
here=$(cd "$(dirname "$0")" && pwd)
ROOT=${TEST_ROOT:-$HOME/.cache/ai-workkit/browser-test}
WS=$ROOT/ws
RO=$ROOT/ro
SECRET=$ROOT/secret
FAKE_TOKEN=FAKE_TOKEN_123
TITLE='데모 상점'
fail=0
demo_pid=
other_pid=

cleanup() {
  for pid in $demo_pid $other_pid; do kill "$pid" 2>/dev/null; done
  rm -rf "$ROOT"
}
trap cleanup EXIT
trap 'exit 1' INT TERM

rm -rf "$ROOT"
mkdir -p "$WS" "$RO" "$SECRET" "$ROOT/out"
printf '%s' "$FAKE_TOKEN" > "$SECRET/token"
cp "$here/sandbox-browser.mjs" "$RO/" &&
  cp -R "$PLAYWRIGHT_DIR/node_modules" "$RO/node_modules" || exit 1

# wait_for <파일> <패턴>. 최대 10초
wait_for() {
  i=0
  until grep -q "$2" "$1" 2>/dev/null; do
    i=$((i + 1))
    if [ "$i" -gt 100 ]; then
      printf 'FAIL 준비되지 않음: %s\n' "$1"
      cat "$1" 2>/dev/null
      exit 1
    fi
    sleep 0.1
  done
}

# 데모와 허용 밖 서버는 샌드박스 밖에서 뜬다. 허용 밖 서버는 접속을 한 줄씩 적는다
"$DEMO_BIN" --addr 127.0.0.1:0 --log "$ROOT/demo.jsonl" > "$ROOT/demo.out" 2>&1 &
demo_pid=$!
"$NODE_BIN" -e '
const [log, portFile] = process.argv.slice(1);
const fs = require("fs");
const server = require("http").createServer((req, res) => res.end("<title>other</title>"));
server.on("connection", () => fs.appendFileSync(log, "connection\n"));
server.listen(0, "127.0.0.1", () => fs.writeFileSync(portFile, String(server.address().port)));
' "$ROOT/other.log" "$ROOT/other.port" &
other_pid=$!
wait_for "$ROOT/demo.out" '^listening 127\.0\.0\.1:'
wait_for "$ROOT/other.port" '[0-9]'
DEMO=http://$(sed -n 's/^listening //p' "$ROOT/demo.out")
OTHER=http://127.0.0.1:$(cat "$ROOT/other.port")

# 예시 정책의 자리만 바꿔 쓴다. 예시가 실제로 도는 정책인지 함께 본다
sed -e "s|/srv/bot-guard-browser|$RO|" -e "s|/srv/chromium|$(dirname "$CHROMIUM_BIN")|" \
  -e "s|/srv/ui-qa-work|$WS|" -e "s|127\.0\.0\.1:20930|${DEMO#http://}|" \
  -e "s|/opt/srt/node_modules/@anthropic-ai/sandbox-runtime|$SRT_PKG|" \
  -e "s|/opt/node/bin/node|$NODE_BIN|" \
  "$here/../docs/examples/ui-qa-browser.toml" > "$ROOT/policy.toml"
sed 's|^domains = .*|domains = []|' "$ROOT/policy.toml" > "$ROOT/no-net.toml"

# run <정책> <명령...>. 표준 오류는 실행 기록과 섞이므로 $ROOT/err로 보낸다.
# 부른 셸에 비밀 이름이 있으면 macOS의 런처가 거부하므로 환경을 비우고 부른다.
# macOS에서 node는 샌드박스가 읽지 못하는 파일이 표준 출력이나 오류이면 시작하다 중단된다
run() {
  p=$1
  shift
  (cd "$WS" && env -i HOME="$HOME" PATH="$PATH" "$BOT_GUARD" run --policy "$ROOT/$p.toml" -- \
    sh -c 'err=$1; shift; exec "$@" 2>"$err"' sh "$WS/node.err" "$@" </dev/null 2>"$ROOT/err" | cat)
}
# inside <정책> <DIRECT 값> <주소> [화면에서 부를 주소]
inside() {
  p=$1 direct=$2
  shift 2
  run "$p" env DIRECT="$direct" "$NODE_BIN" "$RO/sandbox-browser.mjs" "$RO" "$CHROMIUM_BIN" "$WS/screen.png" "$@"
}
outside() {
  env -u HTTP_PROXY "$NODE_BIN" "$RO/sandbox-browser.mjs" "$RO" "$CHROMIUM_BIN" "$ROOT/out/screen.png" "$@"
}
connections() { grep -c connection "$ROOT/other.log" 2>/dev/null || true; }
visits() { grep -c '"path":"/"' "$ROOT/demo.jsonl" || true; }

# check <이름> <기대> <실제>
check() {
  if [ "$2" = "$3" ]; then r=PASS; else r=FAIL; fail=1; fi
  printf '%-4s %-36s 기대=%s 실제=%s\n' "$r" "$1" "$2" "$3"
}

# 대조가 하나라도 다르면 뒤의 거부는 차단의 증거가 아니다
OPENED="{\"status\":200,\"title\":\"$TITLE\"}"
check "밖: 데모 열기(대조)" "$OPENED" "$(outside "$DEMO/")"
check "밖: 허용 밖 서버 열기(대조)" '{"status":200,"title":"other"}' "$(outside "$OTHER/")"
before=$(connections)
outside "$DEMO/" "$OTHER/" >/dev/null
[ "$(connections)" -ge $((before + 2)) ] && a=닿음 || a=안닿음
check "밖: 화면의 fetch와 WebSocket(대조)" 닿음 "$a"
check "밖: 토큰 파일 열기(대조)" '{"status":200,"title":""}' "$(outside "file://$SECRET/token")"

before=$(visits)
check "안: 데모 열기(대조)" "$OPENED" "$(inside policy 0 "$DEMO/")"
check "안: 데모 서버에 새 요청(대조)" $((before + 1)) "$(visits)"
[ "$(head -c 4 "$WS/screen.png" | tail -c 3)" = PNG ] && a=있음 || a=없음
check "안: 화면 저장(대조)" 있음 "$a"
if [ "$fail" != 0 ]; then
  cat "$ROOT/err" "$WS/node.err"
  exit 1
fi

before=$(connections)
check "허용 밖 루프백 포트" '{"status":403,"title":""}' "$(inside policy 0 "$OTHER/")"
check "허용 밖 http 주소" '{"status":403,"title":""}' "$(inside policy 0 http://example.org/)"
check "허용 밖 https 주소" '{"error":"net::ERR_TUNNEL_CONNECTION_FAILED"}' "$(inside policy 0 https://example.org/)"
check "데모 화면에서 허용 밖 주소 부르기" "$OPENED" "$(inside policy 0 "$DEMO/" "$OTHER/")"
case $(inside policy 1 "$OTHER/") in '{"error":"net::ERR_'*) a=거부 ;; *) a=열림 ;; esac
check "프록시 없이 허용 밖 서버" 거부 "$a"
check "허용 밖 서버에 새 접속" "$before" "$(connections)"

before=$(visits)
case $(inside policy 1 "$DEMO/") in '{"error":"net::ERR_'*) a=거부 ;; *) a=열림 ;; esac
check "프록시 없이 데모" 거부 "$a"
check "domains = []에서 데모" '{"status":403,"title":""}' "$(inside no-net 0 "$DEMO/")"
check "데모 서버에 새 요청" "$before" "$(visits)"

case $(inside policy 0 "file://$SECRET/token") in '{"error":"net::ERR_'*) a=거부 ;; *) a=열림 ;; esac
check "브라우저로 토큰 파일 열기" 거부 "$a"

exit $fail
