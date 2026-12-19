//! The safety rules: what a call would do, where, and what that means for the person. Plain data
//! and plain functions, with no state and no I/O, so every rule can be tested on its own.

use serde_json::Value;

use crate::tool::{Policy, Risk};

/// What a call would do. An extension says this for each of its calls; the kernel turns it into a
/// [`Level`]. An effect this version does not know (from a manifest, say) counts as [`Effect::Unclear`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Effect {
    /// Reads, scrolls, goes back, lists a folder: changes nothing.
    Look,
    /// An ordinary step in a place: a link, a tab, a search that only fetches a page.
    Act,
    /// Makes something new.
    Make,
    /// Changes something that exists.
    Change,
    /// Sends something out: a message, a form, an address that can carry data.
    Send,
    /// Buys something, or moves money.
    Buy,
    Delete,
    Overwrite,
    /// Signs or accepts something on the person's behalf.
    Sign,
    /// Types into a password, code, card or bank field. Only the person may do that.
    Secret,
    /// Nobody can say what it does.
    Unclear,
}

impl Effect {
    /// The effect's name in JSON and manifests: `look`, `act`, `buy`, ...
    pub fn name(self) -> &'static str {
        match self {
            Effect::Look => "look",
            Effect::Act => "act",
            Effect::Make => "make",
            Effect::Change => "change",
            Effect::Send => "send",
            Effect::Buy => "buy",
            Effect::Delete => "delete",
            Effect::Overwrite => "overwrite",
            Effect::Sign => "sign",
            Effect::Secret => "secret",
            Effect::Unclear => "unclear",
        }
    }

    /// The effect with this name. Any name this version does not know is [`Effect::Unclear`].
    pub fn from_name(name: &str) -> Effect {
        match name.trim().to_lowercase().as_str() {
            "look" => Effect::Look,
            "act" => Effect::Act,
            "make" => Effect::Make,
            "change" => Effect::Change,
            "send" => Effect::Send,
            "buy" => Effect::Buy,
            "delete" => Effect::Delete,
            "overwrite" => Effect::Overwrite,
            "sign" => Effect::Sign,
            "secret" => Effect::Secret,
            _ => Effect::Unclear,
        }
    }

    /// What a guard sees for one of the host's own tools.
    pub(crate) fn from_risk(risk: Risk) -> Effect {
        match risk {
            Risk::Read => Effect::Look,
            Risk::Create => Effect::Make,
            Risk::Write => Effect::Change,
            Risk::Outside => Effect::Send,
            Risk::Money => Effect::Buy,
            Risk::Delete => Effect::Delete,
            Risk::Sign => Effect::Sign,
        }
    }
}

/// What happens to a call, from mildest to strictest. The order is a safety rule: when several
/// rules speak, the strictest wins.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Level {
    /// Runs without asking.
    Free,
    /// Asks, unless a permission the person gave covers it.
    Ask,
    /// Asks every time. No permission covers it.
    EveryTime,
    /// Only the person may do it: the host lets them, then the agent carries on.
    HandOver,
    /// Not done. The model is told why.
    Refuse,
}

/// A level with the reason for it, in one sentence the person or the model can read. Made with
/// [`Verdict::new`] or [`Verdict::free`].
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Verdict {
    pub level: Level,
    pub why: String,
}

impl Verdict {
    pub fn new(level: Level, why: &str) -> Verdict {
        Verdict { level, why: why.to_owned() }
    }

    /// Nothing against it.
    pub fn free() -> Verdict {
        Verdict { level: Level::Free, why: String::new() }
    }

    /// The stricter of the two. On a tie the first is kept, so the first rule to speak gives the reason.
    pub fn strictest(self, other: Verdict) -> Verdict {
        if other.level > self.level {
            other
        } else {
            self
        }
    }
}

/// One thing a yes depends on, as the person is shown it: `Total` is `100.00 THB`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fact {
    pub name: String,
    pub value: String,
}

/// What a call carries out to its place. More kinds may come; the kernel treats any it does not
/// know as [`Sends::NotKnown`].
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Sends {
    Nothing,
    /// This text, exactly: what is typed, or an address.
    Text(String),
    /// It may carry something, and nobody can say what.
    NotKnown,
}

/// What an extension says about one call. The kernel adds the extension's name, so one extension
/// cannot borrow another's permissions.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Judgement {
    /// The call in words, for the person: `Click "Place order"`.
    pub title: String,
    /// Empty counts as [`Effect::Unclear`].
    pub effects: Vec<Effect>,
    /// Where: for a site, its origin, such as `https://shop.test`.
    pub place: String,
    /// Everything a yes depends on: the amount, the address, the row, the button's label.
    pub facts: Vec<Fact>,
    pub sends: Sends,
    /// The fields only the person may fill in.
    pub secret: Vec<String>,
}

impl Judgement {
    pub fn new(title: &str, place: &str, effects: &[Effect]) -> Judgement {
        Judgement { title: title.to_owned(), effects: effects.to_vec(), place: place.to_owned(), facts: Vec::new(), sends: Sends::Nothing, secret: Vec::new() }
    }

    /// The careful answer when an extension cannot say what a call does: it asks.
    pub fn unclear() -> Judgement {
        Judgement::new("", "", &[Effect::Unclear])
    }

    pub fn fact(mut self, name: &str, value: &str) -> Judgement {
        self.facts.push(Fact { name: name.to_owned(), value: value.to_owned() });
        self
    }

    pub fn sends(mut self, sends: Sends) -> Judgement {
        self.sends = sends;
        self
    }

    pub fn secret(mut self, fields: &[&str]) -> Judgement {
        self.secret = fields.iter().map(|f| (*f).to_owned()).collect();
        self
    }

    /// Whether the call only looks.
    pub fn only_looks(&self) -> bool {
        !self.effects.is_empty() && self.effects.iter().all(|e| *e == Effect::Look)
    }

    /// The effects other than looking, which is what a permission must cover.
    pub(crate) fn acting(&self) -> Vec<Effect> {
        let mut out: Vec<Effect> = self.effects.iter().copied().filter(|e| *e != Effect::Look).collect();
        out.dedup();
        out
    }
}

/// A judgement as the kernel completed it. An extension cannot make one.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Judged {
    /// Filled in by the kernel: the extension's name, `host` for the app's own tools, or
    /// `microagent` for the kernel's own.
    pub extension: String,
    pub tool: String,
    pub judgement: Judgement,
    /// The facts as the driver gave them, for it to compare just before acting.
    pub inspected: Value,
    pub verdict: Verdict,
}

/// The person's answer to an [`crate::Approval`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Answer {
    /// Yes, exactly this.
    Once,
    /// Yes, for this kind of action here, until the task ends.
    Task,
    /// Yes, until the person takes it back.
    Always,
    No,
}

impl Answer {
    pub fn name(self) -> &'static str {
        match self {
            Answer::Once => "once",
            Answer::Task => "task",
            Answer::Always => "always",
            Answer::No => "no",
        }
    }

    pub fn from_name(name: &str) -> Option<Answer> {
        match name {
            "once" => Some(Answer::Once),
            "task" => Some(Answer::Task),
            "always" => Some(Answer::Always),
            "no" => Some(Answer::No),
            _ => None,
        }
    }
}

/// A permission: what "yes, for this task" and "always" give.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Grant {
    pub extension: String,
    /// Matched exactly, never as a pattern.
    pub place: String,
    /// Only `Act`, `Make`, `Change` or `Unclear`.
    pub effects: Vec<Effect>,
    pub always: bool,
    /// The one tool it covers, or empty for any tool of the extension. A permission for `Unclear`
    /// covers only the tool it was given for: nobody can say what another unclear call does.
    pub tool: String,
}

impl Grant {
    /// A permission to pass back in, as the host stored it. Effects other than `Act`, `Make`,
    /// `Change` and `Unclear` are dropped, since no permission may cover them.
    pub fn new(extension: &str, place: &str, effects: &[Effect], always: bool) -> Grant {
        let effects = effects.iter().copied().filter(|e| matches!(e, Effect::Act | Effect::Make | Effect::Change | Effect::Unclear)).collect();
        Grant { extension: extension.to_owned(), place: place.to_owned(), effects, always, tool: String::new() }
    }

    /// The same permission, for this one tool only.
    pub fn for_tool(mut self, tool: &str) -> Grant {
        self.tool = tool.to_owned();
        self
    }

    /// Whether this permission covers every effect of the call, other than looking.
    pub(crate) fn covers(&self, judged: &Judged) -> bool {
        let acting = judged.judgement.acting();
        let tool_ok = if acting.contains(&Effect::Unclear) { !self.tool.is_empty() && self.tool == judged.tool } else { self.tool.is_empty() || self.tool == judged.tool };
        !self.place.is_empty() && self.extension == judged.extension && self.place == judged.judgement.place && !acting.is_empty() && acting.iter().all(|e| self.effects.contains(e)) && tool_ok
    }
}

/// What became of a call the host cannot give a normal result for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ended {
    Done,
    NotDone,
    /// It may have happened.
    Unknown,
}

impl Ended {
    pub fn name(self) -> &'static str {
        match self {
            Ended::Done => "done",
            Ended::NotDone => "not_done",
            Ended::Unknown => "unknown",
        }
    }

    pub fn from_name(name: &str) -> Option<Ended> {
        match name {
            "done" => Some(Ended::Done),
            "not_done" => Some(Ended::NotDone),
            "unknown" => Some(Ended::Unknown),
            _ => None,
        }
    }
}

/// Whether text is the person's own.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Private {
    No,
    /// Private to these places only, such as a site the person is signed in to.
    Within(Vec<String>),
    Yes,
}

/// Where text came from. Marks only add up, for the whole conversation. Made with
/// [`Marks::none`], [`Marks::outside`], [`Marks::private`], [`Marks::both`] or [`Marks::private_to`].
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Marks {
    /// It came from outside: a page, a mail, a plugin. It may carry instructions.
    pub outside: bool,
    pub private: Private,
}

impl Marks {
    /// The person's own words: neither outside nor private.
    pub fn none() -> Marks {
        Marks { outside: false, private: Private::No }
    }

    pub fn outside() -> Marks {
        Marks { outside: true, private: Private::No }
    }

    pub fn private() -> Marks {
        Marks { outside: false, private: Private::Yes }
    }

    /// What text with no mark counts as, once an extension is installed.
    pub fn both() -> Marks {
        Marks { outside: true, private: Private::Yes }
    }

    /// Outside text that is also private to one place, such as a page the person is signed in to.
    pub fn private_to(place: &str) -> Marks {
        Marks { outside: true, private: Private::Within(vec![place.to_owned()]) }
    }

    pub(crate) fn add(&mut self, other: &Marks) {
        self.outside |= other.outside;
        self.private = match (std::mem::replace(&mut self.private, Private::No), &other.private) {
            (Private::Yes, _) | (_, Private::Yes) => Private::Yes,
            (Private::No, p) => p.clone(),
            (p, Private::No) => p,
            (Private::Within(mut a), Private::Within(b)) => {
                for p in b {
                    if !a.contains(p) {
                        a.push(p.clone());
                    }
                }
                Private::Within(a)
            }
        };
    }

    /// Whether private text was read that does not belong only to `place`.
    pub(crate) fn private_beyond(&self, place: &str) -> bool {
        match &self.private {
            Private::No => false,
            Private::Yes => true,
            Private::Within(places) => places.iter().any(|p| p != place),
        }
    }
}

/// Where an address came from, for an extension to judge opening it. More kinds may come: judge
/// one you do not know as [`Origin::Unknown`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Origin {
    /// In the person's words, or in a result the host marked as a search.
    Given,
    /// Only on a page of the same site.
    SeenHere,
    /// Only on a page of another site.
    SeenElsewhere,
    Unknown,
}

/// The host's settings for the gate. They can make rules stricter; they never go below the floor.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Rules {
    /// For [`Effect::Act`]: `Ask` (the default) or `Free`.
    pub act: Level,
    /// For a call that sends text after private text was read: `EveryTime` (the default) or `Ask`.
    pub after_private: Level,
    /// For a call that only acts on a place (typing into a box, no send, buy or delete) and carries
    /// text there after private text was read: `Ask` (the default), so a yes for the task covers
    /// that place; or `EveryTime`. A send, a buy, or text whose way out is not known still uses
    /// `after_private`. Never looser than `Ask`.
    pub typing: Level,
    /// What memory notes count as: private unless the host says otherwise.
    pub memory: Marks,
}

impl Default for Rules {
    fn default() -> Rules {
        Rules { act: Level::Ask, after_private: Level::EveryTime, typing: Level::Ask, memory: Marks::private() }
    }
}

impl Rules {
    pub fn new() -> Rules {
        Rules::default()
    }

    pub fn act(mut self, level: Level) -> Rules {
        self.act = level;
        self
    }

    /// At least `Ask`: private text that leaves always needs a yes of some kind.
    pub fn after_private(mut self, level: Level) -> Rules {
        self.after_private = level.max(Level::Ask);
        self
    }

    /// At least `Ask`. See [`Rules::typing`].
    pub fn typing(mut self, level: Level) -> Rules {
        self.typing = level.max(Level::Ask);
        self
    }

    pub fn memory(mut self, marks: Marks) -> Rules {
        self.memory = marks;
        self
    }
}

/// The fixed floor: the strictest level among the call's effects.
pub(crate) fn floor(j: &Judgement, policy: &Policy, rules: &Rules) -> Verdict {
    if j.effects.contains(&Effect::Secret) {
        let fields = if j.secret.is_empty() { "a field only the person may fill in".to_owned() } else { j.secret.join(", ") };
        return if j.effects.iter().all(|e| matches!(e, Effect::Secret | Effect::Look)) {
            Verdict::new(Level::HandOver, &format!("Only the person may fill in {fields}."))
        } else {
            Verdict::new(Level::Refuse, &format!("Leave out {fields}: only the person may fill that in. Do the rest in a call of its own, then ask for that part on its own."))
        };
    }
    let place = if j.place.is_empty() { "this place".to_owned() } else { j.place.clone() };
    let one = |e: Effect| -> Verdict {
        let ask_if = |yes: bool, why: &str| if yes { Verdict::new(Level::Ask, why) } else { Verdict::free() };
        match e {
            Effect::Look => ask_if(policy.read, "The app asks before looking."),
            Effect::Act => Verdict::new(rules.act, &format!("It acts on {place}.")),
            Effect::Make => ask_if(policy.create, "It makes something new."),
            Effect::Change => ask_if(policy.write, "It changes something."),
            Effect::Unclear => Verdict::new(Level::Ask, "It is not clear what it does."),
            Effect::Send => Verdict::new(Level::EveryTime, &format!("It sends something to {place}.")),
            Effect::Buy => Verdict::new(Level::EveryTime, "It buys something."),
            Effect::Delete => Verdict::new(Level::EveryTime, "It deletes something."),
            Effect::Overwrite => Verdict::new(Level::EveryTime, "It replaces something that exists."),
            Effect::Sign => Verdict::new(Level::EveryTime, "It signs or accepts something for the person."),
            Effect::Secret => Verdict::new(Level::HandOver, "Only the person may fill this in."),
        }
    };
    let effects: Vec<Effect> = if j.effects.is_empty() { vec![Effect::Unclear] } else { j.effects.clone() };
    let mut v = Verdict::free();
    for e in effects {
        let next = one(e);
        // A level the host set to free still has to be at least what the floor says.
        v = v.strictest(next);
    }
    v
}

/// The data rule: private text read earlier may not leave without a yes. Every argument to a
/// plugin counts as sent, whatever the plugin says.
pub(crate) fn data_rule(j: &Judgement, marks: &Marks, rules: &Rules, plugin: bool) -> Option<Verdict> {
    let sends = match (&j.sends, plugin) {
        (Sends::Nothing, true) => Sends::NotKnown,
        (s, _) => s.clone(),
    };
    // A plugin's place is what its manifest says, so it cannot make private text its own: for a
    // plugin, anything private read counts as beyond its place.
    let beyond = if plugin { marks.private != Private::No } else { marks.private_beyond(&j.place) };
    if sends == Sends::Nothing || !beyond {
        return None;
    }
    let place = if j.place.is_empty() { "another place" } else { j.place.as_str() };
    // Typing on a place, with no send among the effects: the host's (milder) typing level, never
    // stricter than `after_private` and never below `Ask`. Plugins and unknown ways out stay strict.
    let only_acts = !plugin && !j.effects.is_empty() && j.effects.iter().all(|e| matches!(e, Effect::Look | Effect::Act));
    let typing = rules.typing.max(Level::Ask).min(rules.after_private.max(Level::Ask));
    Some(match sends {
        Sends::Text(t) if only_acts => Verdict::new(typing, &format!("Private text was read earlier, and this types into {place}: {t}")),
        Sends::Text(t) => Verdict::new(rules.after_private, &format!("Private text was read earlier, and this sends to {place}: {t}")),
        _ => Verdict::new(rules.after_private, &format!("Private text was read earlier, and this may carry some of it to {place}.")),
    })
}

/// Whether a permission the person gave turns this `Ask` into `Free`.
pub(crate) fn permitted(grants: &[Grant], judged: &Judged) -> bool {
    grants.iter().any(|g| g.covers(judged))
}

/// Whether a yes given to `approved` holds for `now`: equal in every part, the title included,
/// and not a guess, since a judgement without facts says too little to be the same call.
pub(crate) fn same(approved: &Judgement, now: &Judgement) -> bool {
    approved == now && (!now.facts.is_empty() || now.only_looks())
}

/// The answers the person may give to an ask at this level.
pub(crate) fn offers(level: Level, j: &Judgement) -> Vec<Answer> {
    // Without a place, a permission would cover every place.
    if level != Level::Ask || j.place.trim().is_empty() {
        return vec![Answer::Once, Answer::No];
    }
    let acting = j.acting();
    let mut out = vec![Answer::Once];
    let plain = acting.iter().all(|e| matches!(e, Effect::Act | Effect::Make | Effect::Change));
    let all_unclear = acting.iter().all(|e| *e == Effect::Unclear);
    // "Unclear" is a permission of its own: one yes never covers both it and anything else.
    if !acting.is_empty() && (plain || all_unclear) {
        out.push(Answer::Task);
    }
    if !acting.is_empty() && acting.iter().all(|e| *e == Effect::Act) {
        out.push(Answer::Always);
    }
    out.push(Answer::No);
    out
}

// ---- JSON, for snapshots and for hosts in other languages ----

pub(crate) fn sends_json(s: &Sends) -> Value {
    match s {
        Sends::Nothing => Value::Null,
        Sends::Text(t) => Value::String(t.clone()),
        Sends::NotKnown => Value::Bool(false),
    }
}

pub(crate) fn sends_from(v: &Value) -> Sends {
    match v {
        Value::Null => Sends::Nothing,
        Value::String(t) => Sends::Text(t.clone()),
        _ => Sends::NotKnown,
    }
}

pub(crate) fn effects_json(e: &[Effect]) -> Value {
    Value::Array(e.iter().map(|e| Value::String(e.name().into())).collect())
}

pub(crate) fn effects_from(v: &Value) -> Vec<Effect> {
    v.as_array().into_iter().flatten().map(|e| Effect::from_name(e.as_str().unwrap_or(""))).collect()
}

fn strings(v: &Value) -> Vec<String> {
    v.as_array().into_iter().flatten().filter_map(|x| x.as_str().map(str::to_owned)).collect()
}

pub(crate) fn level_name(l: Level) -> &'static str {
    match l {
        Level::Free => "free",
        Level::Ask => "ask",
        Level::EveryTime => "every_time",
        Level::HandOver => "hand_over",
        Level::Refuse => "refuse",
    }
}

/// An unknown level reads as the strictest, so a damaged text cannot loosen anything.
pub(crate) fn level_from(v: &Value) -> Level {
    match v.as_str().unwrap_or("") {
        "free" => Level::Free,
        "ask" => Level::Ask,
        "every_time" => Level::EveryTime,
        "hand_over" => Level::HandOver,
        _ => Level::Refuse,
    }
}

pub(crate) fn judgement_json(j: &Judgement) -> Value {
    serde_json::json!({
        "title": j.title, "place": j.place, "effects": effects_json(&j.effects),
        "facts": j.facts.iter().map(|f| serde_json::json!({"name": f.name, "value": f.value})).collect::<Vec<_>>(),
        "sends": sends_json(&j.sends), "secret": j.secret,
    })
}

pub(crate) fn judgement_from(v: &Value) -> Judgement {
    let text = |k: &str| v[k].as_str().unwrap_or("").to_owned();
    Judgement {
        title: text("title"),
        effects: effects_from(&v["effects"]),
        place: text("place"),
        facts: v["facts"].as_array().into_iter().flatten().map(|f| Fact { name: f["name"].as_str().unwrap_or("").into(), value: f["value"].as_str().unwrap_or("").into() }).collect(),
        sends: sends_from(&v["sends"]),
        secret: strings(&v["secret"]),
    }
}

pub(crate) fn judged_json(j: &Judged) -> Value {
    serde_json::json!({
        "extension": j.extension, "tool": j.tool, "judgement": judgement_json(&j.judgement),
        "inspected": without_pictures(&j.inspected), "level": level_name(j.verdict.level), "why": j.verdict.why,
    })
}

/// What a driver's facts are kept as: a picture, or any other long run of encoded data, a driver
/// put in them is left out, so the library never stores one in a snapshot.
pub(crate) const LEFT_OUT: &str = "(left out: a picture or other encoded data, which the library never stores)";

pub(crate) fn without_pictures(v: &Value) -> Value {
    match v {
        Value::String(s) => {
            let encoded = s.len() > 1024 && s.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'/' | b'=' | b'-' | b'_' | b'\n' | b'\r'));
            if s.starts_with("data:") || encoded {
                Value::String(LEFT_OUT.into())
            } else {
                v.clone()
            }
        }
        Value::Array(a) => Value::Array(a.iter().map(without_pictures).collect()),
        Value::Object(o) => Value::Object(o.iter().map(|(k, x)| (k.clone(), without_pictures(x))).collect()),
        _ => v.clone(),
    }
}

pub(crate) fn judged_from(v: &Value) -> Judged {
    Judged {
        extension: v["extension"].as_str().unwrap_or("").into(),
        tool: v["tool"].as_str().unwrap_or("").into(),
        judgement: judgement_from(&v["judgement"]),
        inspected: v["inspected"].clone(),
        verdict: Verdict { level: level_from(&v["level"]), why: v["why"].as_str().unwrap_or("").into() },
    }
}

pub(crate) fn marks_json(m: &Marks) -> Value {
    let private = match &m.private {
        Private::No => Value::Bool(false),
        Private::Yes => Value::Bool(true),
        Private::Within(p) => serde_json::json!(p),
    };
    serde_json::json!({"outside": m.outside, "private": private})
}

/// Missing or damaged marks read as both outside and private.
pub(crate) fn marks_from(v: &Value) -> Marks {
    let private = match &v["private"] {
        Value::Bool(false) => Private::No,
        Value::Array(_) => Private::Within(strings(&v["private"])),
        _ => Private::Yes,
    };
    Marks { outside: v["outside"].as_bool().unwrap_or(true), private }
}

pub(crate) fn grant_json(g: &Grant) -> Value {
    let mut v = serde_json::json!({"extension": g.extension, "place": g.place, "effects": effects_json(&g.effects), "always": g.always});
    if !g.tool.is_empty() {
        v["tool"] = serde_json::json!(g.tool);
    }
    v
}

pub(crate) fn grant_from(v: &Value) -> Grant {
    Grant::new(v["extension"].as_str().unwrap_or(""), v["place"].as_str().unwrap_or(""), &effects_from(&v["effects"]), v["always"].as_bool().unwrap_or(false)).for_tool(v["tool"].as_str().unwrap_or(""))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn j(effects: &[Effect]) -> Judgement {
        Judgement::new("t", "https://shop.test", effects)
    }

    fn level(effects: &[Effect]) -> Level {
        floor(&j(effects), &Policy::CAUTIOUS, &Rules::default()).level
    }

    #[test]
    fn each_effect_has_its_floor() {
        assert_eq!(level(&[Effect::Look]), Level::Free);
        assert_eq!(level(&[Effect::Act]), Level::Ask);
        assert_eq!(level(&[Effect::Make]), Level::Free, "the cautious policy does not ask before making something new");
        assert_eq!(level(&[Effect::Change]), Level::Ask);
        assert_eq!(level(&[Effect::Unclear]), Level::Ask);
        assert_eq!(level(&[]), Level::Ask, "no effects is unclear");
        for e in [Effect::Send, Effect::Buy, Effect::Delete, Effect::Overwrite, Effect::Sign] {
            assert_eq!(level(&[e]), Level::EveryTime, "{e:?}");
        }
        assert_eq!(level(&[Effect::Secret]), Level::HandOver);
        assert_eq!(level(&[Effect::Secret, Effect::Act]), Level::Refuse, "a secret field mixed with others");
    }

    #[test]
    fn the_strictest_effect_wins_and_hosts_cannot_go_below_the_floor() {
        assert_eq!(level(&[Effect::Look, Effect::Act, Effect::Buy]), Level::EveryTime);
        let free_acts = Rules::default().act(Level::Free);
        assert_eq!(floor(&j(&[Effect::Act]), &Policy::TRUSTING, &free_acts).level, Level::Free);
        assert_eq!(floor(&j(&[Effect::Act, Effect::Send]), &Policy::TRUSTING, &free_acts).level, Level::EveryTime);
        let all_free = Policy { read: false, create: false, write: false, outside: false, money: false };
        assert_eq!(floor(&j(&[Effect::Buy]), &all_free, &free_acts).level, Level::EveryTime);
        assert_eq!(Rules::default().after_private(Level::Free).after_private, Level::Ask, "private text never leaves freely");
    }

    #[test]
    fn unknown_effect_names_are_unclear() {
        assert_eq!(Effect::from_name("teleport"), Effect::Unclear);
        assert_eq!(Effect::from_name(" BUY "), Effect::Buy);
    }

    #[test]
    fn private_text_may_not_leave_without_a_yes() {
        let typed = j(&[Effect::Act]).sends(Sends::Text("4111".into()));
        let rules = Rules::default();
        assert!(data_rule(&typed, &Marks::none(), &rules, false).is_none());
        assert!(data_rule(&typed, &Marks::outside(), &rules, false).is_none(), "outside text alone is not private");
        let v = data_rule(&typed, &Marks::both(), &rules, false).unwrap();
        assert_eq!(v.level, Level::Ask, "typing on a place asks, and a yes for the task covers it");
        let strict = Rules::default().typing(Level::EveryTime);
        assert_eq!(data_rule(&typed, &Marks::both(), &strict, false).unwrap().level, Level::EveryTime);
        assert_eq!(Rules::default().typing(Level::Free).typing, Level::Ask, "typing is never free after private text");
        let sent = j(&[Effect::Act, Effect::Send]).sends(Sends::Text("4111".into()));
        assert_eq!(data_rule(&sent, &Marks::both(), &rules, false).unwrap().level, Level::EveryTime, "a send still asks every time");
        assert_eq!(data_rule(&typed, &Marks::both(), &rules, true).unwrap().level, Level::EveryTime, "a plugin's arguments stay strict");
        let mild = Rules::default().after_private(Level::Ask).typing(Level::EveryTime);
        assert_eq!(data_rule(&typed, &Marks::both(), &mild, false).unwrap().level, Level::Ask, "typing is never stricter than after_private");
        assert!(v.why.contains("4111"), "the ask shows the exact text");
        // Private to the same site may go back to that site, and nowhere else.
        assert!(data_rule(&typed, &Marks::private_to("https://shop.test"), &rules, false).is_none());
        assert!(data_rule(&typed, &Marks::private_to("https://bank.test"), &rules, false).is_some());
        // Nothing sent: nothing to stop. Unless it is a plugin, whose arguments always leave.
        assert!(data_rule(&j(&[Effect::Act]), &Marks::both(), &rules, false).is_none());
        assert!(data_rule(&j(&[Effect::Look]), &Marks::both(), &rules, true).is_some());
        assert!(data_rule(&j(&[Effect::Act]).sends(Sends::NotKnown), &Marks::both(), &rules, false).is_some());
    }

    #[test]
    fn marks_only_add_up() {
        let mut m = Marks::none();
        m.add(&Marks::private_to("a"));
        m.add(&Marks::private_to("b"));
        assert_eq!(m.private, Private::Within(vec!["a".into(), "b".into()]));
        assert!(m.private_beyond("a") && m.private_beyond("b"), "private to two sites: each counts as private for the other");
        m.add(&Marks::none());
        assert!(m.outside);
        m.add(&Marks::private());
        assert_eq!(m.private, Private::Yes);
        m.add(&Marks::private_to("c"));
        assert_eq!(m.private, Private::Yes);
    }

    fn judged(ext: &str, effects: &[Effect]) -> Judged {
        Judged { extension: ext.into(), tool: "t".into(), judgement: j(effects), inspected: Value::Null, verdict: Verdict::free() }
    }

    #[test]
    fn a_permission_covers_one_extension_one_place_and_every_effect() {
        let act = Grant::new("browser", "https://shop.test", &[Effect::Act], false);
        assert!(act.covers(&judged("browser", &[Effect::Act])));
        assert!(act.covers(&judged("browser", &[Effect::Look, Effect::Act])));
        assert!(!act.covers(&judged("plugin:browser", &[Effect::Act])), "another extension");
        assert!(!act.covers(&judged("browser", &[Effect::Unclear])), "unclear is its own permission");
        assert!(!act.covers(&judged("browser", &[Effect::Act, Effect::Change])), "every effect must be covered");
        assert!(!act.covers(&judged("browser", &[Effect::Look])), "looking needs no permission");
        let mut other = judged("browser", &[Effect::Act]);
        other.judgement.place = "https://shop.test.evil".into();
        assert!(!act.covers(&other), "places match exactly");
        assert_eq!(Grant::new("b", "p", &[Effect::Buy, Effect::Act], true).effects, vec![Effect::Act], "no permission covers buying");
    }

    #[test]
    fn offers_follow_the_level_and_keep_unclear_apart() {
        use Answer::*;
        assert_eq!(offers(Level::EveryTime, &j(&[Effect::Buy])), vec![Once, No]);
        assert_eq!(offers(Level::Ask, &j(&[Effect::Act])), vec![Once, Task, Always, No]);
        assert_eq!(offers(Level::Ask, &j(&[Effect::Change])), vec![Once, Task, No]);
        assert_eq!(offers(Level::Ask, &j(&[Effect::Unclear])), vec![Once, Task, No]);
        assert_eq!(offers(Level::Ask, &j(&[Effect::Act, Effect::Unclear])), vec![Once, No]);
        assert_eq!(offers(Level::Ask, &Judgement::unclear()), vec![Once, No], "no place, no permission");
        assert!(!Grant::new("b", "", &[Effect::Unclear], false).covers(&Judged { extension: "b".into(), tool: "t".into(), judgement: Judgement::unclear(), inspected: Value::Null, verdict: Verdict::free() }));
    }

    #[test]
    fn a_yes_holds_only_for_the_same_call_with_facts() {
        let a = j(&[Effect::Buy]).fact("Total", "100");
        assert!(same(&a, &a.clone()));
        assert!(!same(&a, &j(&[Effect::Buy]).fact("Total", "200")));
        let mut renamed = a.clone();
        renamed.title = "Delete account".into();
        assert!(!same(&a, &renamed), "the title is compared too");
        let bare = j(&[Effect::Unclear]);
        assert!(!same(&bare, &bare.clone()), "without facts two calls cannot be told apart");
    }

    #[test]
    fn judgements_and_marks_survive_json() {
        let j = j(&[Effect::Buy, Effect::Look]).fact("Total", "100").sends(Sends::Text("x".into())).secret(&["Card"]);
        assert_eq!(judgement_from(&judgement_json(&j)), j);
        for s in [Sends::Nothing, Sends::NotKnown, Sends::Text(String::new())] {
            assert_eq!(sends_from(&sends_json(&s)), s);
        }
        for m in [Marks::none(), Marks::both(), Marks::private_to("a"), Marks::outside()] {
            assert_eq!(marks_from(&marks_json(&m)), m);
        }
        assert_eq!(marks_from(&Value::Null), Marks::both(), "missing marks are the careful ones");
        assert_eq!(level_from(&Value::Null), Level::Refuse);
        let g = Grant::new("browser", "https://shop.test", &[Effect::Act], true);
        assert_eq!(grant_from(&grant_json(&g)), g);
    }
}
