// The page's one script. It plays the person: it shows what the agent asks, sends the person's
// answer back as JSON, and draws the wire.
//
// Two ways to run, the same JSON either way:
// - Offline (the default, and on a static host): the scripted model, the fake world and the agent
//   run in WebAssembly, built from the same scenarios as `cargo run -p microagent-try`. Nothing
//   leaves the page.
// - Served by `microagent-try --serve`: the agent and a real model run in that process on this
//   computer. The address it prints carries a token after `#`; the page keeps it for this tab
//   and sends it with each call. The model's key never comes near the page.

const $ = (id) => document.getElementById(id);
let pg = null;          // the running scenario: start(), answer(json), revoke(json), each a view
let lastOut = null;     // the last message the agent sent, to name what an answer was for

function el(tag, attrs = {}, ...children) {
  const e = document.createElement(tag);
  for (const [k, v] of Object.entries(attrs)) {
    if (k === "class") e.className = v;
    else if (k.startsWith("data-")) e.setAttribute(k, v);
    else if (k === "onclick") e.addEventListener("click", v);
    else e[k] = v;
  }
  for (const c of children) if (c != null) e.append(c.nodeType ? c : document.createTextNode(String(c)));
  return e;
}

function cut(text, most = 140) {
  const t = String(text ?? "").replace(/\n/g, " | ");
  return t.length > most ? t.slice(0, most) + "..." : t;
}

function say(label, text, kind = "") {
  $("timeline").append(el("li", { class: kind }, el("span", { class: "label" }, label), el("span", { class: "text" }, text)));
}

// ---- the wire panel: every message, as JSON. The model's long texts are cut, and say so.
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

// ---- the timeline: the same steps the command line prints.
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

// ---- the cards: what waits for the person. Only the offered answers become buttons.
const NAMES = { once: "Yes, once", task: "Yes, for this task", always: "Yes, always", no: "No" };

function facts(list) {
  if (!list?.length) return null;
  const dl = el("dl");
  for (const f of list) dl.append(el("dt", {}, f.name), el("dd", {}, f.value));
  return dl;
}

function buttons(choices) {
  const box = el("div", { class: "actions" });
  for (const [label, answer, value] of choices) {
    box.append(el("button", { "data-answer": value, onclick: () => send(answer) }, label));
  }
  return box;
}

function card(w) {
  const box = $("card");
  box.replaceChildren();
  if (!w) return;
  let c;
  switch (w.step) {
    case "install":
      c = el("div", { class: "card every-time", "data-step": "install" },
        el("h3", {}, "Install this plugin?"),
        el("ul", {}, ...w.lines.map((l) => el("li", {}, l)), ...w.warnings.map((l) => el("li", { class: "warning" }, l))),
        buttons([["Install", { do: "install", yes: true }, "yes"], ["Don't install", { do: "install", yes: false }, "no"]]));
      break;
    case "plan": {
      const perms = w.permissions ?? [];
      const choices = perms.length
        ? [["Approve, with these permissions for this task", { do: "approve_plan", yes: true, permissions: true }, "places"], ["Approve the steps only", { do: "approve_plan", yes: true, permissions: false }, "steps"]]
        : [["Approve the plan", { do: "approve_plan", yes: true, permissions: false }, "yes"]];
      choices.push(["No", { do: "approve_plan", yes: false, permissions: false }, "no"]);
      c = el("div", { class: "card", "data-step": "plan" },
        el("h3", {}, "The model proposes a plan"),
        el("ol", {}, ...w.steps.map((s) => el("li", {}, s))),
        perms.length ? el("p", { class: "why" }, "Its places, as permissions for this task: " + perms.map((g) => `${g.extension} at ${g.place} (${g.effects.join(", ")})`).join("; ") + ". Buying, sending, deleting, overwriting, signing and secrets are never covered.") : null,
        buttons(choices));
      break;
    }
    case "approve": {
      const every = !w.offers.includes("task") && !w.offers.includes("always");
      c = el("div", { class: "card" + (every ? " every-time" : ""), "data-step": "approve" },
        el("h3", {}, w.title, every ? el("span", { class: "badge" }, "asks every time") : null),
        el("p", { class: "why" }, `${w.why} At ${w.place}. Effects: ${w.effects.join(", ")}.`),
        facts(w.facts),
        buttons(w.offers.map((o) => [NAMES[o] ?? o, { do: "decide", id: w.id, answer: o }, o])));
      break;
    }
    case "run": // a host tool the app's policy asks about
      c = el("div", { class: "card", "data-step": "host" },
        el("h3", {}, w.summary || w.tool),
        el("p", { class: "why" }, "Your app's policy asks before this kind of tool runs."),
        buttons(w.offers.map((o) => [NAMES[o] ?? o, { do: "decide", id: w.id, answer: o }, o])));
      break;
    case "hand_over":
      c = el("div", { class: "card hand-over", "data-step": "hand_over" },
        el("h3", {}, w.title),
        el("p", { class: "why" }, `Only you may fill in ${(w.fields ?? []).join(", ") || "this"}, at ${w.place}. In a real app you would type it into the page yourself; the agent never sees it. Nothing is typed here.`),
        buttons([["I did it myself", { do: "handed", id: w.id, ended: "done" }, "done"], ["Not done", { do: "handed", id: w.id, ended: "not_done" }, "not_done"]]));
      break;
    default:
      // A step this page does not know: the careful answer, never a yes.
      c = el("div", { class: "card", "data-step": "unknown" }, el("h3", {}, `A step this page does not know: ${w.step}`), buttons([["Leave it", { do: "unsupported" }, "no"]]));
  }
  box.append(c);
}

function grants(list) {
  const box = $("grants");
  box.replaceChildren();
  for (const g of list) {
    box.append(el("div", { class: "grant" },
      el("code", {}, JSON.stringify(g)),
      el("button", { "data-revoke": "1", onclick: async () => show(await pg.revoke(JSON.stringify(g))) }, "Revoke")));
  }
}

function show(view) {
  if (view.model) $("model").textContent = `Real model: ${view.model.name}, ${view.model.spent.toFixed(4)} spent of the cap ${view.model.cap}.`;
  if (!view.log) { $("error").textContent = view.error ?? "No answer."; $("status").dataset.state = "error"; return; }
  for (const e of view.log) { wire(e); story(e); }
  $("error").textContent = view.error ? `Not taken: ${view.error}` : "";
  grants(view.grants);
  card(view.waiting);
  if (view.done) $("result").textContent = view.result ?? "";
  $("status").dataset.state = view.done ? "done" : view.waiting ? "waiting" : "running";
}

async function send(answer) {
  for (const b of document.querySelectorAll(".actions button")) b.disabled = true;
  $("card").replaceChildren(el("p", { class: "why" }, "Working..."));
  $("status").dataset.state = "running";
  show(await pg.answer(JSON.stringify(answer)));
}

async function open(s) {
  pg?.free?.();
  for (const b of $("menu").children) b.setAttribute("aria-pressed", String(b.dataset.number === String(s.number)));
  for (const id of ["timeline", "wire", "card"]) $(id).replaceChildren();
  $("result").textContent = "";
  $("intro").textContent = `${s.number}. ${s.name}: ${s.shows}.`;
  lastOut = null;
  $("status").dataset.state = "running";
  pg = await backend.open(s.number);
  show(await pg.start());
}

// ---- where the agent runs.
function offline() {
  return import("./pkg/microagent_try_web.js").then(async (m) => {
    await m.default();
    return {
      list: async () => JSON.parse(m.scenario_list()),
      open: async (n) => {
        const p = new m.Playground(n);
        return {
          start: async () => JSON.parse(p.start()),
          answer: async (a) => JSON.parse(p.answer(a)),
          revoke: async (g) => JSON.parse(p.revoke(g)),
          free: () => p.free(),
        };
      },
    };
  });
}

function served(token) {
  const call = async (name, body) => {
    const r = await fetch(`/api/${name}`, { method: "POST", headers: { "X-Try-Token": token }, body });
    if (!r.ok) return { error: `the local server said ${r.status}: open the address it printed again` };
    return r.json();
  };
  return {
    list: async () => (await call("list", "")).scenarios ?? [],
    open: async (n) => ({
      start: () => call("new", JSON.stringify({ number: n })),
      answer: (a) => call("answer", a),
      revoke: (g) => call("revoke", g),
    }),
  };
}

// The token from the address, kept for this tab only and taken out of the address bar.
const given = new URLSearchParams(location.hash.slice(1)).get("token");
if (given) {
  sessionStorage.setItem("try-token", given);
  history.replaceState(null, "", location.pathname);
}
const token = sessionStorage.getItem("try-token");
const backend = token ? served(token) : await offline();
$("model").textContent = token ? "Served from this computer by microagent-try --serve: the agent runs there, not in this page, and any model key stays there." : "Offline: a scripted model and a fake world, in WebAssembly. Nothing leaves the page.";
const list = await backend.list();
for (const s of list) {
  $("menu").append(el("button", { "data-number": String(s.number), title: s.shows, onclick: () => open(s) }, `${s.number}. ${s.name}`));
}
$("status").dataset.state = "ready";
