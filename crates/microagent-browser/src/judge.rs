//! From the facts a driver gives about the page to what a call would do.

use microagent::{normalize_address, site_of, Context, Effect, Judgement, Origin, Proposed, Sends};
use serde_json::Value;

use crate::tools::LOOKS;

/// The page a call is made on, as the facts give it.
pub(crate) struct Page<'a> {
    /// The full address of the page open now, normalized; empty when no page is open.
    pub url: String,
    /// Its site: scheme, host and port.
    pub site: String,
    #[allow(dead_code)]
    pub facts: &'a Value,
}

impl<'a> Page<'a> {
    pub fn of(facts: &'a Value, last_site: &str) -> Page<'a> {
        let url = facts["page"].as_str().map(normalize_address).unwrap_or_default();
        let site = if url.is_empty() { last_site.to_owned() } else { site_of(&url) };
        Page { url, site, facts }
    }
}

pub(crate) fn judge(call: &Proposed, facts: &Value, ctx: &Context, last_site: &str) -> Judgement {
    let page = Page::of(facts, last_site);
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
        return Judgement::new(what, &page.site, &[Effect::Look]).fact("Page", &page.url);
    }
    match tool {
        "browser_open" => {
            let url = a["url"].as_str().unwrap_or("");
            open(url, format!("Open {}", normalize_address(url)), &page, ctx)
        }
        "browser_back" => Judgement::new("Go back", &page.site, &[Effect::Act]).fact("Page", &page.url),
        "browser_key" => {
            let key = a["key"].as_str().unwrap_or("");
            Judgement::new(&format!("Press {key}"), &page.site, &[Effect::Act]).fact("Key", key)
        }
        _ => Judgement::new(&call.tool, &page.site, &[Effect::Unclear]),
    }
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
        Origin::SeenElsewhere | Origin::Unknown => j(Effect::Send).sends(Sends::Text(url.clone())),
    }
}
