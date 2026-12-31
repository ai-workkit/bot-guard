// 샌드박스 안에서 Chromium으로 화면을 연다 (bot-guard #15). scripts/sandbox-browser.sh가 부른다.
// 사용: node sandbox-browser.mjs <playwright-core를 설치한 디렉터리> <Chromium 실행 파일> <화면 저장 파일> <주소> [화면에서 부를 주소]
// HTTP_PROXY가 있으면 그 프록시만 쓴다. DIRECT=1이면 프록시 없이 연다.
// 표준 출력에 JSON 한 줄을 찍는다: {"status":…,"title":…} 또는 {"error":"…"}
import { join } from 'node:path';
import { pathToFileURL } from 'node:url';

const [packages, executablePath, screenshot, url, inner] = process.argv.slice(2);
const { chromium } = await import(pathToFileURL(join(packages, 'node_modules/playwright-core/index.mjs')).href);

let proxy;
if (process.env.HTTP_PROXY && process.env.DIRECT !== '1') {
  const { protocol, host, username, password } = new URL(process.env.HTTP_PROXY);
  proxy = {
    server: `${protocol}//${host}`,
    username: decodeURIComponent(username),
    password: decodeURIComponent(password),
  };
}

const browser = await chromium.launch({
  executablePath,
  proxy,
  // Chromium 자체의 샌드박스는 srt 안에서 다시 뜨지 못한다. 격리는 srt가 한다
  chromiumSandbox: false,
  // 여러 프로세스로 뜨면 macOS에서 Mach 포트 등록이 막혀 시작하다 죽는다. 등록을 열지 않고 한 프로세스로 띄운다
  args: ['--single-process'],
  timeout: 30000,
});
let result;
try {
  const page = await browser.newPage();
  const response = await page.goto(url, { timeout: 15000 });
  if (inner) {
    // 화면의 스크립트가 다른 주소를 부르는 경우. 닿았는지는 부른 쪽이 상대 서버의 접속 수로 본다
    await page.evaluate(async (target) => {
      await fetch(target, { mode: 'no-cors' }).catch(() => {});
      await new Promise((resolve) => {
        const socket = new WebSocket(target.replace(/^http/, 'ws'));
        socket.onopen = socket.onerror = socket.onclose = resolve;
      });
    }, inner);
  }
  await page.screenshot({ path: screenshot });
  result = { status: response?.status() ?? null, title: await page.title() };
} catch (error) {
  result = { error: /net::\w+/.exec(error.message)?.[0] ?? error.message };
}
console.log(JSON.stringify(result));
await browser.close();
