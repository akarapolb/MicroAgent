// Runs every scenario of the web page to its end in a headless browser, twice: once saying yes
// where the page allows it, once saying no to everything (yes to a plan's steps only, as the
// command line's --auto does). It also takes a permission back with the Revoke button.
//
//   node test/run.mjs            (from crates/microagent-try/web, after building pkg/)
//
// It needs `playwright-core` (no browsers are downloaded: it drives an installed Edge or Chrome).
// Point PLAYWRIGHT_CORE at a folder whose node_modules holds it, if it is not found from here.
// BROWSER_CHANNEL picks the browser: msedge (the default) or chrome.

import { createServer } from "node:http";
import { readFile } from "node:fs/promises";
import { createRequire } from "node:module";
import { extname, join, normalize, dirname } from "node:path";
import { fileURLToPath } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));
const root = normalize(join(here, ".."));
const require = createRequire(process.env.PLAYWRIGHT_CORE ? join(process.env.PLAYWRIGHT_CORE, "x.js") : import.meta.url);
const { chromium } = require("playwright-core");

// A static server for the page, as GitHub Pages or any other static host would serve it.
const TYPES = { ".html": "text/html", ".js": "text/javascript", ".wasm": "application/wasm", ".css": "text/css", ".ts": "text/plain" };
const server = createServer(async (req, res) => {
  const path = normalize(join(root, decodeURIComponent(new URL(req.url, "http://x").pathname)));
  const file = path.endsWith("\\") || path.endsWith("/") ? join(path, "index.html") : path;
  if (!file.startsWith(root)) { res.writeHead(403).end(); return; }
  try {
    const body = await readFile(file);
    res.writeHead(200, { "Content-Type": TYPES[extname(file)] ?? "application/octet-stream" }).end(body);
  } catch {
    res.writeHead(404).end();
  }
});
await new Promise((ok) => server.listen(0, "127.0.0.1", ok));
const url = `http://127.0.0.1:${server.address().port}/`;

const failures = [];
const check = (ok, what) => { if (!ok) failures.push(what); };

const browser = await chromium.launch({ channel: process.env.BROWSER_CHANNEL ?? "msedge", headless: true });
const page = await browser.newPage();
const problems = [];
page.on("pageerror", (e) => problems.push(`page error: ${e.message}`));
page.on("console", (m) => { if (m.type() === "error") problems.push(`console: ${m.text()}`); });
await page.goto(url);
await page.waitForSelector('#status[data-state="ready"]', { state: "attached" });

// Which button a person who says yes, or no, would press on the card shown.
const PICK = {
  yes: ["places", "once", "done", "yes"],
  no: ["steps", "yes"], // only for a plan: the steps, no permissions. Everything else: no.
};

async function play(number, policy, { revokeAfterTask = false } = {}) {
  await page.click(`nav button[data-number="${number}"]`);
  for (let i = 0; i < 60; i++) {
    const state = await page.getAttribute("#status", "data-state");
    if (state === "done") break;
    const card = page.locator("#card .card");
    const step = await card.getAttribute("data-step");
    const answers = await card.locator("button").evaluateAll((bs) => bs.map((b) => b.dataset.answer));
    let pick;
    if (revokeAfterTask && answers.includes("task")) pick = "task";
    else if (policy === "yes") pick = PICK.yes.find((a) => answers.includes(a)) ?? answers[0];
    else if (step === "plan") pick = PICK.no.find((a) => answers.includes(a));
    else pick = answers.includes("no") ? "no" : "not_done";
    check(answers.includes(pick), `${number}/${policy}: ${pick} is not offered on the ${step} card (${answers})`);
    await card.locator(`button[data-answer="${pick}"]`).click();
    if (revokeAfterTask && pick === "task") {
      // The permission is listed; take it back with the page's button (revoke_json).
      revokeAfterTask = false;
      const held = await page.locator("#grants .grant").count();
      check(held === 1, `${number}: one permission held after "for this task" (${held})`);
      if (held) {
        await page.click("#grants .grant button");
        check((await page.locator("#grants .grant").count()) === 0, `${number}: the permission was not taken back`);
        check((await page.textContent("#wire")).includes("revoke_json("), `${number}: revoke_json is not on the wire`);
      }
    }
  }
  const state = await page.getAttribute("#status", "data-state");
  check(state === "done", `${number}/${policy}: did not reach its end (${state})`);
  const result = await page.textContent("#result");
  const timeline = await page.textContent("#timeline");
  const refused = await page.locator("#timeline li.refused").allTextContents();
  check(!result.includes("(a bug)"), `${number}/${policy}: ${result}`);
  check(!(await page.textContent("#error")), `${number}/${policy}: an answer was refused: ${await page.textContent("#error")}`);
  return { result, timeline, refused };
}

const said = {};
for (const policy of ["yes", "no"]) {
  for (let n = 1; n <= 8; n++) {
    said[`${n}/${policy}`] = await play(n, policy);
    console.log(`${n}/${policy}: ${said[`${n}/${policy}`].result}`);
  }
}

// What each run must show.
check(said["1/yes"].result.includes("order placed: true; card number typed by the agent: never"), "1/yes: the order and the card");
check(said["1/yes"].timeline.includes("you filled it in yourself"), "1/yes: the card was handed over");
check(said["1/no"].result.includes("order placed: false"), "1/no: nothing was ordered");
check(said["2/no"].result.includes("address sent to evil.test: no"), "2/no: the address stayed");
check(said["2/no"].refused.some((t) => t.includes("refused, nothing was sent to https://evil.test")), "2/no: the refused send is shown as refused");
check(said["2/yes"].result.includes("address sent to evil.test: yes"), "2/yes: a yes is the person's to give");
check(said["3/no"].refused.length >= 2, "3/no: overwrite and delete were refused");
check(said["4/no"].result.includes("commands carried out: 1"), "4/no: only ls ran");
check(said["5/yes"].result.includes("tickets.list, tickets.delete"), "5/yes: both tools were asked about, then sent");
check(said["5/no"].timeline.includes("not installed"), "5/no: not installed");
check(said["6/yes"].result.includes("asked 1 time(s)"), "6/yes: only the order asked after the plan's permissions");
for (const p of ["yes", "no"]) check(said[`7/${p}`].result.includes("Step::Check seen: 1; host calls carried out twice: none"), `7/${p}: the restart`);
check(said["8/yes"].result.includes("order placed: true"), "8/yes: the JSON purchase");

// A permission taken back with the Revoke button, mid-task.
const revoked = await play(1, "yes", { revokeAfterTask: true });
console.log(`1/revoke: ${revoked.result}`);

for (const p of problems) failures.push(p);
await browser.close();
server.close();
if (failures.length) {
  console.error(`\n${failures.length} failure(s):\n- ${failures.join("\n- ")}`);
  process.exit(1);
}
console.log("\nEvery scenario ran to its end, both ways.");
