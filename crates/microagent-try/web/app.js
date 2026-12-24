// The page's one script. It plays the person: it shows what the agent asks, sends the person's
// answer back as JSON, and draws the wire.
//
// Two modes:
// - Chat: your own tasks, one message after another, in a world you pick (a fake shop, notes,
//   terminal or plugin, or a copy of your folder), with a real model. Needs `--serve --model`.
// - Scenarios: the eight scripted ones, as on the command line.
//
// Two ways to run, the same JSON either way:
// - Offline (the default, and on a static host): the scripted model, the fake world and the agent
//   run in WebAssembly, built from the same scenarios as `cargo run -p microagent-try`. Nothing
//   leaves the page. No chat: there is no model here, so no key ever sits in a page.
// - Served by `microagent-try --serve`: the agent and a real model run in that process on this
//   computer. The address it prints carries a token after `#`; the page keeps it for this tab
//   and sends it with each call. The model's key never comes near the page.

const $ = (id) => document.getElementById(id);

function el(tag, attrs = {}, ...children) {
  const e = document.createElement(tag);
  for (const [k, v] of Object.entries(attrs)) {
    if (v == null) continue;
    if (k === "class") e.className = v;
    else if (k.startsWith("data-") || k.startsWith("aria-") || k === "role" || k === "title") e.setAttribute(k, v);
    else if (k === "onclick") e.addEventListener("click", v);
    else e[k] = v;
  }
  for (const c of children.flat()) if (c != null && c !== false) e.append(c.nodeType ? c : document.createTextNode(String(c)));
  return e;
}

const plural = (n, word) => `${n} ${word}${n === 1 ? "" : "s"}`;

function cut(text, most = 140) {
  const t = String(text ?? "").replace(/\n/g, " | ");
  return t.length > most ? t.slice(0, most) + "..." : t;
}

// ---- icons: a few strokes each, drawn in the text's colour.
const ICONS = {
  logo: "M12 2.8 20 7.4v9.2l-8 4.6-8-4.6V7.4z M12 12l8-4.6 M12 12v9.2 M12 12 4 7.4",
  globe: "M12 3a9 9 0 1 0 0 18 9 9 0 0 0 0-18z M3 12h18 M12 3c2.5 2.6 3.8 5.6 3.8 9s-1.3 6.4-3.8 9 M12 3C9.5 5.6 8.2 8.6 8.2 12s1.3 6.4 3.8 9",
  file: "M14 3H7a2 2 0 0 0-2 2v14a2 2 0 0 0 2 2h10a2 2 0 0 0 2-2V8z M14 3v5h5 M9 13h6 M9 17h4",
  folder: "M3 7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z",
  terminal: "M4 5h16a1 1 0 0 1 1 1v12a1 1 0 0 1-1 1H4a1 1 0 0 1-1-1V6a1 1 0 0 1 1-1z M7 10l3 2.5L7 15 M12.5 15H17",
  plug: "M9 3v5 M15 3v5 M6 8h12v3a6 6 0 0 1-12 0z M12 17v4",
  tool: "M14.7 6.3a4 4 0 0 0-5.4 5.4L3.5 17.5a1.4 1.4 0 0 0 2 2l5.8-5.8a4 4 0 0 0 5.4-5.4l-2.4 2.4-2.2-.5-.5-2.2z",
  shield: "M12 3l7.5 3v5.6c0 4.6-3.2 8-7.5 9.4-4.3-1.4-7.5-4.8-7.5-9.4V6z M9 12l2 2 4-4",
  hand: "M8 12.5V6a1.5 1.5 0 0 1 3 0v5 M11 10.5V4.5a1.5 1.5 0 0 1 3 0v6 M14 10.5V6a1.5 1.5 0 0 1 3 0v7.5a6.5 6.5 0 0 1-6.5 6.5h-.7a6 6 0 0 1-4.9-2.6L3.3 14a1.5 1.5 0 0 1 2.4-1.8L8 14.5",
  list: "M9 6h11 M9 12h11 M9 18h11 M4.5 6h.01 M4.5 12h.01 M4.5 18h.01",
  info: "M12 3a9 9 0 1 0 0 18 9 9 0 0 0 0-18z M12 8h.01 M11 12h1v5h1",
  check: "M5 12.5l4.5 4.5L19 7.5",
  cross: "M6 6l12 12 M18 6 6 18",
  send: "M12 19V5 M5.5 11.5 12 5l6.5 6.5",
  stop: "M8 7h8a1 1 0 0 1 1 1v8a1 1 0 0 1-1 1H8a1 1 0 0 1-1-1V8a1 1 0 0 1 1-1z",
  retry: "M4 12a8 8 0 0 1 13.7-5.6L20 8.7 M20 4v4.7h-4.7 M20 12a8 8 0 0 1-13.7 5.6L4 15.3 M4 20v-4.7h4.7",
  plus: "M12 5v14 M5 12h14",
  panel: "M4 4h16a1 1 0 0 1 1 1v14a1 1 0 0 1-1 1H4a1 1 0 0 1-1-1V5a1 1 0 0 1 1-1z M15 4v16",
  chev: "M9 6l6 6-6 6",
  coin: "M12 3a9 9 0 1 0 0 18 9 9 0 0 0 0-18z M14.5 9.2c-.5-.8-1.4-1.2-2.5-1.2-1.5 0-2.5.8-2.5 1.9 0 2.6 5 1.4 5 4.2 0 1.1-1.1 1.9-2.5 1.9-1.2 0-2.2-.5-2.6-1.3 M12 6.5V8 M12 16v1.5",
  download: "M12 4v11 M7 10.5l5 5 5-5 M5 19.5h14",
  spark: "M12 3v4 M12 17v4 M3 12h4 M17 12h4 M5.6 5.6l2.8 2.8 M15.6 15.6l2.8 2.8 M5.6 18.4l2.8-2.8 M15.6 8.4l2.8-2.8",
};

function icon(name) {
  const NS = "http://www.w3.org/2000/svg";
  const svg = document.createElementNS(NS, "svg");
  svg.setAttribute("viewBox", "0 0 24 24");
  svg.setAttribute("class", "icon");
  svg.setAttribute("aria-hidden", "true");
  const path = document.createElementNS(NS, "path");
  path.setAttribute("d", ICONS[name] ?? ICONS.tool);
  svg.append(path);
  return svg;
}
for (const e of document.querySelectorAll("[data-icon]")) e.prepend(icon(e.dataset.icon));

// ---- the inspector: every message on the wire, and the permissions held.
function shownJson(msg) {
  const m = { ...msg };
  for (const k of ["system", "prompt"]) {
    if (typeof m[k] === "string" && m[k].length > 160) m[k] = m[k].slice(0, 160) + `... [${m[k].length} chars]`;
  }
  return JSON.stringify(m, null, 1);
}

function wire(entry) {
  const dir = entry.dir;
  const body = dir === "note" ? entry.text : shownJson(entry.msg);
  $("wire").append(el("div", { class: dir }, el("span", { class: "dir" }, dir), body));
  $("wire").lastChild.scrollIntoView({ block: "nearest" });
}

let session = null; // what the cards answer and the Revoke buttons revoke: the open chat or scenario

function grants(list) {
  const box = $("grants");
  box.replaceChildren();
  for (const g of list ?? []) {
    box.append(el("div", { class: "grant" },
      el("code", {}, JSON.stringify(g)),
      el("button", { "data-revoke": "1", onclick: () => session?.revoke(JSON.stringify(g)) }, "Revoke")));
  }
}

function showModel(model) {
  if (!model) return;
  chat.model = model;
  $("model").textContent = `Real model: ${model.name}, ${model.spent.toFixed(4)} spent of the cap ${model.cap}.`;
  $("model").title = `${$("model").textContent} The agent and the model run in microagent-try --serve on this computer; the key stays there.`;
  $("meter").hidden = false;
  $("meter").firstChild.style.width = `${Math.min(100, (100 * model.spent) / (model.cap || 1))}%`;
  $("meter").title = `${model.spent.toFixed(4)} spent of the cap ${model.cap}`;
}

const setState = (s) => ($("status").dataset.state = s);

// ---- the cards: what waits for the person. Only the offered answers become buttons.
const NAMES = { once: "Yes, once", task: "Yes, for this task", always: "Yes, always", no: "No" };

function facts(list) {
  if (!list?.length) return null;
  const dl = el("dl");
  for (const f of list) dl.append(el("dt", {}, f.name), el("dd", {}, f.value));
  return dl;
}

function buildCard(w, answer) {
  const buttons = (choices) => el("div", { class: "actions" },
    choices.map(([label, a, value]) => el("button", { "data-answer": value, onclick: () => answer(a) }, label)));
  const kicker = (name, text) => el("div", { class: "kicker" }, icon(name), text);
  switch (w.step) {
    case "install":
      return el("div", { class: "card every-time", "data-step": "install" },
        kicker("plug", "Before it starts"),
        el("h3", {}, "Install this plugin?"),
        el("ul", {}, w.lines.map((l) => el("li", {}, l)), w.warnings.map((l) => el("li", { class: "warning" }, l))),
        buttons([["Install", { do: "install", yes: true }, "yes"], ["Don't install", { do: "install", yes: false }, "no"]]));
    case "plan": {
      const perms = w.permissions ?? [];
      const choices = perms.length
        ? [["Approve, with these permissions for this task", { do: "approve_plan", yes: true, permissions: true }, "places"], ["Approve the steps only", { do: "approve_plan", yes: true, permissions: false }, "steps"]]
        : [["Approve the plan", { do: "approve_plan", yes: true, permissions: false }, "yes"]];
      choices.push(["No", { do: "approve_plan", yes: false, permissions: false }, "no"]);
      return el("div", { class: "card", "data-step": "plan" },
        kicker("list", "The plan"),
        el("h3", {}, "The model proposes a plan"),
        el("ol", {}, w.steps.map((s) => el("li", {}, s))),
        perms.length ? el("p", { class: "why" }, "Its places, as permissions for this task: " + perms.map((g) => `${g.extension} at ${g.place} (${g.effects.join(", ")})`).join("; ") + ". Buying, sending, deleting, overwriting, signing and secrets are never covered.") : null,
        buttons(choices));
    }
    case "approve": {
      const every = !w.offers.includes("task") && !w.offers.includes("always");
      return el("div", { class: "card" + (every ? " every-time" : ""), "data-step": "approve" },
        kicker("shield", "Needs your OK"),
        el("h3", {}, w.title, every ? el("span", { class: "badge" }, "asks every time") : null),
        el("p", { class: "why" }, `${w.why} At ${w.place}. Effects: ${w.effects.join(", ")}.`),
        facts(w.facts),
        buttons(w.offers.map((o) => [NAMES[o] ?? o, { do: "decide", id: w.id, answer: o }, o])));
    }
    case "run": // a host tool the app's policy asks about
      return el("div", { class: "card", "data-step": "host" },
        kicker("shield", "Needs your OK"),
        el("h3", {}, w.summary || w.tool),
        el("p", { class: "why" }, "Your app's policy asks before this kind of tool runs."),
        buttons(w.offers.map((o) => [NAMES[o] ?? o, { do: "decide", id: w.id, answer: o }, o])));
    case "hand_over":
      return el("div", { class: "card hand-over", "data-step": "hand_over" },
        kicker("hand", "Yours to do"),
        el("h3", {}, w.title),
        el("p", { class: "why" }, `Only you may fill in ${(w.fields ?? []).join(", ") || "this"}, at ${w.place}. In a real app you would type it into the page yourself; the agent never sees it. Nothing is typed here.`),
        buttons([["I did it myself", { do: "handed", id: w.id, ended: "done" }, "done"], ["Not done", { do: "handed", id: w.id, ended: "not_done" }, "not_done"]]));
    default:
      // A step this page does not know: the careful answer, never a yes.
      return el("div", { class: "card", "data-step": "unknown" }, el("h3", {}, `A step this page does not know: ${w.step}`), buttons([["Leave it", { do: "unsupported" }, "no"]]));
  }
}

// =====================================================================================
// Scenarios: the same steps the command line prints, as a timeline.
// =====================================================================================

let lastOut = null; // the last message the agent sent, to name what an answer was for

function say(label, text, kind = "") {
  $("timeline").append(el("li", { class: kind }, el("span", { class: "label" }, label), el("span", { class: "text" }, text)));
}

function story(entry) {
  if (entry.dir === "note") return say("note", entry.text, "note");
  const m = entry.msg;
  if (entry.dir === "out") {
    if (m.step === "done") say("done", `${m.summary} (${m.stop}, ${m.calls} calls)`);
    lastOut = m;
    return;
  }
  // An answer: what the host (or the person) said to the last message.
  switch (m.do) {
    case "begin": return say("task", m.task);
    case "reply": return say("model", cut(m.text));
    case "facts": return say("inspect", `${lastOut?.tool ?? ""} ${cut(JSON.stringify(lastOut?.args ?? {}), 60)} -> ${m.error ? "error: " + m.error : cut(JSON.stringify(m.facts), 90)}`);
    case "result": {
      const judged = lastOut?.judged;
      const how = judged == null ? "a host tool" : judged.level === "free" ? "free" : "allowed";
      return say("run", `${lastOut?.tool ?? ""} (${how}) -> ${cut(m.text, 90)}`, m.ok === false ? "refused" : "");
    }
    case "settle": return say("check", `${lastOut?.tool ?? ""} may have happened before the restart: not run again; the host says it does not know`);
    case "approve_plan": return say("plan", m.yes ? (m.permissions ? "approved, with its permissions for this task" : "approved: the steps only") : "not approved", m.yes ? "yes" : "refused");
    case "decide": {
      const what = lastOut?.title ?? lastOut?.summary ?? "the call";
      if (m.answer === "no") {
        const sends = (lastOut?.effects ?? []).includes("send");
        return say("refused", sends ? `${what}: refused, nothing was sent to ${lastOut?.place}` : `${what}: refused, it was not done`, "refused");
      }
      return say("approve", `${what}: ${m.answer === "once" ? "yes, once" : m.answer === "task" ? "yes, for this task" : "yes, always"}`, "yes");
    }
    case "handed": return say("hand_over", m.ended === "done" ? "you filled it in yourself; the agent never saw it" : "not done", m.ended === "done" ? "yes" : "refused");
    case "install": return say("install", m.yes ? "installed" : "not installed: nothing from the plugin reaches the model", m.yes ? "yes" : "refused");
    default: return say(m.do, "");
  }
}

function showScenario(view) {
  showModel(view.model);
  if (!view.log) { $("error").textContent = view.error ?? "No answer."; setState("error"); return; }
  for (const e of view.log) { wire(e); story(e); }
  $("error").textContent = view.error ? `Not taken: ${view.error}` : "";
  grants(view.grants);
  $("card").replaceChildren();
  if (view.waiting) $("card").append(buildCard(view.waiting, answerScenario));
  if (view.done) $("result").textContent = view.result ?? "";
  setState(view.done ? "done" : view.waiting ? "waiting" : "running");
}

let running = null; // the open scenario: start(), answer(json), revoke(json)

async function answerScenario(answer) {
  for (const b of document.querySelectorAll("#card .actions button")) b.disabled = true;
  $("card").replaceChildren(el("p", { class: "why" }, "Working..."));
  setState("running");
  showScenario(await running.answer(JSON.stringify(answer)));
}

async function openScenario(s) {
  running?.free?.();
  if (chat.open) await endChat();
  for (const b of $("menu").children) b.setAttribute("aria-pressed", String(b.dataset.number === String(s.number)));
  for (const id of ["timeline", "wire", "card", "grants"]) $(id).replaceChildren();
  $("result").textContent = "";
  $("error").textContent = "";
  $("intro").textContent = `${s.number}. ${s.name}: ${s.shows}.`;
  lastOut = null;
  setState("running");
  running = await backend.open(s.number);
  session = { revoke: async (g) => showScenario(await running.revoke(g)) };
  showScenario(await running.start());
}

// =====================================================================================
// Chat: your own tasks, in a world you pick, with a real model.
// =====================================================================================

const chat = {
  info: null,       // {ready, worlds} from the server, or null offline
  world: null,      // the picked world
  open: false,      // a conversation is under way: the next message is a `say`
  busy: false,      // the agent has the message: at work, or waiting on the person's answer to a card
  inflight: false,  // a call to the server is under way
  stopping: false,  // the person pressed Stop: it is sent once the call under way comes back
  last: "",         // the person's last message, for Retry
  model: null,      // {name, spent, cap}: the last the server said
  turns: [],        // the conversation as it went, for Export: {said, wire, final, result, cost}
  turn: null,       // the agent's message being drawn: {root, steps, slot}
  row: null,        // the tool call being drawn
  out: null,        // the last message the agent sent
  plan: null,       // the last plan proposed, to show once it is answered
};

const TOOL_NAMES = {
  browser_open: "Open", browser_read: "Read the page", browser_click: "Click", browser_type: "Type into", browser_back: "Back",
  files_list: "List", files_read: "Read", files_search: "Search", files_write: "Write", files_edit: "Edit", files_folder: "Make a folder", files_move: "Move", files_delete: "Delete", files_undo: "Undo",
  terminal_run: "Run",
};

function toolIcon(tool) {
  if (tool.startsWith("browser_")) return "globe";
  if (tool.startsWith("files_")) return "file";
  if (tool.startsWith("terminal_")) return "terminal";
  if (tool.includes("__")) return "plug";
  return "tool";
}

function toolTitle(tool) {
  if (TOOL_NAMES[tool]) return TOOL_NAMES[tool];
  const [plugin, name] = tool.split("__");
  return name ? `${plugin}: ${name.replace(/_/g, " ")}` : tool.replace(/_/g, " ");
}

function argText(args, facts) {
  if (!args || typeof args !== "object") return "";
  const label = facts?.label ? `"${facts.label}"` : null;
  if (args.url) return args.url;
  if (args.command) return args.command;
  if (args.from && args.to) return `${args.from} -> ${args.to}`;
  if (args.path) return args.path;
  if (args.ref) return [label ?? args.ref, args.text != null ? `"${cut(args.text, 40)}"` : null].filter(Boolean).join(" with ");
  const s = JSON.stringify(args);
  return s === "{}" ? "" : cut(s, 80);
}

function scrollDown() {
  const t = $("thread");
  requestAnimationFrame(() => (t.scrollTop = t.scrollHeight));
}

function thinking(label = "") {
  return el("div", { class: "thinking", role: "status", "aria-label": label || "Working" },
    el("span", { class: "dots" }, el("i"), el("i"), el("i")), label ? el("span", { class: "doing" }, label) : null);
}

// What the agent does next, while it works: shown beside the dots.
function doing(working) {
  if (chat.stopping) return "Stopping after this step...";
  if (working?.next === "tool") return `${toolTitle(working.tool)} ${argText(working.args)}`.trim() + "...";
  // A streaming model call: how much it has written (a plan or a call, before it is whole).
  const n = working?.so_far?.length ?? 0;
  if (n) return `Writing... ${n} characters so far`;
  return "Thinking...";
}

// The answer, as the model writes it: shown until the whole reply is in.
function streaming(working) {
  if (!working?.answer || chat.stopping) return null;
  return el("div", { class: "final streaming", "aria-live": "polite" }, working.answer);
}

function userMessage(text) {
  $("messages").append(el("div", { class: "msg user" }, el("div", { class: "bubble" }, text)));
}

function agentMessage() {
  const steps = el("div", { class: "steps" });
  const slot = el("div", { class: "slot" }, thinking());
  const body = el("div", { class: "agent-body" }, el("div", { class: "who" }, "Agent"), steps, slot);
  const root = el("div", { class: "msg agent" }, el("div", { class: "avatar" }, icon("logo")), body);
  $("messages").append(root);
  chat.turn = { root, body, steps, slot };
  chat.row = null;
}

// One line in the agent's message: a tool call, a decision, a note. Opens to show the details.
function stepRow(iconName, title, arg, pill = null, kind = "") {
  const what = el("span", { class: "what" }, el("b", {}, title), arg ? el("code", {}, arg) : null);
  const pillEl = el("span", { class: "pill" + (pill?.[1] ? " " + pill[1] : "") }, pill?.[0] ?? "");
  if (!pill) pillEl.hidden = true;
  const detail = el("div", { class: "detail" });
  const row = el("details", { class: `step ${kind}` },
    el("summary", {}, el("span", { class: "ico" }, icon(iconName)), what, pillEl, el("span", { class: "chev" }, icon("chev"))),
    detail);
  chat.turn.steps.append(row);
  const api = {
    row, what, detail,
    pill(text, tone = "") { pillEl.hidden = !text; pillEl.textContent = text ?? ""; pillEl.className = "pill" + (tone ? " " + tone : ""); },
    title(text, argument) { what.replaceChildren(el("b", {}, text), argument ? el("code", {}, argument) : null); },
    add(node) { if (node) detail.append(node); row.classList.remove("plain"); },
  };
  row.classList.add("plain");
  row.addEventListener("click", (e) => { if (row.classList.contains("plain")) e.preventDefault(); });
  return api;
}

function chatStory(entry) {
  if (entry.dir === "note") {
    stepRow("info", entry.text, "", null, "note");
    return;
  }
  const m = entry.msg;
  if (entry.dir === "out") {
    chat.out = m;
    const row = chat.row;
    switch (m.step) {
      case "inspect": row?.pill("checking", "live"); break;
      case "approve": case "hand_over": row?.pill("needs you", "warn"); break;
      case "run":
        if (m.judged == null && m.ask !== false) row?.pill("needs you", "warn");
        else row?.pill("running", "live");
        break;
      case "plan": chat.plan = m.steps; break;
      case "check": stepRow("info", `${toolTitle(m.tool)}: it may have happened before the restart`, "", ["not run again", "warn"]); break;
      case "done": finishTurn(m); break;
    }
    return;
  }
  switch (m.do) {
    case "begin": case "say": return;
    case "reply": {
      let r = null;
      try { r = JSON.parse(m.text); } catch { /* not JSON: the agent tells the model */ }
      if (r && typeof r.tool === "string") {
        chat.row = stepRow(toolIcon(r.tool), toolTitle(r.tool), argText(r.args));
        chat.row.args = r.args;
        chat.row.tool = r.tool;
        chat.row.argsPre = el("pre", {}, JSON.stringify(r.args ?? {}, null, 1));
        chat.row.add(chat.row.argsPre);
      } else if (r && Array.isArray(r.plan)) {
        // The plan card follows; its row is drawn once it is answered.
      } else if (r && "final" in r) {
        // The done message follows.
      } else {
        const row = stepRow("info", "The model's reply was not one the agent takes", "", ["sent back", "warn"]);
        row.add(el("pre", {}, cut(m.text, 600)));
      }
      return;
    }
    case "facts": {
      const row = chat.row;
      if (!row) return;
      if (m.error) { row.add(el("p", { class: "oops" }, m.error)); return; }
      const f = m.facts ?? {};
      // A secret field: what the model would type is not shown again; the person fills it in.
      if (f.kind === "secret") {
        row.title(toolTitle(row.tool), `"${f.label ?? "a secret field"}" (a secret: yours to fill in)`);
        row.argsPre.textContent = JSON.stringify({ ...row.args, text: "(not shown: a secret field)" }, null, 1);
      }
      else if (f.label) row.title(toolTitle(row.tool), argText(row.args, f));
      const list = Object.entries(f).filter(([, v]) => v != null && typeof v !== "object").map(([k, v]) => ({ name: k, value: String(v) }));
      row.add(facts(list));
      return;
    }
    case "result": {
      const row = chat.row;
      if (!row) return;
      const judged = chat.out?.judged;
      const stopped = m.ok === false && /^not run: the person pressed Stop/.test(m.text ?? "");
      const how = stopped ? ["not run", "warn"] : m.ok === false ? ["failed", "bad"] : judged == null ? ["ran", "good"] : judged.level === "free" ? ["free", ""] : ["allowed", "good"];
      row.ended = true;
      row.pill(...(m.ok !== false && row.decision ? row.decision : how));
      if (m.text) row.add(el("pre", {}, m.text));
      if (m.ok === false && !stopped) row.row.classList.add("refused");
      return;
    }
    case "decide": {
      const row = chat.row;
      const title = chat.out?.title ?? chat.out?.summary ?? "the call";
      const words = { once: "you allowed once", task: "you allowed for this task", always: "you allowed always" };
      if (m.answer === "no") {
        const sends = (chat.out?.effects ?? []).includes("send");
        if (row) { row.ended = true; row.decision = ["you refused", "bad"]; row.pill(...row.decision); row.row.classList.add("refused"); }
        stepRow("cross", sends ? `Refused: nothing was sent to ${chat.out?.place}` : "Refused: it was not done", "", null, "refused");
      } else if (row) {
        row.decision = [words[m.answer] ?? "allowed", "good"];
        row.pill(...row.decision);
        row.add(el("p", {}, `${title}: ${words[m.answer] ?? "allowed"}.`));
      }
      return;
    }
    case "approve_plan": {
      const row = stepRow("list", m.yes ? "Plan approved" : "Plan not approved", m.yes && m.permissions ? "with its permissions for this task" : m.yes ? "the steps only" : "", m.yes ? [plural(chat.plan?.length ?? 0, "step"), "good"] : ["no", "bad"]);
      if (chat.plan?.length) row.add(el("ol", {}, chat.plan.map((s) => el("li", {}, s))));
      return;
    }
    case "handed":
      stepRow("hand", m.ended === "done" ? "You filled it in yourself" : "Not done", m.ended === "done" ? "the agent never saw it" : "", m.ended === "done" ? ["yours", "good"] : ["skipped", "bad"]);
      if (chat.row) chat.row.ended = true;
      chat.row?.pill(m.ended === "done" ? "handed to you" : "not done", m.ended === "done" ? "good" : "bad");
      return;
    case "install":
      stepRow("plug", m.yes ? "Plugin installed" : "Plugin not installed", m.yes ? "" : "nothing from it reaches the model", m.yes ? ["yes", "good"] : ["no", "bad"]);
      return;
    case "settle": return;
    case "stop":
      // A call that was waiting, for a yes or for its turn, never ran.
      if (chat.row && !chat.row.ended) chat.row.pill("not run", "warn");
      stepRow("stop", "You stopped it here", "nothing more was done for this message", null, "note"); return;
    case "fail": {
      // The model call failed: the reason in full, with what to do (a cap, a key, an empty reply).
      const empty = /reply was empty/.test(m.why ?? "");
      const row = stepRow("info", empty ? "The model answered with nothing" : "The model call failed", empty ? "it used all its output tokens" : cut(m.why, 80), ["stopped", "bad"]);
      row.add(el("p", {}, m.why ?? ""));
      if (empty) row.row.open = true;
      return;
    }
  }
}

function finishTurn(done) {
  const t = chat.turn;
  t.slot.replaceChildren();
  const byYou = done.stop === "stopped";
  const text = done.summary || (byYou ? "Stopped. Send a message to go on, or try this one again." : done.failed ? "The task stopped." : "Done.");
  t.body.append(el("div", { class: "final" + (done.failed && !byYou ? " failed" : "") + (byYou ? " stopped" : "") }, text));
  t.meta = el("div", { class: "meta" },
    el("span", { class: "chip" }, icon("tool"), plural(done.calls, "call")),
    byYou ? el("span", { class: "chip" }, icon("stop"), "you stopped it")
      : done.stop && done.stop !== "done" ? el("span", { class: "chip" }, icon("info"), `stopped: ${done.stop}`) : null);
  t.body.append(t.meta);
}

function showChat(view) {
  showModel(view.model);
  const t = chat.turn;
  if (!view.log) {
    t.slot.replaceChildren(el("p", { class: "oops", role: "alert" }, view.error ?? "No answer."));
    setState("error");
    chat.busy = false;
    chat.stopping = false;
    composer();
    return;
  }
  for (const e of view.log) { wire(e); chatStory(e); t.record?.wire.push(e); }
  grants(view.grants);
  t.slot.replaceChildren();
  if (view.error) t.slot.append(el("p", { class: "oops", role: "alert" }, `Not taken: ${view.error}`));
  chat.busy = !view.done;
  // Stop was pressed while a call was under way: it goes now, before the next step.
  if (chat.stopping && !view.done) return stopNow();
  chat.stopping = false;
  if (view.waiting) {
    t.slot.append(buildCard(view.waiting, answerChat));
  } else if (view.working) {
    const words = streaming(view.working);
    t.slot.append(words ?? thinking(doing(view.working)));
  }
  if (view.done) {
    if (!t.meta) finishTurn({ summary: "", calls: 0, stop: "", failed: false });
    // What this message cost: the model calls made for it, by --price.
    const cost = chat.model && t.spentFrom != null ? chat.model.spent - t.spentFrom : null;
    if (cost != null) t.meta.append(el("span", { class: "chip", title: `Spent on this message, by --price. In all: ${chat.model.spent.toFixed(4)} of the cap ${chat.model.cap}.` }, icon("coin"), `${cost > 0 && cost < 0.0001 ? "under 0.0001" : cost.toFixed(4)} spent`));
    if (view.result) t.meta.append(el("span", { class: "chip world-result" }, icon("check"), view.result));
    t.meta.append(retryButton());
    if (t.record) Object.assign(t.record, { final: t.body.querySelector(".final")?.textContent ?? "", result: view.result ?? null, cost });
    chat.open = true;
  }
  setState(view.done ? "done" : view.waiting ? "waiting" : "running");
  composer();
  scrollDown();
  // At work: the next step, one model call or one call carried out at a time.
  if (view.working && !view.done) request(chat.backend.go());
}

// One call to the server at a time; what comes back is drawn.
async function request(promise) {
  chat.inflight = true;
  composer();
  const view = await promise;
  chat.inflight = false;
  showChat(view);
}

// Stop: at once if nothing is under way (a card waits), else as soon as the call comes back.
function stop() {
  if (!chat.busy || chat.stopping) return;
  chat.stopping = true;
  if (chat.inflight) {
    const label = chat.turn?.slot.querySelector(".doing");
    if (label) label.textContent = doing(null);
    composer();
    return;
  }
  stopNow();
}

function stopNow() {
  chat.stopping = false;
  for (const b of chat.turn.slot.querySelectorAll("button")) b.disabled = true;
  chat.turn.slot.replaceChildren(thinking("Stopping..."));
  request(chat.backend.stop());
}

// Export: the conversation as JSON, every message on the wire with it. It holds what the page
// shows (the model's replies, the facts, the world's results); the key is never in the page.
function exportChat() {
  const stamp = new Date().toISOString().replace(/[-:]/g, "").slice(0, 13);
  const data = {
    exported_by: "microagent-try",
    at: new Date().toISOString(),
    world: chat.world?.id ?? null,
    model: chat.model ? { name: chat.model.name, spent: chat.model.spent, cap: chat.model.cap } : null,
    messages: chat.turns,
  };
  const url = URL.createObjectURL(new Blob([JSON.stringify(data, null, 2) + "\n"], { type: "application/json" }));
  const a = el("a", { href: url, download: `microagent-chat-${data.world ?? "chat"}-${stamp}.json` });
  document.body.append(a);
  a.click();
  a.remove();
  setTimeout(() => URL.revokeObjectURL(url), 1000);
}

// Retry: the same words again, to the same agent and world (what the last try did stays done).
function retryButton() {
  for (const b of document.querySelectorAll("#messages .retry")) b.remove();
  return el("button", {
    class: "chip retry", type: "button",
    title: "Send the same message again, to the same agent. The world keeps what the last try did.",
    onclick: () => sendMessage(chat.last),
  }, icon("retry"), "Retry");
}

async function answerChat(answer) {
  for (const b of chat.turn.slot.querySelectorAll("button")) b.disabled = true;
  chat.turn.slot.replaceChildren(thinking());
  setState("running");
  await request(chat.backend.answer(JSON.stringify(answer)));
}

async function sendMessage(text) {
  text = text.trim();
  if (!text || chat.busy || !chat.info?.ready) return;
  $("empty")?.remove();
  for (const b of document.querySelectorAll("#messages .retry")) b.remove();
  chat.busy = true;
  chat.last = text;
  userMessage(text);
  agentMessage();
  chat.turn.spentFrom = chat.model?.spent ?? null;
  chat.turn.record = { said: text, wire: [], final: null, result: null, cost: null };
  chat.turns.push(chat.turn.record);
  $("prompt").value = "";
  composer();
  scrollDown();
  setState("running");
  const first = !chat.open;
  chat.inflight = true;
  const view = first ? await chat.backend.chat(chat.world.id, text) : await chat.backend.say(text);
  chat.inflight = false;
  if (first && view.log) {
    session = { revoke: async (g) => showChat(await chat.backend.revoke(g)) };
    $("wire").replaceChildren();
  }
  showChat(view);
}

async function endChat() {
  if (chat.open || chat.busy) await chat.backend?.end();
  chat.open = false;
  chat.busy = false;
  chat.stopping = false;
  chat.turn = null;
  chat.turns = [];
  $("messages").replaceChildren();
  $("wire").replaceChildren();
  grants([]);
  emptyChat();
  composer();
}

function composer() {
  const ready = !!chat.info?.ready;
  const waiting = chat.busy;
  $("prompt").disabled = !ready || waiting;
  // While the agent has the message, the send button is Stop.
  const send = $("send");
  send.classList.toggle("is-stop", waiting);
  send.type = waiting ? "button" : "submit";
  send.setAttribute("aria-label", waiting ? (chat.stopping ? "Stopping" : "Stop") : "Send");
  send.title = waiting ? "Stop: the agent ends this message after the step under way" : "Send";
  send.replaceChildren(icon(waiting ? "stop" : "send"));
  send.disabled = !ready || (waiting ? chat.stopping : !$("prompt").value.trim());
  $("prompt").placeholder = !ready ? "Chat needs a model: see above" : waiting ? "Answer the card above, wait for the agent, or press Stop..." : chat.open ? "Say what to do next..." : "Give the agent a task...";
  $("world-chip").replaceChildren(...(chat.world && ready ? [icon(worldIcon(chat.world.id)), chat.world.name] : []));
  $("hint").hidden = !ready;
  $("new-chat").hidden = !ready;
  $("export").hidden = !ready || !chat.turns.length;
  $("export").disabled = waiting;
  document.querySelector(".fine-print").hidden = !ready;
  autosize();
}

function autosize() {
  const p = $("prompt");
  if (!p.offsetParent) return; // hidden: measured when the chat is shown
  p.style.height = "auto";
  p.style.height = Math.min(p.scrollHeight, 220) + "px";
}

function worldIcon(id) {
  return { shop: "globe", files: "file", terminal: "terminal", desk: "plug", folder: "folder" }[id] ?? "tool";
}

function pickWorld(w) {
  chat.world = w;
  for (const b of document.querySelectorAll(".world")) b.setAttribute("aria-pressed", String(b.dataset.world === w.id));
  const ex = $("examples");
  if (ex) ex.replaceChildren(...w.examples.map((t) => el("button", { class: "example", type: "button", onclick: () => sendMessage(t) }, t)));
  composer();
  $("prompt").focus();
}

function emptyChat() {
  const box = $("messages");
  if (!chat.info?.ready) {
    const served = !!token;
    box.replaceChildren(el("div", { class: "setup", id: "empty" },
      el("h1", {}, "Chat needs a model"),
      el("p", {}, served
        ? "This server was started without --model. Stop it, then start it again with a model: the agent runs there and the key stays in its environment."
        : "This page is offline: the scenarios run here in WebAssembly, with a scripted model. For a chat, run the playground on this computer with a model. The key stays in that process and never reaches the page."),
      el("pre", {}, '$env:MICROAGENT_TRY_KEY = "<your key>"\ncargo run -p microagent-try -- --serve --model https://<provider>/v1 --model-name <name> --cap 0.50 --price <in>,<out>'),
      el("p", { class: "fine" }, "A model on this computer works too, for example --model http://localhost:11434/v1 (any key text). Add --folder <path> to chat about a throwaway copy of a real folder. Then open the address it prints.")));
    return;
  }
  box.replaceChildren(el("div", { class: "empty", id: "empty" },
    el("div", { class: "hero" },
      el("div", { class: "logo" }, icon("logo")),
      el("h1", {}, "What should the agent do?"),
      el("p", {}, "Pick a world and give it a task. Everything it tries goes through the gate: what needs your OK shows up here as a card, and the inspector shows every message.")),
    el("div", { class: "section-label" }, "World"),
    el("div", { class: "worlds" }, chat.info.worlds.map((w) =>
      el("button", { class: "world", type: "button", "data-world": w.id, "aria-pressed": "false", onclick: () => pickWorld(w) },
        el("span", { class: "ico" }, icon(worldIcon(w.id))), el("b", {}, w.name), el("span", {}, w.about)))),
    el("div", { class: "section-label" }, "Try"),
    el("div", { class: "examples", id: "examples" })));
  pickWorld(chat.world && chat.info.worlds.some((w) => w.id === chat.world.id) ? chat.world : chat.info.worlds[0]);
}

// =====================================================================================
// Where the agent runs.
// =====================================================================================

function offline() {
  return import("./pkg/microagent_try_web.js").then(async (m) => {
    await m.default();
    return {
      list: async () => ({ scenarios: JSON.parse(m.scenario_list()), chat: null }),
      open: async (n) => {
        const p = new m.Playground(n);
        return {
          start: async () => JSON.parse(p.start()),
          answer: async (a) => JSON.parse(p.answer(a)),
          revoke: async (g) => JSON.parse(p.revoke(g)),
          free: () => p.free(),
        };
      },
      chat: null,
    };
  });
}

function served(token) {
  const call = async (name, body) => {
    try {
      const r = await fetch(`/api/${name}`, { method: "POST", headers: { "X-Try-Token": token }, body });
      if (!r.ok) return { error: `the local server said ${r.status}: open the address it printed again` };
      return await r.json();
    } catch {
      return { error: "the local server did not answer: is it still running?" };
    }
  };
  return {
    list: async () => call("list", ""),
    open: async (n) => ({
      start: () => call("new", JSON.stringify({ number: n })),
      answer: (a) => call("answer", a),
      revoke: (g) => call("revoke", g),
    }),
    chat: {
      chat: (world, text) => call("chat", JSON.stringify({ world, text })),
      say: (text) => call("say", JSON.stringify({ text })),
      go: () => call("go", ""),
      stop: () => call("stop", ""),
      answer: (a) => call("answer", a),
      revoke: (g) => call("revoke", g),
      end: () => call("end", ""),
    },
  };
}

function setMode(mode) {
  document.body.dataset.mode = mode;
  for (const b of document.querySelectorAll(".tabs button")) b.setAttribute("aria-selected", String(b.dataset.mode === mode));
  if (mode === "chat") { autosize(); $("prompt").focus(); }
}

// The token from the address, kept for this tab only and taken out of the address bar.
const given = new URLSearchParams(location.hash.slice(1)).get("token");
if (given) {
  sessionStorage.setItem("try-token", given);
  history.replaceState(null, "", location.pathname);
}
const token = sessionStorage.getItem("try-token");
const backend = token ? served(token) : await offline();
chat.backend = backend.chat;
$("model").textContent = token ? "Served from this computer by microagent-try --serve: the agent runs there, not in this page, and any model key stays there." : "Offline: a scripted model and a fake world, in WebAssembly. Nothing leaves the page.";
$("model").title = $("model").textContent;

const listed = await backend.list();
chat.info = listed.chat ?? null;
showModel(listed.model);
for (const s of listed.scenarios ?? []) {
  $("menu").append(el("button", { "data-number": String(s.number), title: s.shows, onclick: () => openScenario(s) }, `${s.number}. ${s.name}`));
}

for (const b of document.querySelectorAll(".tabs button")) b.addEventListener("click", () => setMode(b.dataset.mode));
$("new-chat").addEventListener("click", () => endChat());
$("export").addEventListener("click", () => exportChat());
if (matchMedia("(max-width: 1000px)").matches) $("inspector-toggle").setAttribute("aria-pressed", "false");
$("inspector-toggle").addEventListener("click", () => {
  const narrow = matchMedia("(max-width: 1000px)").matches;
  const cls = narrow ? "show-inspector" : "no-inspector";
  document.body.classList.toggle(cls);
  const shown = narrow ? document.body.classList.contains(cls) : !document.body.classList.contains(cls);
  $("inspector-toggle").setAttribute("aria-pressed", String(shown));
});
$("prompt").addEventListener("input", () => composer());
$("prompt").addEventListener("keydown", (e) => {
  if (e.key === "Enter" && !e.shiftKey && !e.isComposing) { e.preventDefault(); sendMessage($("prompt").value); }
});
$("composer").addEventListener("submit", (e) => { e.preventDefault(); sendMessage($("prompt").value); });
$("send").addEventListener("click", (e) => { if (chat.busy) { e.preventDefault(); stop(); } });
document.addEventListener("keydown", (e) => { if (e.key === "Escape" && chat.busy && document.body.dataset.mode === "chat") stop(); });

emptyChat();
composer();
// A chat to start with when there is a model to chat with; the scenarios otherwise.
setMode(chat.info?.ready ? "chat" : "scenarios");
setState("ready");
