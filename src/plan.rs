//! A yes to a plan that names its places and actions (build part 10.1).
//!
//! Beside its steps, a plan may say where the work happens and how: which tool, on which place
//! (a site, a folder), and whether it acts, makes or changes something there. The host shows these
//! with the plan; when the person approves both ([`crate::Agent::approve_plan_with`]), each one
//! becomes a permission for the task, as if the person had said "for this task" to the first ask
//! there.
//!
//! What such a yes can never cover: sending, buying, deleting, overwriting, signing and secrets
//! still ask every time or are handed over, and a plugin gets none. A plan made after outside text
//! was read (a page, a result, a context with no mark) gives no permission at all, since that text
//! could have chosen the places.

use serde_json::Value;

use crate::gate::{Effect, Grant};
use crate::marks::site_of;

/// The most places one plan may name.
pub const MAX_PLAN_PLACES: usize = 8;

/// One place a plan names: the tool, where, and how it acts there. Read from the model's
/// `"places"` beside its plan; see the module's words.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct PlanPlace {
    pub tool: String,
    pub place: String,
    pub effects: Vec<Effect>,
}

impl PlanPlace {
    pub fn new(tool: &str, place: &str, effects: &[Effect]) -> PlanPlace {
        PlanPlace { tool: tool.trim().to_owned(), place: place.trim().to_owned(), effects: effects.to_vec() }
    }
}

/// The places beside a plan, as the model wrote them: `[{"tool": .., "place": .., "effects": [..]}]`.
/// Entries that cannot be read are left out (they would only give a permission); too many is an error.
pub(crate) fn places_of(v: &Value) -> Result<Vec<PlanPlace>, String> {
    if v.is_null() {
        return Ok(Vec::new());
    }
    let list = v.as_array().ok_or("places must be a list of {\"tool\", \"place\", \"effects\"}")?;
    if list.len() > MAX_PLAN_PLACES {
        return Err(format!("a plan names at most {MAX_PLAN_PLACES} places"));
    }
    Ok(list
        .iter()
        .filter_map(|p| {
            let tool = p["tool"].as_str()?.trim();
            let place = p["place"].as_str()?.trim();
            let effects: Vec<Effect> = p["effects"].as_array()?.iter().filter_map(Value::as_str).map(Effect::from_name).collect();
            (!tool.is_empty() && !place.is_empty() && !effects.is_empty()).then(|| PlanPlace::new(tool, place, &effects))
        })
        .collect())
}

/// The place as the extension's judgement names it: a web address stands for its site.
pub(crate) fn place_name(place: &str) -> String {
    let site = site_of(place);
    if site.is_empty() {
        place.trim().to_owned()
    } else {
        site
    }
}

/// The permissions a plan's places would give: one per extension and place, with only acting,
/// making and changing. `ext_of` names the extension of a tool, `None` for the host's own tools and
/// the kernel's (they have their own policy).
pub(crate) fn grants_for(places: &[PlanPlace], ext_of: impl Fn(&str) -> Option<String>) -> Vec<Grant> {
    let mut out: Vec<Grant> = Vec::new();
    for p in places {
        let Some(ext) = ext_of(&p.tool) else { continue };
        // A plugin's calls always count as sending (contract, section 4): nothing to give it.
        if ext.starts_with(crate::plugin::PLUGIN_PREFIX) {
            continue;
        }
        let effects: Vec<Effect> = p.effects.iter().copied().filter(|e| matches!(e, Effect::Act | Effect::Make | Effect::Change)).collect();
        if effects.is_empty() {
            continue;
        }
        let place = place_name(&p.place);
        match out.iter_mut().find(|g| g.extension == ext && g.place == place) {
            Some(g) => {
                for e in effects {
                    if !g.effects.contains(&e) {
                        g.effects.push(e);
                    }
                }
            }
            None => out.push(Grant::new(&ext, &place, &effects, false)),
        }
    }
    out
}

/// The words that tell the model it may name places beside a plan.
pub(crate) const PLACES_HELP: &str = "Beside the plan you may name where it acts, so the person can allow those steps with the plan: \"places\":[{\"tool\":\"<tool>\",\"place\":\"<site or folder>\",\"effects\":[\"act\",\"make\",\"change\"]}]. Only acting, making and changing can be allowed this way; sending, buying, deleting and signing are still asked each time.";

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn places_are_read_and_only_acting_is_given() {
        let v = json!([
            {"tool": "browser_click", "place": "https://Shop.test/cart", "effects": ["act", "buy"]},
            {"tool": "browser_type", "place": "https://shop.test", "effects": ["change"]},
            {"tool": "lookup", "place": "app", "effects": ["act"]},
            {"tool": "browser_open", "place": "https://x.test", "effects": ["send"]},
            {"tool": "", "place": "https://y.test", "effects": ["act"]},
            "not a place"
        ]);
        let places = places_of(&v).unwrap();
        assert_eq!(places.len(), 4);
        let grants = grants_for(&places, |t| t.starts_with("browser_").then(|| "browser".to_owned()));
        assert_eq!(grants, vec![Grant::new("browser", "https://shop.test", &[Effect::Act, Effect::Change], false)]);
        assert!(places_of(&Value::Array(vec![json!({}); 9])).is_err());
        assert!(grants_for(&places, |_| Some("plugin:x".into())).is_empty(), "a plugin gets none");
    }
}
