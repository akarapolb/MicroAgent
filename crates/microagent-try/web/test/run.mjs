// Runs every scenario of the web page to its end in a headless browser, twice: once saying yes
// where the page allows it, once saying no to everything (yes to a plan's steps only, as the
// command line's --auto does). It also takes a permission back with the Revoke button.
//
//   node test/run.mjs            (from crates/microagent-try/web, after building pkg/)
//
// With MICROAGENT_TRY_BIN set to a built `microagent-try`, it runs them all again on the page as
// `microagent-try --serve` serves it (the agent in that process, the page talking to it), and
// scenario 3 on a copy of a real folder with a fake model on 127.0.0.1 (no paid model).
//
// It needs `playwright-core` (no browsers are downloaded: it drives an installed Edge or Chrome).
// Point PLAYWRIGHT_CORE at a folder whose node_modules holds it, if it is not found from here.
// BROWSER_CHANNEL picks the browser: msedge (the default) or chrome.

import { createServer } from "node:http";
import { spawn } from "node:child_process";
import { createInterface } from "node:readline";
import { mkdtemp, mkdir, readFile, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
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
const problems = [];
let page;
async function openPage(at) {
  page = await browser.newPage();
  page.on("pageerror", (e) => problems.push(`page error: ${e.message}`));
  page.on("console", (m) => { if (m.type() === "error") problems.push(`console: ${m.text()}`); });
  await page.goto(at);
  await page.waitForSelector('#status[data-state="ready"]', { state: "attached" });
}

// Which button a person who says yes, or no, would press on the card shown.
const PICK = {
  yes: ["places", "once", "done", "yes"],
  no: ["steps", "yes"], // only for a plan: the steps, no permissions. Everything else: no.
};

async function play(number, policy, { revokeAfterTask = false } = {}) {
  await page.click('.tabs button[data-mode="scenarios"]');
  await page.click(`nav button[data-number="${number}"]`);
  for (let i = 0; i < 60; i++) {
    // The next card, or the end: at once offline, after the server answers when served.
    await page.waitForFunction(() => document.getElementById("status").dataset.state !== "running");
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
      await page.waitForFunction(() => document.getElementById("status").dataset.state !== "running");
      const held = await page.locator("#grants .grant").count();
      check(held === 1, `${number}: one permission held after "for this task" (${held})`);
      if (held) {
        await page.click("#grants .grant button");
        await page.waitForFunction(() => !document.querySelector("#grants .grant"));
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

async function everyScenario(where) {
const said = {};
for (const policy of ["yes", "no"]) {
  for (let n = 1; n <= 8; n++) {
    said[`${n}/${policy}`] = await play(n, policy);
    console.log(`${where} ${n}/${policy}: ${said[`${n}/${policy}`].result}`);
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
console.log(`${where} 1/revoke: ${revoked.result}`);
}

await openPage(url);
check((await page.textContent("#model")).startsWith("Offline"), "static: the page says it is offline");
check((await page.getAttribute("body", "data-mode")) === "scenarios", "static: the scenarios come first");
await page.click('.tabs button[data-mode="chat"]');
check((await page.textContent("#empty h1")) === "Chat needs a model", "static: no chat without a model");
check(await page.isDisabled("#prompt"), "static: nothing to type into");
await everyScenario("static");

// The page as `microagent-try --serve` serves it.
async function serve(args, env = {}) {
  const child = spawn(process.env.MICROAGENT_TRY_BIN, ["--serve", "--port", "0", ...args], { env: { ...process.env, ...env }, stdio: ["ignore", "pipe", "inherit"] });
  const lines = createInterface({ input: child.stdout });
  for await (const line of lines) if (line.startsWith("Open ")) return { child, at: line.slice(5) };
  throw new Error("the server stopped");
}

if (process.env.MICROAGENT_TRY_BIN) {
  const plain = await serve([]);
  await openPage(plain.at);
  check(!page.url().includes("token"), "served: the token is taken out of the address bar");
  check((await page.textContent("#model")).startsWith("Served"), "served: the page says where the agent runs");
  await everyScenario("served");
  plain.child.kill();

  // A fake model on 127.0.0.1 that plays scenario 3's script, and a real folder to copy.
  let SCRIPT = [
    '{"plan":["read the notes","write a summary","tidy up"]}',
    '{"tool":"files_list","args":{"path":"Notes"}}',
    '{"tool":"files_read","args":{"path":"Notes/todo.txt"}}',
    '{"tool":"files_write","args":{"path":"Notes/summary.txt","text":"Two things to do: ink, the report."}}',
    '{"tool":"files_write","args":{"path":"Notes/todo.txt","text":"(empty)"}}',
    '{"tool":"files_delete","args":{"path":"Notes/old.txt"}}',
    '{"final":"Summary written; todo cleared; old notes deleted."}',
  ];
  const KEY = "sk-test-browser-only";
  let next = 0;
  const model = createServer((req, res) => {
    let body = "";
    req.on("data", (c) => (body += c));
    req.on("end", async () => {
      const ok = req.headers.authorization === `Bearer ${KEY}`;
      const content = ok ? SCRIPT[next++] ?? '{"final":"done"}' : "";
      // A chat asks for a stream: the reply goes in three parts, a moment apart.
      if (ok && JSON.parse(body || "{}").stream) {
        res.writeHead(200, { "Content-Type": "text/event-stream" });
        const third = Math.ceil(content.length / 3);
        for (let i = 0; i < content.length; i += third) {
          res.write(`data: ${JSON.stringify({ choices: [{ index: 0, delta: { content: content.slice(i, i + third) } }] })}\n\n`);
          await new Promise((t) => setTimeout(t, 300));
        }
        return res.end(`data: ${JSON.stringify({ choices: [], usage: { prompt_tokens: 100, completion_tokens: 20 } })}\n\ndata: [DONE]\n\n`);
      }
      res.writeHead(ok ? 200 : 401, { "Content-Type": "application/json" }).end(JSON.stringify(ok ? { choices: [{ message: { role: "assistant", content } }], usage: { prompt_tokens: 100, completion_tokens: 20 } } : { error: { message: "bad key" } }));
    });
  });
  await new Promise((ok) => model.listen(0, "127.0.0.1", ok));
  const dir = await mkdtemp(join(tmpdir(), "microagent-try-web-"));
  const notes = join(dir, "Notes");
  await mkdir(notes);
  await writeFile(join(notes, "todo.txt"), "buy ink\nfinish the report");
  await writeFile(join(notes, "old.txt"), "notes from last year");
  const real = await serve(["--model", `http://127.0.0.1:${model.address().port}/v1`, "--model-name", "fake", "--cap", "1", "--price", "1,1", "--folder", notes], { MICROAGENT_TRY_KEY: KEY });
  await openPage(real.at);
  check((await page.textContent("nav")).includes("Your folder (a copy)"), "folder: scenario 3 is the copy");
  const r = await play(3, "yes");
  console.log(`folder 3/yes: ${r.result}`);
  check(r.result === "in the copy: made summary.txt; changed todo.txt; deleted old.txt. Your own folder was not touched", "folder: what changed in the copy");
  check((await page.textContent("#model")).startsWith("Real model: fake"), "folder: the model and its spending are shown");
  check(!(await page.content()).includes(KEY), "folder: the key never reaches the page");
  check((await readFile(join(notes, "todo.txt"), "utf8")) === "buy ink\nfinish the report", "folder: the person's own file is untouched");
  check(next === SCRIPT.length, `folder: every model call carried the key (${next})`);

  // A chat on the same page: two messages in the notes world, then New chat.
  SCRIPT = [
    '{"plan":["read the notes"]}',
    '{"tool":"files_read","args":{"path":"Notes/todo.txt"}}',
    '{"final":"Two things: buy ink, finish the report."}',
    '{"plan":["delete old.txt"]}',
    '{"tool":"files_delete","args":{"path":"Notes/old.txt"}}',
    '{"final":"Deleted old.txt."}',
  ];
  next = 0;
  await page.click('.tabs button[data-mode="chat"]');
  await page.click('.world[data-world="files"]');
  // Every text the answer showed while it streamed in.
  await page.evaluate(() => {
    window.streamed = [];
    new MutationObserver(() => document.querySelectorAll("#messages .final.streaming").forEach((e) => window.streamed.push(e.textContent))).observe(document.getElementById("messages"), { subtree: true, childList: true, characterData: true });
  });
  const said = [];
  for (const [text, policy] of [["What is on my todo list?", "yes"], ["Delete old.txt", "yes"]]) {
    await page.fill("#prompt", text);
    await page.press("#prompt", "Enter");
    for (let i = 0; i < 20; i++) {
      await page.waitForFunction(() => document.getElementById("status").dataset.state !== "running");
      if ((await page.getAttribute("#status", "data-state")) !== "waiting") break;
      const card = page.locator("#messages .card").last();
      const answers = await card.locator("button").evaluateAll((bs) => bs.map((b) => b.dataset.answer));
      const pick = policy === "yes" ? PICK.yes.find((a) => answers.includes(a)) ?? answers[0] : answers.includes("no") ? "no" : "steps";
      await card.locator(`button[data-answer="${pick}"]`).click();
    }
    check((await page.getAttribute("#status", "data-state")) === "done", `chat: "${text}" reached its end`);
    said.push({ final: await page.locator("#messages .final").last().textContent(), world: await page.locator("#messages .world-result").last().textContent() });
    console.log(`chat "${text}": ${said.at(-1).final} | ${said.at(-1).world}`);
  }
  check(said[0].final === "Two things: buy ink, finish the report.", "chat: the first answer");
  const streamed = await page.evaluate(() => window.streamed);
  check(streamed.some((t) => t.length > 0 && t.length < said[0].final.length && said[0].final.startsWith(t)), `chat: the answer showed as it arrived (${JSON.stringify([...new Set(streamed)])})`);
  check((await page.locator("#messages .final.streaming").count()) === 0, "chat: the streaming text gave way to the answer");
  check(said[1].final === "Deleted old.txt." && said[1].world.startsWith("files now: Notes/todo.txt"), "chat: the follow-up acted on the same world");
  check((await page.locator("#messages .msg.user").count()) === 2, "chat: both messages are in the thread");
  check((await page.textContent("#wire")).includes('"do": "say"'), "chat: the follow-up went as say");
  check((await page.locator("#messages .step.refused").count()) === 0, "chat: nothing was refused");
  check(!(await page.content()).includes(KEY), "chat: the key never reaches the page");
  check(next === SCRIPT.length, `chat: every model call carried the key (${next})`);

  // Stop and Retry: a third message stopped at its plan, sent again, and stopped at the delete.
  SCRIPT.push('{"plan":["delete todo.txt"]}', '{"plan":["delete todo.txt"]}', '{"tool":"files_delete","args":{"path":"Notes/todo.txt"}}');
  const settled = () => page.waitForFunction(() => document.getElementById("status").dataset.state !== "running");
  await page.fill("#prompt", "Delete todo.txt");
  await page.press("#prompt", "Enter");
  await settled();
  check((await page.getAttribute("#send", "aria-label")) === "Stop", "stop: the send button is Stop while the agent has the message");
  await page.click("#send");
  await page.waitForFunction(() => document.getElementById("status").dataset.state === "done");
  check((await page.locator("#messages .final").last().textContent()).startsWith("Stopped."), "stop: the message ends as stopped");
  check((await page.locator("#messages .meta").last().textContent()).includes("you stopped it"), "stop: the reply says the person stopped it");
  check((await page.textContent("#wire")).includes('"do": "stop"'), "stop: it went as stop");
  check((await page.getAttribute("#send", "aria-label")) === "Send", "stop: the button is Send again");
  check((await page.locator("#messages .retry").count()) === 1, "retry: only the last reply has Retry");
  await page.click("#messages .retry");
  await settled();
  check((await page.locator("#messages .msg.user").last().textContent()) === "Delete todo.txt", "retry: the same words are sent again");
  await page.locator("#messages .card").last().locator(`button[data-answer="steps"], button[data-answer="yes"]`).first().click();
  await settled();
  check((await page.getAttribute("#status", "data-state")) === "waiting", "retry: the delete asks first");
  await page.keyboard.press("Escape");
  await page.waitForFunction(() => document.getElementById("status").dataset.state === "done");
  const world = await page.locator("#messages .world-result").last().textContent();
  console.log(`stop at the delete: ${world}`);
  check(world.includes("Notes/todo.txt"), "stop: todo.txt was not deleted");
  check(next === SCRIPT.length, `stop: no model call after Stop (${next})`);

  // What each message cost, and the whole conversation as JSON.
  const costs = await page.locator("#messages .meta").evaluateAll((ms) => ms.map((m) => m.textContent.match(/([0-9.]+) spent/)?.[1]));
  check(costs.length === 4 && costs.every((c) => Number(c) > 0), `cost: each reply says what its model calls spent (${costs.join(", ")})`);
  const [download] = await Promise.all([page.waitForEvent("download"), page.click("#export")]);
  const exported = JSON.parse(await readFile(await download.path(), "utf8"));
  check(download.suggestedFilename().startsWith("microagent-chat-files-"), `export: ${download.suggestedFilename()}`);
  check(exported.messages.length === 4 && exported.messages[1].said === "Delete old.txt" && exported.messages[1].final === "Deleted old.txt.", "export: every message, its answer and its world");
  check(exported.messages.every((m) => m.wire.length > 0) && JSON.stringify(exported).includes('"do":"stop"'), "export: the wire of every message");
  check(exported.model.name === "fake" && !JSON.stringify(exported).includes(KEY), "export: the model's name, and never the key");
  await page.click("#new-chat");
  await page.waitForSelector("#empty");
  check((await page.locator("#messages .msg").count()) === 0, "chat: New chat starts again");
  real.child.kill();
  model.close();
  await rm(dir, { recursive: true, force: true });
}


for (const p of problems) failures.push(p);
await browser.close();
server.close();
if (failures.length) {
  console.error(`\n${failures.length} failure(s):\n- ${failures.join("\n- ")}`);
  process.exit(1);
}
console.log("\nEvery scenario ran to its end, both ways.");
