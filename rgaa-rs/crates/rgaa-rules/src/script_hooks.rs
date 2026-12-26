//! Hook-based probes installed **before** the page's own scripts (spec
//! `criteria-coverage-expansion` §7.2). They need `Page.addScriptToEvaluateOnNewDocument`,
//! verified on Obscura 0.2.4, and are driven by `ObscuraBridge::observe_with_hook`.
//!
//! 13.1 (issue #265): redirects and refreshes by script. The hook records every
//! `setTimeout`/`setInterval` (delay and callback source), wraps `location.assign` and
//! `location.replace`, and flags real user interaction. Obscura exposes no global
//! `Location` and `href` cannot be intercepted, and a script navigation discards the
//! hooked document, so the verdict compares two snapshots: the page URL once loaded and
//! the URL after ~6 s **without any interaction**. A page that moved on its own is sent
//! for review because the probe cannot establish whether the user can stop it.
//!
//! Partial mechanism: it can `fail` or ask for `review`, never `pass`. Carousel timers are
//! not redirections and stay silent.

use std::collections::{HashMap, HashSet};

use rgaa_core::{Classification, CriterionResult, CriterionStatus, TestOutcome};

/// How long the page is observed without interaction.
pub const REDIRECT_OBSERVATION_MS: u64 = 6_000;

/// 13.8 observation window: it must exceed the 5 s motion threshold with margin, or a
/// 1 s slider can never show more than 5 s of motion after the load snapshot.
pub const MOTION_OBSERVATION_MS: u64 = 8_000;

/// Maximum UTF-8 size of each motion snapshot before decoding its JSON.
pub const MAX_MOTION_SNAPSHOT_BYTES: usize = 1024 * 1024;

// Bound the collections that the motion parser indexes and sorts.
const MAX_MOTION_ENTRIES: usize = 4_096;

/// Installed before any page script.
pub const REDIRECT_HOOK: &str = r#"
(() => {
  const log = [];
  const state = { log, interacted: false };
  window.__rgaa = state;
  for (const t of ['click', 'keydown', 'pointerdown', 'touchstart', 'mousedown']) {
    try { document.addEventListener(t, () => { state.interacted = true; }, true); } catch (e) {}
  }
  const rec = (kind, detail) => log.push(Object.assign({ kind, t: Date.now() }, detail));
  const src = fn => typeof fn === 'function'
    ? Function.prototype.toString.call(fn).slice(0, 300)
    : String(fn).slice(0, 300);
  for (const name of ['assign', 'replace']) {
    try {
      const orig = window.location[name];
      window.location[name] = function (...a) { rec('location.' + name, { url: String(a[0]) }); return orig.apply(this, a); };
    } catch (e) {}
  }
  const wt = window.setTimeout, wi = window.setInterval;
  window.setTimeout = function (fn, ms, ...rest) { rec('setTimeout', { ms: Number(ms) || 0, src: src(fn) }); return wt.call(this, fn, ms, ...rest); };
  window.setInterval = function (fn, ms, ...rest) { rec('setInterval', { ms: Number(ms) || 0, src: src(fn) }); return wi.call(this, fn, ms, ...rest); };
})();
"#;

/// Read twice by the bridge: once at load, once after the observation window.
pub const REDIRECT_READ: &str = r#"
JSON.stringify({
  href: location.href,
  time_origin: performance.timeOrigin,
  title: document.title,
  interacted: !!(window.__rgaa && window.__rgaa.interacted),
  log: (window.__rgaa && window.__rgaa.log) || [],
  embedded: Array.from(document.querySelectorAll('object[data], embed[src], svg animate, svg script, canvas'))
    .map(e => e.tagName.toLowerCase())
})
"#;

fn without_fragment(url: &str) -> &str {
    url.split('#').next().unwrap_or(url)
}

fn looks_like_navigation(source: &str) -> bool {
    ["location", "href", ".assign(", ".replace(", "window.open"]
        .iter()
        .any(|needle| source.contains(needle))
}

/// Outcome of the redirect probe for 13.1.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PartialProbeStatus {
    Fail,
    NeedsReview,
}

impl From<PartialProbeStatus> for CriterionStatus {
    fn from(status: PartialProbeStatus) -> Self {
        match status {
            PartialProbeStatus::Fail => Self::Fail,
            PartialProbeStatus::NeedsReview => Self::NeedsReview,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RedirectFinding {
    pub status: PartialProbeStatus,
    pub details: String,
}

/// Turn the bridge's `{"at_load": .., "after": ..}` into a 13.1 finding.
/// `None` when the page neither moved nor registered a navigation-looking timer: the
/// probe stays silent and the criterion keeps the pipeline's fallback.
#[must_use]
pub fn parse_redirect_observation(observation: &serde_json::Value) -> Option<RedirectFinding> {
    let at_load = observation.get("at_load")?;
    let after = observation.get("after")?;
    let href_at_load = at_load.get("href")?.as_str()?;
    let href_after = after.get("href")?.as_str()?;
    let interacted = after
        .get("interacted")
        .and_then(serde_json::Value::as_bool)
        .unwrap_or(false);

    // Timers registered during load whose callback mentions a navigation.
    let suspect: Vec<String> = at_load
        .get("log")
        .and_then(serde_json::Value::as_array)
        .map(|entries| {
            entries
                .iter()
                .filter_map(|entry| {
                    let kind = entry.get("kind")?.as_str()?;
                    let source = entry.get("src").and_then(serde_json::Value::as_str)?;
                    if !matches!(kind, "setTimeout" | "setInterval")
                        || !looks_like_navigation(source)
                    {
                        return None;
                    }
                    let delay = entry
                        .get("ms")
                        .and_then(serde_json::Value::as_u64)
                        .unwrap_or(0);
                    Some(format!("{kind}({delay} ms)"))
                })
                .collect()
        })
        .unwrap_or_default();
    let direct: Vec<String> = at_load
        .get("log")
        .and_then(serde_json::Value::as_array)
        .map(|entries| {
            entries
                .iter()
                .filter_map(|entry| {
                    let kind = entry.get("kind")?.as_str()?;
                    kind.starts_with("location.").then(|| {
                        let url = entry
                            .get("url")
                            .and_then(serde_json::Value::as_str)
                            .unwrap_or("?");
                        format!("{kind}({url}) pendant le chargement")
                    })
                })
                .collect()
        })
        .unwrap_or_default();

    let moved = without_fragment(href_at_load) != without_fragment(href_after)
        || at_load
            .get("time_origin")
            .and_then(serde_json::Value::as_f64)
            != after.get("time_origin").and_then(serde_json::Value::as_f64);
    if moved && !interacted {
        let trace = direct
            .iter()
            .chain(suspect.iter())
            .cloned()
            .collect::<Vec<_>>();
        let trace = if trace.is_empty() {
            "appelant non identifié".to_string()
        } else {
            trace.join(", ")
        };
        return Some(RedirectFinding {
            status: PartialProbeStatus::NeedsReview,
            details: format!(
                "navigation sans action de l'utilisateur: {href_at_load} → {href_after} en moins de {} s ({trace})",
                REDIRECT_OBSERVATION_MS / 1000
            ),
        });
    }
    // Test 1 also covers refreshes by embedded content (`object`, `embed`, `svg`, `canvas`):
    // what happens inside it is not observable here, so its mere presence is a `review` hint.
    let embedded: Vec<String> = at_load
        .get("embedded")
        .and_then(serde_json::Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(|v| v.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default();
    if direct.is_empty() && suspect.is_empty() && !embedded.is_empty() {
        let mut counts: std::collections::BTreeMap<&str, usize> = std::collections::BTreeMap::new();
        for tag in &embedded {
            *counts.entry(tag.as_str()).or_default() += 1;
        }
        let list = counts
            .iter()
            .map(|(tag, n)| format!("{tag} ×{n}"))
            .collect::<Vec<_>>()
            .join(", ");
        return Some(RedirectFinding {
            status: PartialProbeStatus::NeedsReview,
            details: format!(
                "contenu intégré pouvant se rafraîchir seul, non observable ici: {list}"
            ),
        });
    }
    if !direct.is_empty() || !suspect.is_empty() {
        let trace = direct
            .iter()
            .chain(suspect.iter())
            .cloned()
            .collect::<Vec<_>>();
        return Some(RedirectFinding {
            status: PartialProbeStatus::NeedsReview,
            details: format!(
                "minuteur ou appel de navigation suspect sans redirection observée dans la fenêtre de {} s: {}",
                REDIRECT_OBSERVATION_MS / 1000,
                trace.join(", ")
            ),
        });
    }
    None
}

/// The 13.1 result in the shape the pipeline merges (same as the other gap-fix results).
#[must_use]
pub fn redirect_results(finding: Option<&RedirectFinding>) -> HashMap<String, CriterionResult> {
    let Some(finding) = finding else {
        return HashMap::new();
    };
    let result = CriterionResult {
        criterion_id: "13.1".to_string(),
        title: String::new(),
        classification: Classification::Deterministe,
        status: finding.status.into(),
        violations: vec![],
        confidence: None,
        raw_confidence: None,
        justification: Some(finding.details.clone()),
        source: "script-hook".to_string(),
        citations: vec![],
        considered_sources: vec![],
        tests: vec![],
        automated_verdict: None,
        verdict_basis: Vec::new(),
        evidence: Vec::new(),
        confidence_calibration_version: None,
        review_required: finding.status == PartialProbeStatus::NeedsReview,
        review_reason: None,
        verified_status: None,
        review_events: Vec::new(),
    };
    HashMap::from([("13.1".to_string(), result)])
}

/// 13.2 (issue #266): windows opened without any user action. `window.open` is wrapped
/// before the page's scripts run (Obscura 0.2.4 lets a hook replace it); every call is
/// recorded with whether a real interaction had happened. `target="_blank"` on a link is
/// not an automatic opening and is never reported: only script calls are seen here.
pub const POPUP_HOOK: &str = r#"
(() => {
  const log = [];
  const state = { log, interacted: false };
  window.__rgaa = state;
  for (const t of ['click', 'keydown', 'pointerdown', 'touchstart', 'mousedown']) {
    try { document.addEventListener(t, () => { state.interacted = true; }, true); } catch (e) {}
  }
  const rec = (kind, detail) => log.push(Object.assign({ kind, interacted: state.interacted, t: Date.now() }, detail));
  const src = fn => typeof fn === 'function'
    ? Function.prototype.toString.call(fn).slice(0, 300)
    : String(fn).slice(0, 300);
  try {
    const originalOpen = window.open;
    window.open = function (url, target, ...rest) {
      const name = target == null || target === '' ? '_blank' : String(target);
      rec('window.open', { url: String(url), target: name });
      if (['_self', '_parent', '_top'].includes(name)) return originalOpen.call(this, url, target, ...rest);
      return null;
    };
  } catch (e) {}
  const wt = window.setTimeout;
  window.setTimeout = function (fn, ms, ...rest) { rec('setTimeout', { ms: Number(ms) || 0, src: src(fn) }); return wt.call(this, fn, ms, ...rest); };
})();
"#;

/// Outcome of the popup probe for 13.2 (same shape as [`RedirectFinding`]).
#[must_use]
pub fn parse_popup_observation(observation: &serde_json::Value) -> Option<RedirectFinding> {
    let after = observation.get("after")?;
    let entries = after.get("log")?.as_array()?;
    let opened: Vec<String> = entries
        .iter()
        .filter(|e| e.get("kind").and_then(serde_json::Value::as_str) == Some("window.open"))
        .filter(|e| e.get("interacted").and_then(serde_json::Value::as_bool) == Some(false))
        .filter(|e| {
            !matches!(
                e.get("target").and_then(serde_json::Value::as_str),
                Some("_self" | "_parent" | "_top")
            )
        })
        .map(|e| {
            format!(
                "window.open({})",
                e.get("url")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("?")
            )
        })
        .collect();
    if !opened.is_empty() {
        return Some(RedirectFinding {
            status: PartialProbeStatus::Fail,
            details: format!(
                "fenêtre ouverte sans action de l'utilisateur en moins de {} s: {}",
                REDIRECT_OBSERVATION_MS / 1000,
                opened.join(", ")
            ),
        });
    }
    // A timer that mentions window.open but has not fired in the window: deferred opening.
    let deferred: Vec<String> = entries
        .iter()
        .filter(|e| e.get("kind").and_then(serde_json::Value::as_str) == Some("setTimeout"))
        .filter(|e| {
            e.get("src")
                .and_then(serde_json::Value::as_str)
                .is_some_and(|s| s.contains("window.open") || s.contains(".open("))
        })
        .map(|e| {
            format!(
                "setTimeout({} ms)",
                e.get("ms").and_then(serde_json::Value::as_u64).unwrap_or(0)
            )
        })
        .collect();
    (!deferred.is_empty()).then(|| RedirectFinding {
        status: PartialProbeStatus::NeedsReview,
        details: format!(
            "ouverture de fenêtre différée suspecte, non survenue dans la fenêtre de {} s: {}",
            REDIRECT_OBSERVATION_MS / 1000,
            deferred.join(", ")
        ),
    })
}

/// The 13.2 result in the shape the pipeline merges.
#[must_use]
pub fn popup_results(finding: Option<&RedirectFinding>) -> HashMap<String, CriterionResult> {
    let mut map = redirect_results(finding);
    if let Some(mut result) = map.remove("13.1") {
        result.criterion_id = "13.2".to_string();
        map.insert("13.2".to_string(), result);
    }
    map
}

/// How long listener registration is observed (listeners are installed at load or on
/// `DOMContentLoaded`; no interaction is simulated).
pub const LISTENER_OBSERVATION_MS: u64 = 1_500;

/// Listener inventory (issue #272): wraps `addEventListener` before any page script. Obscura
/// 0.2.4 gives `window`, `document` and each prototype their own implementation, so all of
/// them are wrapped, with a re-entrancy guard so a call delegated from one layer to the next
/// is logged once. Sensor constructors are recorded too.
pub const LISTENER_HOOK: &str = r#"
(() => {
  const log = [];
  window.__rgaa = { log };
  let busy = false;
  const describe = t => t === window ? 'window' : t === document ? 'document'
    : (t && t.tagName ? t.tagName.toLowerCase() + (t.id ? '#' + t.id : '') : String(t));
  const wrap = obj => {
    try {
      if (!obj || typeof obj.addEventListener !== 'function') return;
      const o = obj.addEventListener;
      obj.addEventListener = function (type, fn, opts) {
        if (busy) return o.call(this, type, fn, opts);
        busy = true;
        try { log.push({ type: String(type), target: describe(this) }); return o.call(this, type, fn, opts); }
        finally { busy = false; }
      };
    } catch (e) {}
  };
  wrap(window); wrap(document);
  for (const n of ['EventTarget', 'Node', 'Element', 'HTMLElement']) {
    try { wrap(window[n] && window[n].prototype); } catch (e) {}
  }
  for (const name of ['Accelerometer', 'Gyroscope', 'LinearAccelerationSensor', 'AbsoluteOrientationSensor']) {
    try {
      const C = window[name];
      if (typeof C === 'function') {
        window[name] = function (...a) { log.push({ type: 'sensor:' + name, target: 'window' }); return Reflect.construct(C, a, new.target || window[name]); };
        window[name].prototype = C.prototype;
      }
    } catch (e) {}
  }
})();
"#;

/// Read once, after the short observation window.
pub const LISTENER_READ: &str = r#"
JSON.stringify({
  log: (window.__rgaa && window.__rgaa.log) || [],
  accesskeys: Array.from(document.querySelectorAll('[accesskey]')).map(e =>
    e.tagName.toLowerCase() + (e.id ? '#' + e.id : '') + '[' + e.getAttribute('accesskey') + ']')
})
"#;

fn listener_hints(observation: &serde_json::Value) -> Vec<(&'static str, String)> {
    let after = observation.get("after").unwrap_or(observation);
    let entries: Vec<(String, String)> = after
        .get("log")
        .and_then(serde_json::Value::as_array)
        .map(|log| {
            log.iter()
                .filter_map(|e| {
                    Some((
                        e.get("type")?.as_str()?.to_string(),
                        e.get("target")?.as_str()?.to_string(),
                    ))
                })
                .collect()
        })
        .unwrap_or_default();
    let accesskeys: Vec<String> = after
        .get("accesskeys")
        .and_then(serde_json::Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(|v| v.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default();

    let list = |types: &[&str], global_only: bool| -> Vec<String> {
        let mut seen = std::collections::BTreeSet::new();
        entries
            .iter()
            .filter(|(t, target)| {
                types.iter().any(|x| t == x)
                    && (!global_only || target == "window" || target == "document")
            })
            .filter_map(|(t, target)| {
                let item = format!("{t} sur {target}");
                seen.insert(item.clone()).then_some(item)
            })
            .collect()
    };
    let mut hints = Vec::new();
    let mut keyboard = list(&["keydown", "keypress", "keyup"], true);
    keyboard.extend(accesskeys.iter().map(|a| format!("accesskey {a}")));
    if !keyboard.is_empty() {
        hints.push((
            "12.10",
            format!("raccourcis clavier possibles: {}", keyboard.join(", ")),
        ));
    }
    let gestures = list(
        &[
            "touchstart",
            "touchmove",
            "pointermove",
            "gesturestart",
            "gesturechange",
        ],
        false,
    );
    if !gestures.is_empty() {
        hints.push((
            "13.10",
            format!("gestes complexes possibles: {}", gestures.join(", ")),
        ));
    }
    let pointer = list(&["mousedown", "pointerdown", "touchstart"], false);
    if !pointer.is_empty() {
        hints.push((
            "13.11",
            format!(
                "action à l'appui (annulation à vérifier): {}",
                pointer.join(", ")
            ),
        ));
    }
    let motion = list(
        &[
            "devicemotion",
            "deviceorientation",
            "deviceorientationabsolute",
            "sensor:Accelerometer",
            "sensor:Gyroscope",
            "sensor:LinearAccelerationSensor",
            "sensor:AbsoluteOrientationSensor",
        ],
        false,
    );
    if !motion.is_empty() {
        hints.push((
            "13.12",
            format!("usage de capteurs de mouvement: {}", motion.join(", ")),
        ));
    }
    hints
}

/// Listener-inventory hints as criterion results: only `review`, never `fail` or `pass`;
/// a page with no matching listener yields no entry for that criterion.
#[must_use]
pub fn listener_results(observation: &serde_json::Value) -> HashMap<String, CriterionResult> {
    listener_hints(observation)
        .into_iter()
        .map(|(criterion, details)| {
            let finding = RedirectFinding {
                status: PartialProbeStatus::NeedsReview,
                details,
            };
            let mut map = redirect_results(Some(&finding));
            let mut result = map.remove("13.1").expect("redirect result");
            result.criterion_id = criterion.to_string();
            result.source = "script-hook".to_string();
            (criterion.to_string(), result)
        })
        .collect()
}

/// Viewports rendered for 13.9 (issue #268): portrait then landscape.
pub const ORIENTATION_VIEWPORTS: [(u32, u32); 2] = [(390, 844), (844, 390)];

/// Records `screen.orientation.lock(...)` calls. Obscura may expose no `screen.orientation`
/// at all, in which case a page's call would throw instead of being seen: a minimal shim is
/// installed so the call is observable either way.
pub const ORIENTATION_HOOK: &str = r#"
(() => {
  const lock = [];
  window.__rgaa = { lock };
  const unsupported = type => {
    lock.push(String(type));
    return Promise.reject(Object.assign(new Error('orientation lock unavailable'), { name: 'NotSupportedError' }));
  };
  try {
    const o = screen.orientation;
    if (o && typeof o.lock === 'function') {
      const originalLock = o.lock.bind(o);
      o.lock = function (type) { lock.push(String(type)); return originalLock(type); };
    } else {
      Object.defineProperty(screen, 'orientation', { configurable: true, value: { lock: unsupported, unlock() {}, type: 'portrait-primary', angle: 0 } });
    }
  } catch (e) {
    try { Object.defineProperty(screen, 'orientation', { configurable: true, value: { lock: unsupported, unlock() {} } }); } catch (e2) {}
  }
})();
"#;

/// Visible text and landmarks for one viewport.
pub const ORIENTATION_READ: &str = r#"
(() => {
  const visible = e => {
    const r = e.getBoundingClientRect();
    const c = getComputedStyle(e);
    return r.width > 0 && r.height > 0 && c.visibility !== 'hidden' && c.display !== 'none';
  };
  const texts = new Set();
  for (const e of document.body.querySelectorAll('*')) {
    if (['SCRIPT', 'STYLE', 'NOSCRIPT'].includes(e.tagName)) continue;
    const own = Array.from(e.childNodes).filter(n => n.nodeType === 3).map(n => n.textContent).join(' ')
      .replace(/\s+/g, ' ').trim().toLowerCase();
    if (own && visible(e)) texts.add(own);
  }
  const landmarks = Array.from(document.querySelectorAll('main, nav, header, footer, aside, [role=main], [role=navigation]'))
    .filter(visible).map(e => e.tagName.toLowerCase());
  return JSON.stringify({
    w: innerWidth, h: innerHeight,
    landscape: matchMedia('(orientation: landscape)').matches,
    texts: Array.from(texts), landmarks,
    lock: (window.__rgaa && window.__rgaa.lock) || []
  });
})()
"#;

fn rotate_message<'a>(texts: &[&'a str]) -> Option<&'a str> {
    texts.iter().copied().find(|t| {
        let rotate = ["tournez", "pivotez", "rotate", "retournez"]
            .iter()
            .any(|k| t.contains(k));
        let device = [
            "appareil",
            "téléphone",
            "écran",
            "device",
            "phone",
            "screen",
            "paysage",
            "portrait",
            "landscape",
        ]
        .iter()
        .any(|k| t.contains(k));
        rotate && device
    })
}

const MAX_ORIENTATION_TEXTS: usize = 8_192;
const MAX_ORIENTATION_TEXT_BYTES: usize = 16 * 1024;
// Locks are short enum names. Bound them separately because they are joined in the verdict.
const MAX_ORIENTATION_LOCKS: usize = 64;
const MAX_ORIENTATION_LOCK_BYTES: usize = 256;

fn bounded_orientation_strings<'a>(
    snapshot: &'a serde_json::Value,
    key: &str,
    max_entries: usize,
    max_string_bytes: usize,
) -> Option<Vec<&'a str>> {
    let Some(values) = snapshot.get(key).and_then(serde_json::Value::as_array) else {
        return Some(Vec::new());
    };
    if values.len() > max_entries {
        return None;
    }
    values
        .iter()
        .filter_map(serde_json::Value::as_str)
        .map(|text| (text.len() <= max_string_bytes).then_some(text))
        .collect()
}

/// Verdict for 13.9 from the snapshots taken at `ORIENTATION_VIEWPORTS` (portrait, landscape).
/// Restrictive locks and one-sided rotation messages can fail. Text differences need review
/// because markup can split the same content differently across layouts. Never passes.
/// Returns `None` when there is no finding or an observation exceeds the probe limits,
/// leaving the criterion to its fallback.
#[must_use]
pub fn parse_orientation_observation(snapshots: &[serde_json::Value]) -> Option<RedirectFinding> {
    let [portrait, landscape] = snapshots else {
        return None;
    };
    let texts = |snapshot| {
        bounded_orientation_strings(
            snapshot,
            "texts",
            MAX_ORIENTATION_TEXTS,
            MAX_ORIENTATION_TEXT_BYTES,
        )
    };
    let (p_texts, l_texts) = (texts(portrait)?, texts(landscape)?);
    let mut locks = bounded_orientation_strings(
        landscape,
        "lock",
        MAX_ORIENTATION_LOCKS,
        MAX_ORIENTATION_LOCK_BYTES,
    )?;
    locks.retain(|&lock| lock != "any");
    if !locks.is_empty() {
        return Some(RedirectFinding {
            status: if locks.contains(&"natural") {
                PartialProbeStatus::NeedsReview
            } else {
                PartialProbeStatus::Fail
            },
            details: format!(
                "verrouillage de l'orientation: screen.orientation.lock({})",
                locks.join(", ")
            ),
        });
    }
    for (label, shown, other) in [
        ("paysage", &l_texts, &p_texts),
        ("portrait", &p_texts, &l_texts),
    ] {
        if let Some(message) = rotate_message(shown) {
            if rotate_message(other).is_none() {
                return Some(RedirectFinding {
                    status: PartialProbeStatus::Fail,
                    details: format!("message de rotation affiché en {label}: « {message} »"),
                });
            }
        }
    }
    let mut review = Vec::new();
    // Use sets for membership only: keep the source order and counts in the diagnostics.
    let p_members: HashSet<_> = p_texts.iter().copied().collect();
    let l_members: HashSet<_> = l_texts.iter().copied().collect();
    for (label, from, to) in [
        ("paysage", &p_texts, &l_members),
        ("portrait", &l_texts, &p_members),
    ] {
        let mut lost = 0;
        let mut sample = Vec::new();
        for &text in from.iter().filter(|&text| !to.contains(text)) {
            lost += 1;
            if sample.len() < 3 {
                sample.push(text);
            }
        }
        if lost == 0 {
            continue;
        }
        let detail = format!(
            "{} texte(s) sur {} absent(s) en {label}: {}",
            lost,
            from.len(),
            sample.join(" | ")
        );
        if lost * 2 >= from.len() {
            return Some(RedirectFinding {
                status: PartialProbeStatus::NeedsReview,
                details: format!("contenu masqué: {detail}"),
            });
        }
        review.push(detail);
    }
    (!review.is_empty()).then(|| RedirectFinding {
        status: PartialProbeStatus::NeedsReview,
        details: format!(
            "différence de contenu entre orientations (présentation ?): {}",
            review.join("; ")
        ),
    })
}

/// The 13.9 result in the shape the pipeline merges.
#[must_use]
pub fn orientation_results(finding: Option<&RedirectFinding>) -> HashMap<String, CriterionResult> {
    let mut map = redirect_results(finding);
    if let Some(mut result) = map.remove("13.1") {
        result.criterion_id = "13.9".to_string();
        map.insert("13.9".to_string(), result);
    }
    map
}

/// 10.11 (#802): reflow. The page is re-rendered at 320×256 CSS px
/// (`Emulation.setDeviceMetricsOverride`) and horizontal overflow is measured there, not at
/// the audit viewport (the old snippet compared to a hardcoded 320 without resizing).
pub const REFLOW_VIEWPORTS: [(u32, u32); 1] = [(320, 256)];

/// Inner viewport width, available document width, scroll width and visible elements whose
/// right edge passes the available width. `exempt` marks content RGAA allows to scroll in
/// two dimensions or a wrapper that may be overflowing because of that content.
pub const REFLOW_READ: &str = r#"
(() => {
  const root = document.documentElement;
  const w = root.clientWidth;
  const iw = window.innerWidth;
  // Horizontal progression belongs to 10.11.2.
  if ([root, document.body].some(e => /^(vertical|sideways)-/.test(getComputedStyle(e).writingMode))) {
    return JSON.stringify({ iw, horizontalReading: true });
  }
  const EXEMPT = 'table, pre, code, canvas, video, iframe, svg, map, img[usemap], [role=application]';
  const offenders = [];
  // Body overflow propagates to the viewport when the root has visible overflow.
  const viewportBody = getComputedStyle(root).overflowX === 'visible';
  // The viewport scrolls toward the root's inline end: leftward on RTL pages. The other side
  // is unscrollable (an LTR skip link at left:-9999px causes no scroll).
  const rtl = getComputedStyle(root).direction === 'rtl';
  const inside = r => rtl ? r.left >= -1 : r.right <= w + 1;
  // The rectangle that overflows the page: the element's box, or else one of its own text
  // runs (a long unbroken word or a nowrap line overflows a block that itself fits).
  // Obscura 0.2.4 does not overflow text runs, so this path is checked on headless Chromium.
  function overflowRect(e) {
    const style = getComputedStyle(e);
    if (style.visibility !== 'visible') return null;
    let r = e.getBoundingClientRect();
    if (r.width === 0 || r.height === 0) return null;
    if (inside(r)) {
      if (style.overflowX !== 'visible') return null;
      r = null;
      for (const n of e.childNodes) {
        if (n.nodeType !== 3 || !n.data.trim()) continue;
        const range = document.createRange();
        range.selectNodeContents(n);
        const t = range.getBoundingClientRect();
        if (t.width > 0 && !inside(t)) { r = t; break; }
      }
      if (!r) return null;
    }
    for (let ancestor = e.parentElement; ancestor && ancestor !== root; ancestor = ancestor.parentElement) {
      if (ancestor === document.body && viewportBody) break;
      if (getComputedStyle(ancestor).overflowX !== 'visible' &&
          inside(ancestor.getBoundingClientRect())) return null;
    }
    return r;
  }
  const exemptAncestors = new WeakSet();
  for (const e of document.body.querySelectorAll(EXEMPT)) {
    let edge = overflowRect(e);
    if (!edge) continue;
    exemptAncestors.add(e);
    // Only wrappers sized by the exempt content inherit it: a wider ancestor overflows on its own.
    for (let ancestor = e.parentElement; ancestor; ancestor = ancestor.parentElement) {
      const s = getComputedStyle(ancestor);
      // A clipping ancestor is not sized by what it clips.
      if (s.overflowX !== 'visible') break;
      const r = ancestor.getBoundingClientRect();
      if (rtl ? r.left + parseFloat(s.paddingLeft) + parseFloat(s.borderLeftWidth) < edge.left - 1
              : r.right - parseFloat(s.paddingRight) - parseFloat(s.borderRightWidth) > edge.right + 1) break;
      exemptAncestors.add(ancestor);
      edge = r;
    }
  }
  let exemptCount = 0;
  let ordinaryCount = 0;
  let minLeft = 0;
  for (const e of document.body.querySelectorAll('*')) {
    const r = overflowRect(e);
    if (!r) continue;
    minLeft = Math.min(minLeft, r.left);
    const exempt = !!e.closest(EXEMPT) || exemptAncestors.has(e);
    if (exempt ? exemptCount >= 50 : ordinaryCount >= 50) continue;
    offenders.push({
      el: e.tagName.toLowerCase() + (e.id ? '#' + e.id : ''),
      exempt
    });
    if (exempt) exemptCount++; else ordinaryCount++;
    if (exemptCount >= 50 && ordinaryCount >= 50) break;
  }
  // Obscura 0.2.4 leaves leftward RTL overflow out of scrollWidth (and lays RTL blocks out
  // left-to-right, so no rendered fixture covers RTL; checked on headless Chromium instead).
  const sw = rtl ? Math.max(root.scrollWidth, Math.ceil(w - minLeft)) : root.scrollWidth;
  return JSON.stringify({ iw, w, sw, offenders });
})()
"#;

/// Verdict for 10.11 from the snapshot at `REFLOW_VIEWPORTS`. Horizontal scroll caused by
/// ordinary content fails; scroll caused only by tables, code, media or maps is review (the
/// two-dimensional exemption needs a human). Never passes: silence does not prove test 10.11.2
/// (horizontal-reading pages) nor content loss hidden by `overflow: hidden`.
/// `None` when the override did not take (`innerWidth` ≠ 320) or nothing overflows.
#[must_use]
pub fn parse_reflow_observation(snapshots: &[serde_json::Value]) -> Option<RedirectFinding> {
    let [snapshot] = snapshots else {
        return None;
    };
    if snapshot["horizontalReading"] == true {
        return None;
    }
    let iw = snapshot.get("iw").and_then(serde_json::Value::as_u64)?;
    let w = snapshot.get("w").and_then(serde_json::Value::as_u64)?;
    let sw = snapshot.get("sw").and_then(serde_json::Value::as_u64)?;
    if iw != u64::from(REFLOW_VIEWPORTS[0].0) || sw <= w + 1 {
        return None;
    }
    let offenders = snapshot.get("offenders")?.as_array()?;
    let (exempt, ordinary): (Vec<_>, Vec<_>) = offenders
        .iter()
        .filter_map(|o| {
            let el = o.get("el")?.as_str()?;
            let exempt = o.get("exempt")?.as_bool()?;
            // Keep page-controlled IDs out of evidence shared with the model.
            Some((el.split_once('#').map_or(el, |(tag, _)| tag), exempt))
        })
        .partition(|(_, exempt)| *exempt);
    let sample = |list: &[(&str, bool)]| {
        list.iter()
            .take(3)
            .map(|(el, _)| *el)
            .collect::<Vec<_>>()
            .join(", ")
    };
    Some(if ordinary.is_empty() {
        RedirectFinding {
            status: PartialProbeStatus::NeedsReview,
            details: format!(
                "défilement horizontal à 320 px ({sw} px) sans élément ordinaire en cause ; \
                 contenu possiblement exempté (tableau, code, média) : {}",
                if exempt.is_empty() {
                    "non identifié".to_string()
                } else {
                    sample(&exempt)
                }
            ),
        }
    } else {
        RedirectFinding {
            status: PartialProbeStatus::Fail,
            details: format!(
                "défilement horizontal à 320 px : la page mesure {sw} px de large ; éléments en \
                 débordement : {}",
                sample(&ordinary)
            ),
        }
    })
}

/// The 10.11 result in the shape the pipeline merges.
#[must_use]
pub fn reflow_results(finding: Option<&RedirectFinding>) -> HashMap<String, CriterionResult> {
    let Some(finding) = finding else {
        return HashMap::new();
    };
    let mut map = redirect_results(Some(finding));
    if let Some(mut result) = map.remove("13.1") {
        result.criterion_id = "10.11".to_string();
        result.source = "automated".to_string();
        result.tests = vec![TestOutcome {
            test_key: "1".to_string(),
            status: finding.status.into(),
            source: "automated".to_string(),
            evidence: Some(finding.details.clone()),
        }];
        map.insert("10.11".to_string(), result);
    }
    map
}

/// 13.8 (issue #267): automatic movement by script. A `MutationObserver` started at
/// `DOMContentLoaded` counts DOM changes with no interaction; the bridge reads it at load
/// and again after the observation window, and only the **difference** counts (the page's
/// own start-up work is not motion).
///
/// Capability gap, stated rather than worked around: on Obscura 0.2.4 `document.getAnimations()`
/// exists but returns no animation for a running CSS `infinite` animation, and `getComputedStyle`
/// reports empty `animation-*` properties. CSS animations are therefore **not** detected here;
/// `blink`/`marquee` stay with the axe rules. Canvas/WebGL motion is undetectable.
pub const MOTION_HOOK: &str = r#"
(() => {
  const state = { n: 0, targets: {}, interacted: false };
  window.__rgaa = state;
  for (const t of ['click', 'keydown', 'pointerdown', 'touchstart', 'mousedown']) {
    try { document.addEventListener(t, () => { state.interacted = true; }, true); } catch (e) {}
  }
  const label = n => {
    const e = n && n.nodeType === 1 ? n : (n && n.parentElement);
    return e ? e.tagName.toLowerCase() + (e.id ? '#' + e.id : '') : 'node';
  };
  const start = () => {
    try {
      const mo = new MutationObserver(list => {
        for (const m of list) {
          state.n++;
          const k = label(m.target);
          const now = Date.now();
          const target = state.targets[k] || (state.targets[k] = { n: 0, first: now, last: now });
          target.n++;
          target.last = now;
        }
      });
      mo.observe(document.documentElement, { subtree: true, childList: true, characterData: true, attributes: true });
    } catch (e) {}
  };
  if (document.readyState === 'loading') document.addEventListener('DOMContentLoaded', start); else start();
})();
"#;

/// Snapshot: mutation counters and the pause/stop controls found in the page.
pub const MOTION_READ: &str = r#"
(() => {
  const st = window.__rgaa || { n: 0, targets: {} };
  const name = e => ((e.getAttribute('aria-label') || '') + ' ' + (e.textContent || '') + ' ' + (e.getAttribute('title') || '')).replace(/\s+/g, ' ').trim();
  const controls = Array.from(document.querySelectorAll('button, [role=button], a, input[type=button], input[type=submit]'))
    .map(name).filter(n => /\b(pause|stop|arr[êe]t|arr[êe]ter|suspendre|freeze|mettre en pause)\b/i.test(n));
  const loaders = Array.from(document.querySelectorAll('[role=progressbar], [role=status], [aria-busy=true], [class*=spin], [class*=load], [id*=spin], [id*=load]'))
    .map(e => e.tagName.toLowerCase() + (e.id ? '#' + e.id : ''));
  return JSON.stringify({ n: st.n, targets: st.targets, snapshot: Date.now(), interacted: !!st.interacted, controls, loaders });
})()
"#;

/// Minimum number of DOM changes during the window to call it movement (one-off updates —
/// a late-loaded widget — are not).
const MOTION_MIN_MUTATIONS: u64 = 3;

/// A failure needs more than five seconds of observed motion on a target without a control.
/// Missing timing data stays `review`, never a fail or pass; `None` means no motion was seen.
#[must_use]
pub fn parse_motion_observation(observation: &serde_json::Value) -> Option<RedirectFinding> {
    let at_load = observation.get("at_load")?;
    let after = observation.get("after")?;
    let target_count = |v: &serde_json::Value| {
        v.get("targets")
            .and_then(serde_json::Value::as_object)
            .map_or(0, serde_json::Map::len)
    };
    let loader_labels = after.get("loaders").and_then(serde_json::Value::as_array);
    if target_count(at_load) > MAX_MOTION_ENTRIES
        || target_count(after) > MAX_MOTION_ENTRIES
        || loader_labels.is_some_and(|labels| labels.len() > MAX_MOTION_ENTRIES)
    {
        return Some(RedirectFinding {
            status: PartialProbeStatus::NeedsReview,
            details: "observation du mouvement trop volumineuse pour être analysée".to_string(),
        });
    }
    let count = |v: &serde_json::Value| v.get("n").and_then(serde_json::Value::as_u64).unwrap_or(0);
    let delta = count(after).saturating_sub(count(at_load));
    if delta < MOTION_MIN_MUTATIONS {
        return None;
    }
    let targets = |v: &serde_json::Value|
        -> std::collections::BTreeMap<String, (u64, Option<u64>, Option<u64>)> {
        v.get("targets")
            .and_then(serde_json::Value::as_object)
            .map(|o| {
                o.iter()
                    .filter_map(|(k, target)| {
                        let count = target.get("n").and_then(serde_json::Value::as_u64)?;
                        let first = target.get("first").and_then(serde_json::Value::as_u64);
                        let last = target.get("last").and_then(serde_json::Value::as_u64);
                        Some((k.clone(), (count, first, last)))
                    })
                    .collect()
            })
            .unwrap_or_default()
    };
    let (before_t, after_t) = (targets(at_load), targets(after));
    let mut moving: Vec<(String, u64)> = after_t
        .iter()
        .map(|(k, (n, _, _))| {
            (
                k.clone(),
                n.saturating_sub(before_t.get(k).map_or(0, |(count, _, _)| *count)),
            )
        })
        .filter(|(_, n)| *n >= 2)
        .collect();
    moving.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    if moving.is_empty() {
        return None;
    }
    let trace = moving
        .iter()
        .take(3)
        .map(|(k, n)| format!("{k} ({n} mutations)"))
        .collect::<Vec<_>>()
        .join(", ");
    let controls = after
        .get("controls")
        .and_then(serde_json::Value::as_array)
        .map_or(0, Vec::len);
    let loaders: HashSet<&str> = loader_labels
        .into_iter()
        .flatten()
        .filter_map(serde_json::Value::as_str)
        .collect();
    let all_on_loaders = moving.iter().all(|(k, _)| loaders.contains(k.as_str()));
    let started = at_load.get("snapshot").and_then(serde_json::Value::as_u64);
    let sustained = started.is_some_and(|started| {
        moving.iter().any(|(key, _)| {
            after_t.get(key).is_some_and(|(_, first, last)| {
                (*first)
                    .zip(*last)
                    .is_some_and(|(first, last)| last.saturating_sub(first.max(started)) > 5_000)
            })
        })
    });
    let window = format!(
        "{} mutations en {} s sans interaction",
        delta,
        MOTION_OBSERVATION_MS / 1000
    );
    if all_on_loaders {
        return Some(RedirectFinding {
            status: PartialProbeStatus::NeedsReview,
            details: format!("mouvement sur un indicateur de chargement (caractère essentiel à confirmer): {trace}; {window}"),
        });
    }
    if controls > 0 || !sustained {
        return Some(RedirectFinding {
            status: PartialProbeStatus::NeedsReview,
            details: format!("mouvement automatique avec {controls} contrôle(s) pause/stop repéré(s) (efficacité à vérifier): {trace}; {window}"),
        });
    }
    Some(RedirectFinding {
        status: PartialProbeStatus::Fail,
        details: format!("mouvement automatique sans contrôle pause/stop: {trace}; {window}"),
    })
}

/// The 13.8 result in the shape the pipeline merges.
#[must_use]
pub fn motion_results(finding: Option<&RedirectFinding>) -> HashMap<String, CriterionResult> {
    results_for("13.8", finding)
}

/// 13.7 flashes in media (#273): same result shape, the finding comes from `rgaa-obscura`.
#[must_use]
pub fn flash_results(finding: Option<&RedirectFinding>) -> HashMap<String, CriterionResult> {
    results_for("13.7", finding)
}

/// 12.9 asynchronous refocus traps (#802): how long the page is left to run the sweep.
/// The sweep's own budget ([`REFOCUS_HOOK`]) stays under it so the result is ready.
pub const REFOCUS_OBSERVATION_MS: u64 = 4_000;

/// 12.9 (#802): traps built by refocusing asynchronously (`blur` → `setTimeout(focus)`),
/// which the synchronous `keydown` sweep cannot see. After `load`, each focusable gets
/// focus, then focus moves to the next focusable in document order (what Tab would
/// reach) and, failing that, to the previous one; after a short wait the page has had
/// time to pull focus back. A move counts only if focus really left (a hidden or inert
/// destination is skipped). Only when both moves return to the element, and leaving
/// after Escape still does, is it a trap — a modal that cycles focus inside itself, or closes on
/// Escape, is not. Obscura 0.2.4 fires `blur`/`focusout` on `focus()` and runs timers
/// (measured for #802). The run is capped by time and by number of candidates.
pub const REFOCUS_HOOK: &str = r#"
(() => {
  if (window !== window.top) return;
  const state = window.__rgaaRefocus = { done: false, candidates: 0, traps: [] };
  const SEL = 'a[href], button, input:not([type=hidden]), select, textarea, summary, [tabindex], [contenteditable=""], [contenteditable=true]';
  const name = e => e.tagName.toLowerCase() + (e.id ? '#' + e.id : '');
  const wait = ms => new Promise(r => setTimeout(r, ms));
  const run = async () => {
    const deadline = Date.now() + 3000;
    const all = [...document.querySelectorAll(SEL)].filter(e => !e.disabled && e.tabIndex >= 0);
    // Only a real departure counts: a destination whose focus() is a no-op (hidden,
    // inert) is skipped, and when none takes focus the element is not evidence.
    const pulledBack = async (e, dests) => {
      e.focus();
      if (document.activeElement !== e) return false;
      const to = dests.find(o => { o.focus(); return document.activeElement !== e; });
      if (!to) return false;
      await wait(100);
      return document.activeElement === e;
    };
    for (let i = 0; i < all.length && i < 40 && Date.now() < deadline; i++) {
      const e = all[i];
      if (!document.contains(e)) continue;
      state.candidates++;
      const others = all.filter(o => o !== e && !e.contains(o) && document.contains(o));
      const after = others.filter(o => e.compareDocumentPosition(o) & Node.DOCUMENT_POSITION_FOLLOWING);
      const before = others.filter(o => e.compareDocumentPosition(o) & Node.DOCUMENT_POSITION_PRECEDING);
      const next = after.concat(before), prev = before.reverse().concat(after.reverse());
      if (!(await pulledBack(e, next)) || !(await pulledBack(e, prev))) continue;
      e.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true }));
      await wait(100);
      // Escape may release the trap without moving focus: try leaving once more.
      if (document.contains(e) && (await pulledBack(e, next))) state.traps.push(name(e));
    }
    state.done = true;
  };
  addEventListener('load', () => setTimeout(() => { run().catch(() => { state.done = true; }); }, 50));
})();
"#;

/// Read once the sweep has had [`REFOCUS_OBSERVATION_MS`] to run.
pub const REFOCUS_READ: &str =
    "JSON.stringify(window.__rgaaRefocus || { done: false, candidates: 0, traps: [] })";

/// Turn the bridge's `{"at_load": .., "after": ..}` into a 12.9 finding. Only a trap is
/// reported (`Fail`); silence, or a sweep that did not finish, keeps the other 12.9
/// mechanisms and the fallback — never evidence of conformance.
#[must_use]
pub fn parse_refocus_observation(observation: &serde_json::Value) -> Option<RedirectFinding> {
    let traps: Vec<&str> = observation
        .pointer("/after/traps")?
        .as_array()?
        .iter()
        .filter_map(serde_json::Value::as_str)
        .collect();
    (!traps.is_empty()).then(|| RedirectFinding {
        status: PartialProbeStatus::Fail,
        details: format!(
            "le focus est ramené de façon asynchrone, sans sortie par Tab, Maj+Tab ou Échap, sur : {}",
            traps.iter().take(5).copied().collect::<Vec<_>>().join(", ")
        ),
    })
}

/// The 12.9 refocus result in the shape the pipeline merges.
#[must_use]
pub fn refocus_results(finding: Option<&RedirectFinding>) -> HashMap<String, CriterionResult> {
    results_for("12.9", finding)
}

fn results_for(
    criterion_id: &str,
    finding: Option<&RedirectFinding>,
) -> HashMap<String, CriterionResult> {
    let mut map = redirect_results(finding);
    if let Some(mut result) = map.remove("13.1") {
        result.criterion_id = criterion_id.to_string();
        map.insert(criterion_id.to_string(), result);
    }
    map
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn snapshot(href: &str, log: serde_json::Value) -> serde_json::Value {
        json!({"href": href, "interacted": false, "log": log})
    }

    #[test]
    fn an_uncontrolled_redirect_is_review_when_stop_controls_are_unobserved() {
        let observation = json!({
            "at_load": snapshot("http://x/r1.html", json!([
                {"kind": "setTimeout", "ms": 1500, "src": "function(){ location.replace('/t.html'); }"}
            ])),
            "after": snapshot("http://x/t.html", json!([])),
        });
        let finding = parse_redirect_observation(&observation).expect("finding");
        assert_eq!(finding.status, PartialProbeStatus::NeedsReview);
        assert!(
            finding.details.contains("setTimeout(1500 ms)"),
            "{}",
            finding.details
        );
        assert!(finding.details.contains("http://x/t.html"));
    }

    #[test]
    fn a_carousel_timer_is_not_a_redirection() {
        let observation = json!({
            "at_load": snapshot("http://x/r3.html", json!([
                {"kind": "setInterval", "ms": 1000, "src": "function(){ n=(n%3)+1; el.textContent=n; }"}
            ])),
            "after": snapshot("http://x/r3.html", json!([])),
        });
        assert_eq!(parse_redirect_observation(&observation), None);
    }

    #[test]
    fn a_navigation_timer_that_has_not_fired_in_the_window_is_review() {
        let observation = json!({
            "at_load": snapshot("http://x/slow.html", json!([
                {"kind": "setTimeout", "ms": 30000, "src": "() => { window.location.href = '/next'; }"}
            ])),
            "after": snapshot("http://x/slow.html", json!([])),
        });
        let finding = parse_redirect_observation(&observation).expect("finding");
        assert_eq!(finding.status, PartialProbeStatus::NeedsReview);
    }

    #[test]
    fn a_fragment_change_alone_is_not_a_redirect_and_static_pages_are_silent() {
        let observation = json!({
            "at_load": snapshot("http://x/p.html", json!([])),
            "after": snapshot("http://x/p.html#top", json!([])),
        });
        assert_eq!(parse_redirect_observation(&observation), None);
        assert!(redirect_results(None).is_empty());
    }

    #[test]
    fn same_url_reload_changes_time_origin_and_is_reported_for_review() {
        let mut before = snapshot("http://x/reload.html", json!([]));
        before["time_origin"] = json!(1_000.0);
        let mut after = snapshot("http://x/reload.html", json!([]));
        after["time_origin"] = json!(7_000.0);
        let finding = parse_redirect_observation(&json!({"at_load": before, "after": after}))
            .expect("reload finding");
        assert_eq!(finding.status, PartialProbeStatus::NeedsReview);
    }

    #[test]
    fn the_probe_never_emits_pass() {
        for status in [PartialProbeStatus::Fail, PartialProbeStatus::NeedsReview] {
            let map = redirect_results(Some(&RedirectFinding {
                status,
                details: "x".into(),
            }));
            assert_ne!(map["13.1"].status, CriterionStatus::Pass);
        }
    }

    #[test]
    fn popups_without_interaction_fail_and_interacted_or_silent_pages_do_not() {
        let fail = json!({"after": {"log": [
            {"kind": "window.open", "interacted": false, "url": "http://x/ad"}]}});
        let finding = parse_popup_observation(&fail).expect("finding");
        assert_eq!(finding.status, PartialProbeStatus::Fail);
        assert!(finding.details.contains("window.open(http://x/ad)"));
        let clicked = json!({"after": {"log": [
            {"kind": "window.open", "interacted": true, "url": "http://x/ad"}]}});
        assert_eq!(parse_popup_observation(&clicked), None);
        let quiet = json!({"after": {"log": []}});
        assert_eq!(parse_popup_observation(&quiet), None);
        let same_context = json!({"after": {"log": [
            {"kind": "window.open", "interacted": false, "target": "_self", "url": "/next"}]}});
        assert_eq!(parse_popup_observation(&same_context), None);
    }

    #[test]
    fn a_pending_open_timer_is_review_and_popup_results_target_13_2() {
        let pending = json!({"after": {"log": [
            {"kind": "setTimeout", "ms": 30000, "src": "() => window.open('/x')"}]}});
        let finding = parse_popup_observation(&pending).expect("finding");
        assert_eq!(finding.status, PartialProbeStatus::NeedsReview);
        let map = popup_results(Some(&finding));
        assert!(map.contains_key("13.2") && !map.contains_key("13.1"));
        assert_ne!(map["13.2"].status, CriterionStatus::Pass);
    }

    #[test]
    fn listener_inventory_emits_review_hints_per_criterion_and_nothing_otherwise() {
        let observation = json!({"after": {
            "log": [
                {"type": "keydown", "target": "document"},
                {"type": "keydown", "target": "input#q"},
                {"type": "devicemotion", "target": "window"},
                {"type": "mousedown", "target": "button#b"},
                {"type": "touchmove", "target": "div#map"}
            ],
            "accesskeys": ["button#b[s]"]
        }});
        let results = listener_results(&observation);
        let ids: std::collections::BTreeSet<&str> = results.keys().map(String::as_str).collect();
        assert_eq!(
            ids,
            ["12.10", "13.10", "13.11", "13.12"].into_iter().collect()
        );
        for result in results.values() {
            assert_eq!(result.status, CriterionStatus::NeedsReview);
        }
        // a keydown on a field is not a global shortcut; the document one and accesskey are.
        let kb = results["12.10"].justification.clone().unwrap();
        assert!(kb.contains("keydown sur document") && kb.contains("accesskey"));
        assert!(!kb.contains("input#q"));
        assert!(listener_results(&json!({"after": {"log": [], "accesskeys": []}})).is_empty());
    }

    fn view(landscape: bool, texts: &[&str], lock: &[&str]) -> serde_json::Value {
        json!({"landscape": landscape, "texts": texts, "landmarks": [], "lock": lock})
    }

    #[test]
    fn orientation_lock_fails_but_text_differences_are_reviewed() {
        let all = ["titre", "contenu important"];
        let locked = [view(false, &all, &[]), view(true, &all, &["portrait"])];
        assert_eq!(
            parse_orientation_observation(&locked).unwrap().status,
            PartialProbeStatus::Fail
        );
        let any = [view(false, &all, &[]), view(true, &all, &["any"])];
        assert_eq!(parse_orientation_observation(&any), None);
        let natural = [view(false, &all, &[]), view(true, &all, &["natural"])];
        assert_eq!(
            parse_orientation_observation(&natural).unwrap().status,
            PartialProbeStatus::NeedsReview
        );
        let hidden = [view(false, &all, &[]), view(true, &[], &[])];
        let finding = parse_orientation_observation(&hidden).unwrap();
        assert_eq!(finding.status, PartialProbeStatus::NeedsReview);
        assert!(finding.details.contains("paysage"), "{}", finding.details);
        let message = [
            view(false, &all, &[]),
            view(true, &["veuillez tourner votre appareil", "titre"], &[]),
        ];
        // "tourner" is not in the keyword list; the content difference stays review.
        assert_eq!(
            parse_orientation_observation(&message).unwrap().status,
            PartialProbeStatus::NeedsReview
        );
        let rotate = [
            view(false, &all, &[]),
            view(
                true,
                &[
                    "tournez votre appareil en mode portrait",
                    "titre",
                    "contenu important",
                ],
                &[],
            ),
        ];
        assert!(parse_orientation_observation(&rotate)
            .unwrap()
            .details
            .contains("message de rotation"));
        let same = [view(false, &all, &[]), view(true, &all, &[])];
        assert_eq!(parse_orientation_observation(&same), None);
    }

    #[test]
    fn reflow_at_320_fails_ordinary_overflow_and_reviews_exempt_content() {
        let snap = |w: u64, sw: u64, offenders: serde_json::Value| {
            [json!({"iw": 320, "w": w, "sw": sw, "offenders": offenders})]
        };
        let wide = snap(320, 1200, json!([{"el": "main#private", "exempt": false}]));
        let mut horizontal = wide.clone();
        horizontal[0]["horizontalReading"] = json!(true);
        assert_eq!(parse_reflow_observation(&horizontal), None);
        let finding = parse_reflow_observation(&wide).unwrap();
        assert_eq!(finding.status, PartialProbeStatus::Fail);
        assert!(!finding.details.contains("private"));
        assert!(finding.details.contains("main"), "{}", finding.details);
        assert_eq!(
            reflow_results(Some(&finding))["10.11"].status,
            CriterionStatus::Fail
        );
        let results = reflow_results(Some(&finding));
        let result = &results["10.11"];
        assert_eq!(result.source, "automated");
        assert_eq!(result.tests[0].test_key, "1");
        assert_eq!(result.tests[0].status, CriterionStatus::Fail);
        assert_eq!(result.tests[0].source, "automated");
        assert!(result.tests[0]
            .evidence
            .as_deref()
            .is_some_and(|evidence| evidence.contains("main")));
        let table = snap(320, 900, json!([{"el": "table", "exempt": true}]));
        assert_eq!(
            parse_reflow_observation(&table).unwrap().status,
            PartialProbeStatus::NeedsReview
        );
        // No overflow, or an override that did not take: silent, never a pass.
        assert_eq!(parse_reflow_observation(&snap(320, 320, json!([]))), None);
        let scrollbar_reduced_width = snap(305, 1200, json!([{"el": "main", "exempt": false}]));
        assert_eq!(
            parse_reflow_observation(&scrollbar_reduced_width)
                .unwrap()
                .status,
            PartialProbeStatus::Fail
        );
        let override_did_not_take = [json!({
            "iw": 1280,
            "w": 320,
            "sw": 1600,
            "offenders": [{"el": "main", "exempt": false}]
        })];
        assert_eq!(parse_reflow_observation(&override_did_not_take), None);
        assert!(reflow_results(None).is_empty());
    }

    #[test]
    fn a_small_content_difference_is_review_not_fail() {
        let portrait = view(false, &["a", "b", "c", "d", "menu"], &[]);
        let landscape = view(true, &["a", "b", "c", "d"], &[]);
        let finding = parse_orientation_observation(&[portrait, landscape]).unwrap();
        assert_eq!(finding.status, PartialProbeStatus::NeedsReview);
        assert_ne!(
            orientation_results(Some(&finding))["13.9"].status,
            CriterionStatus::Pass
        );
    }

    #[test]
    fn oversized_orientation_snapshots_leave_the_criterion_to_fallback() {
        let oversized_count = vec!["texte"; MAX_ORIENTATION_TEXTS + 1];
        let oversized_text = "é".repeat(MAX_ORIENTATION_TEXT_BYTES / 2 + 1);
        let oversized_locks = vec!["portrait"; MAX_ORIENTATION_LOCKS + 1];
        let oversized_lock = "x".repeat(MAX_ORIENTATION_LOCK_BYTES + 1);
        for (portrait, landscape) in [
            (
                view(false, &oversized_count, &[]),
                view(true, &[], &["portrait"]),
            ),
            (view(false, &[], &[]), view(true, &[&oversized_text], &[])),
            (view(false, &[], &[]), view(true, &[], &oversized_locks)),
            (view(false, &[], &[]), view(true, &[], &[&oversized_lock])),
        ] {
            let finding = parse_orientation_observation(&[portrait, landscape]);
            assert_eq!(finding, None);
            assert!(orientation_results(finding.as_ref()).is_empty());
        }
    }

    #[test]
    fn orientation_membership_preserves_direction_counts_and_sample_order() {
        let portrait = view(false, &["a", "b", "c", "d", "z", "x", "z", "y", "e"], &[]);
        let landscape = view(true, &["e", "d", "c", "b", "a", "w"], &[]);
        let finding = parse_orientation_observation(&[portrait, landscape]).unwrap();
        assert_eq!(finding.status, PartialProbeStatus::NeedsReview);
        assert!(finding
            .details
            .contains("4 texte(s) sur 9 absent(s) en paysage: z | x | z"));
        assert!(finding
            .details
            .contains("1 texte(s) sur 6 absent(s) en portrait: w"));
    }

    #[test]
    fn orientation_review_counts_missing_entries_and_samples_them_in_order() {
        let portrait = view(false, &["z", "shared", "a", "z", "b"], &[]);
        let landscape = view(true, &["shared"], &[]);
        let finding = parse_orientation_observation(&[portrait, landscape]).unwrap();

        assert_eq!(finding.status, PartialProbeStatus::NeedsReview);
        assert_eq!(
            finding.details,
            "contenu masqué: 4 texte(s) sur 5 absent(s) en paysage: z | a | z"
        );
    }

    #[test]
    fn regrouped_text_across_elements_is_not_a_failure() {
        let portrait = view(false, &["Account settings"], &[]);
        let landscape = view(true, &["Account", "settings"], &[]);
        assert_eq!(
            parse_orientation_observation(&[portrait, landscape])
                .unwrap()
                .status,
            PartialProbeStatus::NeedsReview
        );
    }

    fn motion(
        n_load: u64,
        n_after: u64,
        target: &str,
        controls: &[&str],
        loaders: &[&str],
    ) -> serde_json::Value {
        json!({
            "at_load": {"n": n_load, "snapshot": 0, "targets": {target: {"n": n_load, "first": 0, "last": 0}}, "controls": [], "loaders": []},
            "after": {"n": n_after, "snapshot": 6000, "targets": {target: {"n": n_after, "first": 0, "last": 6000}}, "controls": controls, "loaders": loaders},
        })
    }

    #[test]
    fn motion_fails_only_when_timing_shows_over_five_seconds() {
        let fail = parse_motion_observation(&motion(0, 6, "div#c", &[], &[])).unwrap();
        assert_eq!(fail.status, PartialProbeStatus::Fail);
        assert!(
            fail.details.contains("div#c (6 mutations)"),
            "{}",
            fail.details
        );
        let paused = parse_motion_observation(&motion(0, 6, "div#c", &["Pause"], &[])).unwrap();
        assert_eq!(paused.status, PartialProbeStatus::NeedsReview);
        let loader =
            parse_motion_observation(&motion(0, 6, "div#spin", &[], &["div#spin"])).unwrap();
        assert_eq!(loader.status, PartialProbeStatus::NeedsReview);
        let mut short = motion(0, 6, "div#c", &[], &[]);
        short["after"]["targets"]["div#c"]["last"] = serde_json::json!(1_000);
        let uncertain = parse_motion_observation(&short).unwrap();
        assert_eq!(uncertain.status, PartialProbeStatus::NeedsReview);
        assert_ne!(
            motion_results(Some(&fail))["13.8"].status,
            CriterionStatus::Pass
        );
    }

    #[test]
    fn motion_collection_limits_leave_the_criterion_for_review() {
        let mut observation = motion(0, 6, "div#c", &[], &[]);
        let targets: serde_json::Map<String, serde_json::Value> = (0..MAX_MOTION_ENTRIES)
            .map(|i| (format!("div#extra{i}"), json!({"n": 0})))
            .collect();
        observation["at_load"]["targets"] = json!(targets);
        observation["after"]["loaders"] = json!(vec!["div#other"; MAX_MOTION_ENTRIES]);
        assert_eq!(
            parse_motion_observation(&observation).unwrap().status,
            PartialProbeStatus::Fail
        );

        for snapshot in ["at_load", "after"] {
            let mut oversized = observation.clone();
            oversized[snapshot]["targets"] = json!(targets);
            oversized[snapshot]["targets"]["div#c"] = json!({"n": 0});
            let result = parse_motion_observation(&oversized).unwrap();
            assert_eq!(
                motion_results(Some(&result))["13.8"].status,
                CriterionStatus::NeedsReview
            );
        }

        observation["after"]["loaders"] = json!(vec!["div#other"; MAX_MOTION_ENTRIES + 1]);
        let result = parse_motion_observation(&observation).unwrap();
        assert_eq!(
            motion_results(Some(&result))["13.8"].status,
            CriterionStatus::NeedsReview
        );
    }

    #[test]
    fn start_up_work_and_one_off_updates_are_not_motion() {
        assert_eq!(
            parse_motion_observation(&motion(40, 41, "div#c", &[], &[])),
            None
        );
        assert_eq!(
            parse_motion_observation(&motion(0, 0, "div#c", &[], &[])),
            None
        );
        assert_eq!(
            parse_motion_observation(&motion(30, 30, "div#c", &[], &[])),
            None
        );
    }

    #[test]
    fn embedded_active_content_is_a_review_hint_but_a_navigation_still_fails() {
        let embedded = json!({
            "at_load": {"href": "http://x/p", "interacted": false, "log": [], "embedded": ["canvas", "canvas", "object"]},
            "after": snapshot("http://x/p", json!([])),
        });
        let finding = parse_redirect_observation(&embedded).unwrap();
        assert_eq!(finding.status, PartialProbeStatus::NeedsReview);
        assert!(finding.details.contains("canvas ×2") && finding.details.contains("object ×1"));
        let moved = json!({
            "at_load": {"href": "http://x/p", "interacted": false, "log": [], "embedded": ["canvas"]},
            "after": snapshot("http://x/q", json!([])),
        });
        assert_eq!(
            parse_redirect_observation(&moved).unwrap().status,
            PartialProbeStatus::NeedsReview
        );
    }

    #[test]
    fn an_async_refocus_trap_fails_12_9_and_silence_stays_silent() {
        let trapped = json!({
            "at_load": {"done": false, "candidates": 0, "traps": []},
            "after": {"done": true, "candidates": 3, "traps": ["input#trap"]},
        });
        let finding = parse_refocus_observation(&trapped).unwrap();
        assert_eq!(finding.status, PartialProbeStatus::Fail);
        assert!(finding.details.contains("input#trap"));
        let results = refocus_results(Some(&finding));
        assert_eq!(results["12.9"].status, CriterionStatus::Fail);

        for quiet in [
            json!({"after": {"done": true, "candidates": 3, "traps": []}}),
            json!({"after": {"done": false, "candidates": 1, "traps": []}}),
            json!({"after": null}),
        ] {
            assert_eq!(parse_refocus_observation(&quiet), None, "{quiet}");
        }
        assert!(refocus_results(None).is_empty());
    }

    #[test]
    fn the_refocus_sweep_finishes_inside_its_observation_window() {
        // The in-page budget (3000 ms) plus the start delay must fit in the window.
        assert!(REFOCUS_HOOK.contains("Date.now() + 3000"));
        const { assert!(REFOCUS_OBSERVATION_MS > 3_000 + 50 + 5 * 100) };
    }
}
