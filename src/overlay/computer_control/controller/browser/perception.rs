//! Page-side scripts that read standardized element metadata: the indexed
//! perception pass and the pointer checkpoint probe. Both share one label,
//! role and structural-risk definition, so a control is consequential by the
//! same rule whether it is reached by @id or by a pointer location.

use anyhow::Result;
use serde_json::Value;

use super::super::super::browser as web;
use super::super::checkpoint::PointRisk;

/// Label, role, submit and risk helpers. `risk` uses only standardized
/// element/form metadata; URL words and localizable names are never used as a
/// permission classifier.
macro_rules! element_semantics_js {
    () => {
        r#"
  const labelFor = (el) => { try {
      const doc = el.ownerDocument || document;
      const lb = el.getAttribute('aria-labelledby');
      if (lb) { const t = lb.split(/\s+/).map(i => { const e = doc.getElementById(i); return e ? e.innerText : ''; }).join(' ').trim(); if (t) return t; }
      const al = el.getAttribute('aria-label'); if (al && al.trim()) return al.trim();
      if (el.id && window.CSS && CSS.escape) { const l = doc.querySelector('label[for="' + CSS.escape(el.id) + '"]'); if (l && l.innerText.trim()) return l.innerText.trim(); }
      const w = el.closest('label'); if (w && w.innerText.trim()) return w.innerText.trim();
      for (const a of ['placeholder','title','alt','name']) { const v = el.getAttribute(a); if (v && v.trim()) return v.trim(); }
      const own = (el.innerText || el.value || '').trim(); if (own) return own.slice(0, 80);
    } catch (e) {} return ''; };
  const roleOf = (el) => {
    const r = el.getAttribute('role'); if (r) return r.toLowerCase();
    const tag = el.tagName.toLowerCase();
    if (tag === 'a') return 'link'; if (tag === 'button') return 'button';
    if (tag === 'select') return 'combobox'; if (tag === 'textarea') return 'textbox';
    if (tag === 'input') { const t = (el.type||'text').toLowerCase();
      if (t === 'checkbox') return 'checkbox'; if (t === 'radio') return 'radio';
      if (['button','submit','reset','image'].includes(t)) return 'button';
      if (t === 'range') return 'slider'; return 'textbox'; }
    if (el.isContentEditable) return 'textbox'; return 'button'; };
  const submitOf = (el) => { const tag = el.tagName.toLowerCase(); const type = (el.type || '').toLowerCase();
    return type === 'submit' || (tag === 'button' && (el.type === 'submit' || (!el.type && !!el.closest('form')))); };
  const riskOf = (el) => { const type = (el.type || '').toLowerCase();
    if (type === 'reset') return 'clears the form';
    // STANDARDS only (language-neutral): a password field, or a payment field via
    // the autocomplete token spec. No localizable field-name guessing.
    if (submitOf(el) && el.form) { try {
      if (el.form.querySelector('input[type=password], input[autocomplete*="cc-"]'))
        return 'submits a password or payment details';
    } catch (e) {} }
    return null; };
"#
    };
}

/// Shared controller identity state in the isolated world: the document nonce
/// and the WeakMap of element nonces that indexed actions are keyed by.
macro_rules! controller_state_js {
    () => {
        r#"
  const nonce = () => (globalThis.crypto && crypto.randomUUID)
      ? crypto.randomUUID() : `${Date.now()}-${Math.random()}`;
  const privateKey = Symbol.for('sgt.controller.private-state');
  if (!globalThis[privateKey]) globalThis[privateKey] = { documentId: nonce(), nodes: new WeakMap() };
  const { documentId, nodes } = globalThis[privateKey];
"#
    };
}

/// The perception JS with its `data-sgt-id` counter started at `base`, so elements
/// from different (cross-origin) frames get globally-unique, resolvable @ids.
pub(super) fn perception_js(base: u32) -> String {
    PERCEPTION_JS.replace("let id = 0;", &format!("let id = {base};"))
}

/// The single perception pass. Walks interactive elements, computes each one's
/// accessible label, stamps `data-sgt-id`, and returns the indexed list + page
/// title/url. Skips hidden / zero-area / `type=hidden` nodes. Capped at 200
/// elements. Run it via `perception_js(base)`, not raw.
const PERCEPTION_JS: &str = concat!(
    r#"(() => {
  const out = []; let id = 0;"#,
    controller_state_js!(),
    element_semantics_js!(),
    r#"
  for (const el of document.querySelectorAll('[data-sgt-id]')) el.removeAttribute('data-sgt-id');
  const forms = [...document.forms];
  const formIndex = (el) => { const f = el.form || el.closest('form'); return f ? forms.indexOf(f) : -1; };
  const INTERACTIVE = ['link','button','textbox','checkbox','radio','combobox','slider','menuitem','menuitemcheckbox','tab','switch','option','searchbox','spinbutton'];
  const SEL = 'a[href], button, input, select, textarea, [role], [contenteditable=""], [contenteditable="true"], [onclick], summary';
  const seen = new Set();
  for (const el of document.querySelectorAll(SEL)) { try {
    if (seen.has(el)) continue; seen.add(el);
    const tag = el.tagName.toLowerCase(); const type = (el.type || '').toLowerCase();
    if (tag === 'input' && type === 'hidden') continue;
    const r = el.getBoundingClientRect(); if (r.width < 1 || r.height < 1) continue;
    const cs = getComputedStyle(el);
    if (cs.visibility === 'hidden' || cs.display === 'none' || +cs.opacity === 0) continue;
    if (el.offsetParent === null && cs.position !== 'fixed') continue;
    const role = roleOf(el);
    const nonTextInputs = ['button','submit','reset','image','checkbox','radio','range','file','hidden'];
    const editable = !el.readOnly && el.getAttribute('aria-readonly') !== 'true' && (el.isContentEditable || tag === 'textarea' || (tag === 'input' && !nonTextInputs.includes(type)));
    const hasHandler = el.hasAttribute('onclick') || ['a','button','input','select','textarea'].includes(tag) || el.isContentEditable;
    if (!INTERACTIVE.includes(role) && !hasHandler) continue;
    let value = null, state = null;
    if (type === 'password') { value = el.value ? '••••' : ''; }
    else if (tag === 'input' && (type === 'checkbox' || type === 'radio')) { state = el.checked ? 'checked' : 'unchecked'; }
    else if (tag === 'select') { const o = el.options[el.selectedIndex]; value = o ? o.text : ''; }
    else if (el.isContentEditable) { value = (el.innerText || '').slice(0, 200); }
    else if ('value' in el && typeof el.value === 'string') { value = el.value.slice(0, 200); }
    const ariaExp = el.getAttribute('aria-expanded'); if (ariaExp != null) state = ariaExp === 'true' ? 'expanded' : 'collapsed';
    const required = el.required === true || el.getAttribute('aria-required') === 'true';
    const submit = submitOf(el);
    const risk = riskOf(el);
    id += 1; el.setAttribute('data-sgt-id', String(id));
    if (!nodes.has(el)) nodes.set(el, nonce());
    const elementId = nodes.get(el);
    out.push({ id, elementId, role, name: labelFor(el), value, editable, protected: type === 'password', state, required, submit, form: formIndex(el), risk,
      disabled: el.disabled === true || el.getAttribute('aria-disabled') === 'true' });
  } catch (e) {} }
  return { documentId, title: document.title, url: location.href, elements: out.slice(0, 200) };
})()"#
);

/// Resolves which control a pointer at CSS point `__SGT_POINT__` would
/// activate, through open shadow roots and same-origin frames, and applies
/// the shared risk rule. With no point it reports whether any visible
/// consequential control exists in the reachable documents.
const POINT_RISK_JS: &str = concat!(
    r#"(() => {
  const point = __SGT_POINT__;"#,
    controller_state_js!(),
    element_semantics_js!(),
    r#"
  const visible = (el) => { const r = el.getBoundingClientRect(); return r.width >= 1 && r.height >= 1; };
  const reachable = (root, depth) => { const docs = [root]; if (depth >= 4) return docs;
    for (const frame of root.querySelectorAll('iframe, frame')) { let child = null;
      try { child = frame.contentDocument; } catch (e) {} if (child) docs.push(...reachable(child, depth + 1)); }
    return docs; };
  const base = { documentId, dpr: window.devicePixelRatio || 1, width: window.innerWidth, height: window.innerHeight };
  if (!point) {
    const anyRisk = reachable(document, 0).some(doc => [...doc.querySelectorAll('input, button')]
      .some(el => { try { return !!riskOf(el) && visible(el); } catch (e) { return false; } }));
    return { ...base, anyRisk };
  }
  let doc = document, x = point.x, y = point.y, hit = null, opaque = false;
  for (let depth = 0; depth < 8; depth++) {
    let el = doc.elementFromPoint(x, y);
    while (el && el.shadowRoot) { const inner = el.shadowRoot.elementFromPoint(x, y); if (!inner || inner === el) break; el = inner; }
    if (!el) break;
    if (el.tagName === 'IFRAME' || el.tagName === 'FRAME') {
      let child = null; try { child = el.contentDocument; } catch (e) {}
      if (!child) { opaque = true; break; }
      const r = el.getBoundingClientRect(); x -= r.left + el.clientLeft; y -= r.top + el.clientTop; doc = child; continue;
    }
    hit = el; break;
  }
  let control = hit && hit.closest ? hit.closest('button, input, select, textarea, a[href], summary, label') : null;
  if (control && control.tagName === 'LABEL') control = control.control;
  const risk = control ? riskOf(control) : null;
  if (!risk) return { ...base, opaque, hit: null };
  if (!nodes.has(control)) nodes.set(control, nonce());
  let origin = null; try { origin = control.ownerDocument.defaultView.location.origin; } catch (e) {}
  return { ...base, opaque, hit: { elementId: nodes.get(control), role: roleOf(control),
    label: labelFor(control).slice(0, 160), risk, origin } };
})()"#
);

/// What the page reports about a pointer location.
#[derive(Debug, PartialEq)]
pub struct PointProbe {
    pub document_id: String,
    pub device_pixel_ratio: f64,
    pub viewport_css: (f64, f64),
    /// Some visible consequential control exists (point-less probe only).
    pub any_risk: bool,
    /// The consequential control the point would activate.
    pub hit: Option<PointRisk>,
}

/// Probe the controlled tab's top document. `point` is in CSS pixels of the
/// top-level viewport, the same space CDP input uses.
pub fn probe_point_risk(tab_id: i64, point: Option<(f64, f64)>) -> Result<PointProbe> {
    let point = match point {
        Some((x, y)) if x.is_finite() && y.is_finite() => format!("{{x:{x},y:{y}}}"),
        Some(_) => anyhow::bail!("pointer location is not finite"),
        None => "null".to_string(),
    };
    let expression = POINT_RISK_JS.replace("__SGT_POINT__", &point);
    parse_probe(&web::eval_controller(&expression, tab_id, None, false)?)
}

fn parse_probe(value: &Value) -> Result<PointProbe> {
    let text = |key: &str| value.get(key).and_then(Value::as_str).map(str::to_string);
    let number = |key: &str| value.get(key).and_then(Value::as_f64);
    let document_id = text("documentId")
        .filter(|id| !id.is_empty())
        .ok_or_else(|| anyhow::anyhow!("pointer probe returned no document identity"))?;
    let hit = match value.get("hit") {
        Some(Value::Object(hit)) => {
            let field = |key: &str| hit.get(key).and_then(Value::as_str).map(str::to_string);
            Some(PointRisk {
                element_id: field("elementId")
                    .filter(|id| !id.is_empty())
                    .ok_or_else(|| anyhow::anyhow!("pointer probe hit has no identity"))?,
                role: field("role").unwrap_or_default(),
                label: field("label").unwrap_or_default(),
                risk: field("risk")
                    .ok_or_else(|| anyhow::anyhow!("pointer probe hit has no risk"))?,
                origin: field("origin"),
            })
        }
        _ => None,
    };
    Ok(PointProbe {
        document_id,
        device_pixel_ratio: number("dpr").filter(|dpr| *dpr > 0.0).unwrap_or(1.0),
        viewport_css: (
            number("width").unwrap_or_default(),
            number("height").unwrap_or_default(),
        ),
        any_risk: value
            .get("anyRisk")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        hit,
    })
}

#[cfg(test)]
#[path = "perception_tests.rs"]
mod tests;
