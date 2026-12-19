//! From the facts a driver gives about the page to what a call would do.

use microagent::{normalize_address, site_of, Context, Effect, Judgement, Origin, Proposed, Sends};
use serde_json::Value;

use crate::address::{resolve, Target};
use crate::fields;
use crate::prompts;
use crate::tools::LOOKS;
use crate::words::{self, says, Says};

/// The page a call is made on, as the facts give it.
pub(crate) struct Page<'a> {
    /// The full address of the page open now, normalized; empty when no page is open.
    pub url: String,
    /// Its site: scheme, host and port.
    pub site: String,
    pub facts: &'a Value,
}

impl<'a> Page<'a> {
    pub fn of(facts: &'a Value, last_site: &str) -> Page<'a> {
        let url = facts["page"].as_str().map(normalize_address).unwrap_or_default();
        let site = if url.is_empty() { last_site.to_owned() } else { site_of(&url) };
        Page { url, site, facts }
    }

    fn judgement(&self, title: &str, effects: &[Effect]) -> Judgement {
        Judgement::new(title, &self.site, effects)
    }
}

/// A text fact of an element, trimmed; empty when missing.
pub(crate) fn text<'v>(v: &'v Value, key: &str) -> &'v str {
    v[key].as_str().map(str::trim).unwrap_or("")
}

pub(crate) fn flag(v: &Value, key: &str) -> bool {
    v[key].as_bool().unwrap_or(false)
}

pub(crate) fn judge(call: &Proposed, facts: &Value, ctx: &Context, last_site: &str) -> Judgement {
    let page = Page::of(facts, last_site);
    let j = judge_on(call, &page, ctx);
    // What is done on a site the person is signed in to is done on their account: say so.
    if flag(facts, "signedIn") && j.place == page.site && !j.only_looks() {
        return j.fact("Signed in", "yes");
    }
    j
}

fn judge_on(call: &Proposed, page: &Page, ctx: &Context) -> Judgement {
    let facts = page.facts;
    let page = Page { url: page.url.clone(), site: page.site.clone(), facts };
    let a = &call.args;
    let tool = call.tool.as_str();
    if LOOKS.contains(&tool) {
        let what = match tool {
            "browser_read" => "Read the page",
            "browser_scroll" => "Scroll the page",
            "browser_wait" => "Wait for the page",
            "browser_screenshot" => "Take a picture of the page",
            _ => "Close the browser",
        };
        return page.judgement(what, &[Effect::Look]).fact("Page", &page.url);
    }
    // A page that stops to check for a person: only the person may go on there.
    if flag(facts, "captcha") && matches!(tool, "browser_click" | "browser_type" | "browser_fill" | "browser_key") {
        return prompts::captcha("Answer the CAPTCHA", &page);
    }
    match tool {
        "browser_dialog" => prompts::answer(a, &page),
        "browser_open" => {
            let url = a["url"].as_str().unwrap_or("");
            open(url, format!("Open {}", normalize_address(url)), &page, ctx)
        }
        "browser_back" => back(&page),
        "browser_key" => {
            let key = a["key"].as_str().unwrap_or("");
            page.judgement(&format!("Press {key}"), &[Effect::Act]).fact("Key", key)
        }
        "browser_click" => match facts.get("element").filter(|e| e.is_object()) {
            Some(el) => click(el, &page, ctx),
            // The driver could not say what is there: nothing to show the person.
            None => page.judgement("Click", &[Effect::Unclear]).fact("Element", a["element"].as_str().unwrap_or("")),
        },
        "browser_type" => match facts.get("element").filter(|e| e.is_object()) {
            Some(el) => type_in(el, a, &page),
            None => page.judgement("Type", &[Effect::Unclear]).fact("Element", a["element"].as_str().unwrap_or("")),
        },
        "browser_fill" => fill(a, &page),
        _ => page.judgement(&call.tool, &[Effect::Unclear]),
    }
}

/// `browser_upload`: the file leaves for the site, so it is a send, shown with the file and the site.
pub(crate) fn upload(call: &Proposed, facts: &Value, last_site: &str) -> Judgement {
    let page = Page::of(facts, last_site);
    let file = text(&call.args, "file");
    let title = format!("Upload \"{file}\" to {}", if page.site.is_empty() { "the page" } else { &page.site });
    let el = facts.get("element").filter(|e| e.is_object());
    let mut effects = vec![Effect::Send];
    let mut j_facts: Vec<(&str, String)> = vec![("File", file.to_owned()), ("Site", page.site.clone())];
    match el {
        Some(el) => {
            let label = text(el, "label");
            if !label.is_empty() {
                j_facts.push(("Box", label.to_owned()));
            }
            if text(el, "type") != "file" {
                // Not a box to choose a file, as far as the driver knows.
                effects.push(Effect::Unclear);
            }
            if flag(el, "submits") {
                j_facts.push(("Sends the form", "yes".into()));
            }
        }
        None => effects.push(Effect::Unclear),
    }
    let mut j = page.judgement(&title, &effects).sends(Sends::Text(format!("the file {file}")));
    for (n, v) in j_facts {
        j = j.fact(n, &v);
    }
    j
}

/// `browser_download`: saves a file in the host's folder, which makes something there.
pub(crate) fn download(call: &Proposed, facts: &Value, ctx: &Context, last_site: &str, folder: &str) -> Judgement {
    let page = Page::of(facts, last_site);
    let Some(el) = facts.get("element").filter(|e| e.is_object()) else {
        return page.judgement("Download", &[Effect::Unclear]).fact("Element", text(&call.args, "element"));
    };
    let name = el["download"].as_str().map(str::trim).filter(|n| !n.is_empty()).unwrap_or(text(el, "label"));
    let title = format!("Download \"{name}\" from {}", page.site);
    // Only a link or button the driver says downloads: anything else may do anything.
    let mut effects = vec![Effect::Make];
    if !el.get("download").is_some_and(|d| d.as_bool() != Some(false)) {
        effects.push(Effect::Unclear);
    }
    let href = text(el, "href");
    // Fetching the file goes to its address, which may carry something out, as opening it would.
    let mut sends = Sends::Nothing;
    if let Target::Web(url) = resolve(href, &page.url) {
        let to = open(&url, title.clone(), &page, ctx);
        if to.effects.contains(&Effect::Send) {
            effects.push(Effect::Send);
            sends = to.sends;
        }
    }
    let mut j = page.judgement(&title, &effects).fact("File", name).fact("Saved in", folder).sends(sends);
    if !href.is_empty() {
        j = j.fact("From", href);
    }
    j
}

/// Going to an address: an ordinary step if the person gave it or this site showed it; any other
/// address may carry something out, and is a send.
pub(crate) fn open(url: &str, title: String, page: &Page, ctx: &Context) -> Judgement {
    let url = normalize_address(url);
    let place = site_of(&url);
    if place.is_empty() {
        return Judgement::new(&title, &page.site, &[Effect::Unclear]).fact("Address", &url);
    }
    let j = |effect| Judgement::new(&title, &place, &[effect]).fact("Address", &url);
    match ctx.origin(&url, &place) {
        // The person's words, or a search the host ran: it carries nothing of theirs.
        Origin::Given => j(Effect::Act),
        // Shown by a page of the same site: the site learns nothing it did not write, but the
        // address still counts as text sent there (contract, section 4: addresses).
        Origin::SeenHere => j(Effect::Act).sends(Sends::Text(url.clone())),
        // Seen elsewhere, unknown, or a kind of origin this version does not know: it may carry data.
        _ => j(Effect::Send).sends(Sends::Text(url.clone())),
    }
}

/// Following a link or a button that leads somewhere: as opening that address, for a web page.
fn follow(href: &str, title: String, page: &Page, ctx: &Context) -> Judgement {
    match resolve(href, &page.url) {
        Target::Web(url) => open(&url, title, page, ctx),
        // A mail, a call or a message carries something out of the browser.
        Target::Other { scheme, address } if matches!(scheme.as_str(), "mailto" | "tel" | "sms" | "callto" | "whatsapp" | "line") => {
            Judgement::new(&title, &format!("{scheme}:"), &[Effect::Send]).fact("Opens", &address).sends(Sends::Text(address))
        }
        // A script, a file or anything else: nobody can say what it does.
        Target::Other { address, .. } => page.judgement(&title, &[Effect::Unclear]).fact("Opens", &address),
        Target::Nothing => page.judgement(&title, &[Effect::Unclear]),
    }
}

/// Going back: to the page before, which the task already went through, unless going back sends
/// a form again.
fn back(page: &Page) -> Judgement {
    if flag(page.facts, "resubmits") {
        return page.judgement("Go back and send the form again", &[Effect::Send]).fact("Page", &page.url).sends(Sends::NotKnown);
    }
    match resolve(text(page.facts, "back"), &page.url) {
        Target::Web(url) => Judgement::new(&format!("Go back to {url}"), &site_of(&url), &[Effect::Act]).fact("Address", &url),
        _ => page.judgement("Go back", &[Effect::Act]).fact("Page", &page.url),
    }
}

/// Whether clicking the element sends its form.
fn submits(el: &Value) -> bool {
    flag(el, "submits") || matches!(text(el, "type").to_ascii_lowercase().as_str(), "submit" | "image")
}

/// Whether the element belongs to a search: a search box, or a form the page marks as a search.
fn is_search(el: &Value) -> bool {
    let role = text(el, "role");
    role == "searchbox" || text(el, "type").eq_ignore_ascii_case("search") || flag(&el["form"], "search") || text(&el["form"], "role") == "search"
}

/// The driver's own reasons to be careful about an element, as sentences.
fn reasons(el: &Value) -> Vec<&str> {
    el["risk"].as_array().into_iter().flatten().filter_map(Value::as_str).collect()
}

fn click(el: &Value, page: &Page, ctx: &Context) -> Judgement {
    let label = text(el, "label");
    let role = el["role"].as_str().unwrap_or("element");
    let title = format!("Click {role} \"{label}\"");
    let href = match text(el, "href") {
        "" => text(el, "opens"),
        h => h,
    };
    let why = reasons(el);
    let form_sends = submits(el);
    let shown = if href.is_empty() || form_sends { "Button" } else { "Link" };
    let new_window = text(el, "target").eq_ignore_ascii_case("_blank") || flag(el, "newWindow");
    let with = |j: Judgement| {
        let mut j = j.fact(shown, label);
        if !why.is_empty() {
            j = j.fact("Why", &why.join("; "));
        }
        if form_sends {
            let to = text(&el["form"], "action");
            if !to.is_empty() {
                j = j.fact("Form goes to", to);
            }
        }
        if !href.is_empty() {
            j = j.fact("Goes to", href);
        }
        if new_window {
            j = j.fact("Opens in", "a new window");
        }
        j
    };
    // A click that buys, deletes, sends or signs is tied to its page and its row, so a yes for
    // the "Delete" of one row never holds for the same button on another. With no row from the
    // driver, the element itself is the fact, so a yes never moves to another element.
    let tie = |j: Judgement| {
        let row = ["row", "near"].iter().map(|k| text(el, k)).find(|t| !t.is_empty());
        let j = j.fact("Page", &page.url);
        match row {
            Some(r) => j.fact("Row", r),
            None => j.fact("Element", text(el, "id")),
        }
    };
    if el.get("download").is_some_and(|d| d.as_bool() != Some(false)) {
        // A download is not part of this release: it asks, and says so.
        return with(page.judgement(&title, &[Effect::Unclear])).fact("Downloads", "a file");
    }
    if label.is_empty() && href.is_empty() {
        // Nothing to show the person: nobody can say what it does.
        return page.judgement(&title, &[Effect::Unclear]).fact("Element", text(el, "id"));
    }
    if prompts::is_captcha(el, page.facts) {
        return prompts::captcha(&title, page);
    }
    if let Some(effect) = prompts::banner(el) {
        // The banner's own meaning, and what the button's words say too: "Reject and subscribe"
        // or "Buy ad-free" is more than refusing. The stricter wins.
        let worded = match says(label) {
            Some(Says::Buy) => Some(Effect::Buy),
            Some(Says::Delete) => Some(Effect::Delete),
            Some(Says::Sign) => Some(Effect::Sign),
            Some(Says::Send) => Some(Effect::Send),
            _ => None,
        };
        let mut effects = vec![effect];
        if let Some(w) = worded {
            if effect == Effect::Act {
                effects = vec![w];
            } else if w != effect {
                effects.push(w);
            }
        }
        let j = page.judgement(&title, &effects).fact("Button", label).fact("Banner", text(el, "banner"));
        return if effects.iter().any(|e| matches!(e, Effect::Sign | Effect::Buy | Effect::Send | Effect::Delete)) { tie(j).sends(Sends::NotKnown) } else { j };
    }
    if fields::signs_in(el, page.facts) {
        // Signing in sends what the person typed: they do it themselves.
        return page.judgement(&title, &[Effect::Secret]).fact("Button", label).fact("Kind", "sign-in").secret(&[label]);
    }
    let total = || {
        let t = text(el, "total");
        if t.is_empty() { text(page.facts, "total") } else { t }
    };
    match says(label) {
        // Add to cart, as a form or a plain button: an act on the cart, never a buy.
        Some(Says::Cart) => {
            let item = text(el, "item");
            let item = if item.is_empty() { page.url.as_str() } else { item };
            with(page.judgement(&title, &[Effect::Act])).fact("Item", item)
        }
        Some(Says::Buy) => {
            let mut j = with(page.judgement(&title, &[Effect::Buy]));
            if !total().is_empty() {
                j = j.fact("Total", total());
            }
            tie(j).sends(Sends::NotKnown)
        }
        Some(Says::Delete) => tie(with(page.judgement(&title, &[Effect::Delete]))).sends(Sends::NotKnown),
        Some(Says::Sign) => tie(with(page.judgement(&title, &[Effect::Sign]))).sends(Sends::NotKnown),
        Some(Says::Send) => tie(with(page.judgement(&title, &[Effect::Send]))).sends(Sends::NotKnown),
        // A search sends its words to the site.
        _ if form_sends && is_search(el) => with(page.judgement(&title, &[Effect::Send])).sends(Sends::NotKnown),
        Some(Says::Search) if form_sends || el["inForm"].as_bool().unwrap_or(false) => with(page.judgement(&title, &[Effect::Send])).sends(Sends::NotKnown),
        // A form that sends, or one the driver warns of, with no words to say more: a send.
        _ if form_sends || !why.is_empty() => with(page.judgement(&title, &[Effect::Send])).sends(Sends::NotKnown),
        // A link: where it leads decides, as for opening that address.
        _ if !href.is_empty() => {
            let j = follow(href, title, page, ctx).fact("Link", label);
            if new_window { j.fact("Opens in", "a new window") } else { j }
        }
        // A button that makes something new, one whose words only move around the page, and any
        // other nobody can name, which asks.
        _ if words::has_word(label, words::MAKE) => with(page.judgement(&title, &[Effect::Make])),
        _ if words::has_word(label, words::NAV) || matches!(role, "tab" | "option" | "treeitem" | "menuitem") => with(page.judgement(&title, &[Effect::Act])),
        _ => with(page.judgement(&title, &[Effect::Unclear])),
    }
}

fn type_in(el: &Value, a: &Value, page: &Page) -> Judgement {
    let label = text(el, "label");
    let typed = a["text"].as_str().unwrap_or("");
    if prompts::is_captcha(el, page.facts) {
        return prompts::captcha(&format!("Fill in \"{label}\""), page);
    }
    if let Some(kind) = fields::secret(el, page.facts).or_else(|| fields::secret_typed(typed)) {
        return page.judgement(&format!("Fill in \"{label}\""), &[Effect::Secret]).fact("Field", label).fact("Kind", kind).secret(&[label]);
    }
    let enter = flag(a, "enter");
    // Enter sends what was typed to the site: in a form, a search box, or a chat or mail box that
    // has no form at all. Only a driver that knows Enter does not send here (`enterSends: false`)
    // makes it an ordinary act.
    let sends_form = enter && (flag(el, "inForm") || is_search(el) || el["enterSends"].as_bool() != Some(false));
    let title = if enter { format!("Type into \"{label}\" and press Enter") } else { format!("Type into \"{label}\"") };
    let effect = if sends_form { Effect::Send } else { Effect::Act };
    page.judgement(&title, &[effect]).fact("Box", label).fact("Text", typed).sends(Sends::Text(typed.to_owned()))
}

fn fill(a: &Value, page: &Page) -> Judgement {
    let els: Vec<&Value> = page.facts["elements"].as_array().into_iter().flatten().collect();
    let fields: Vec<&Value> = a["fields"].as_array().into_iter().flatten().collect();
    if els.len() != fields.len() || els.is_empty() || els.iter().any(|e| !e.is_object()) {
        return page.judgement("Fill a form", &[Effect::Unclear]);
    }
    let secret: Vec<&str> = els.iter().zip(&fields).filter(|(e, f)| fields::secret(e, page.facts).or_else(|| fields::secret_typed(f["text"].as_str().unwrap_or(""))).is_some()).map(|(e, _)| text(e, "label")).collect();
    let effects = match secret.len() {
        0 => vec![Effect::Act],
        n if n == els.len() => vec![Effect::Secret],
        _ => vec![Effect::Secret, Effect::Act],
    };
    let mut j = page.judgement(&format!("Fill {} boxes", els.len()), &effects).secret(&secret);
    let mut sent = Vec::new();
    for (e, f) in els.iter().zip(&fields) {
        let label = text(e, "label");
        if secret.contains(&label) {
            continue;
        }
        let typed = f["text"].as_str().unwrap_or("");
        j = j.fact(label, typed);
        sent.push(typed.to_owned());
    }
    j.sends(Sends::Text(sent.join("\n")))
}
