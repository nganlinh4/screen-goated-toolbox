//! Unified renderer document for the realtime transcription and translation cards.

pub(super) fn compositor_document(transcription: &str, translation: &str) -> String {
    let transcription = script_string(transcription);
    let translation = script_string(translation);
    sgt_templates::packed_text_format!(
        r#"<!doctype html>
<html>
<head>
<meta charset="utf-8">
<style>
*{{box-sizing:border-box}}
html,body{{position:fixed;inset:0;margin:0;overflow:hidden;background:transparent}}
.realtime-card{{position:fixed;display:block;border:0;background:transparent;visibility:hidden}}
.realtime-card.ready.visible{{visibility:visible}}
</style>
</head>
<body>
<iframe id="transcription-card" class="realtime-card" title="Realtime transcription"></iframe>
<iframe id="translation-card" class="realtime-card" title="Realtime translation"></iframe>
<script>
const cards = {{
  transcription: document.getElementById('transcription-card'),
  translation: document.getElementById('translation-card')
}};
const model = {{transcription:null,translation:null}};
const source = {{transcription:{transcription},translation:{translation}}};
const requiredCardGlobals = ['setRealtimeText', 'editRealtimeText', 'updateSettings', 'updateText'];
let loaded = 0;
let activeInteractionRole = null;
let activeInteractionSession = '0';
let activeTextRole = null;
let activeTextSession = '0';
let sessionId = '0';
window.realtimeSession = () => sessionId;

function physicalScale() {{ return window.devicePixelRatio || 1; }}
function postToHost(payload) {{ window.ipc.postMessage(JSON.stringify(payload)); }}
function syncCardVisibility() {{
  if (!model.transcription || !model.translation) return;
  const mic = !!model.transcription.visible;
  const trans = !!model.translation.visible;
  for (const frame of Object.values(cards)) frame.contentWindow?.setVisibility?.(mic, trans);
}}
function applyCard(role) {{
  const frame = cards[role];
  const card = model[role];
  if (!frame || !card) return;
  const scale = physicalScale();
  frame.style.transform = 'translate3d(' + (card.x / scale) + 'px,' + (card.y / scale) + 'px,0)';
  frame.style.width = (card.width / scale) + 'px';
  frame.style.height = (card.height / scale) + 'px';
  frame.classList.toggle('visible', !!card.visible);
}}
function applyLocalDelta(role, body) {{
  const scale = physicalScale();
  const parseDelta = (prefix) => {{
    if (!body.startsWith(prefix)) return null;
    const parts = body.slice(prefix.length).split(',').map(Number);
    return parts.length === 2 && parts.every(Number.isFinite) ? parts : null;
  }};
  let delta = parseDelta('cardDragMove:');
  if (delta && model[role]) {{
    model[role].x += delta[0] * scale;
    model[role].y += delta[1] * scale;
    applyCard(role);
    return;
  }}
  delta = parseDelta('groupDragMove:');
  if (delta) {{
    for (const name of Object.keys(cards)) {{
      if (!model[name]) continue;
      model[name].x += delta[0] * scale;
      model[name].y += delta[1] * scale;
      applyCard(name);
    }}
    return;
  }}
  delta = parseDelta('resize:');
  if (delta && model[role]) {{
    model[role].width = Math.max(200, model[role].width + delta[0] * scale);
    model[role].height = Math.max(100, model[role].height + delta[1] * scale);
    applyCard(role);
    return;
  }}
  if (body.startsWith('toggleMic:') && model.transcription) {{
    model.transcription.visible = body.endsWith('1');
    applyCard('transcription');
    syncCardVisibility();
  }} else if (body.startsWith('toggleTrans:') && model.translation) {{
    model.translation.visible = body.endsWith('1');
    applyCard('translation');
    syncCardVisibility();
  }}
}}
window.realtimePostMessage = function(role, body) {{
  let eventSession = sessionId;
  if (body === 'interactionStart') {{
    activeInteractionRole = role; activeInteractionSession = sessionId;
  }} else if (body === 'interactionEnd' || body === 'saveResize' ||
      body.startsWith('cardDragMove:') || body.startsWith('groupDragMove:') || body.startsWith('resize:')) {{
    if (activeInteractionRole !== role) return;
    eventSession = activeInteractionSession;
    if (body === 'interactionEnd') activeInteractionRole = null;
  }} else if (body === 'textInputStart') {{
    activeTextRole = role; activeTextSession = sessionId;
  }} else if (body === 'textInputEnd') {{
    if (activeTextRole !== role) return;
    eventSession = activeTextSession; activeTextRole = null;
  }}
  if (eventSession === '0' || eventSession !== sessionId) return;
  applyLocalDelta(role, body);
  postToHost({{role,body,scale:physicalScale(),session_id:eventSession}});
}};
function endActiveInteraction() {{
  for (const frame of Object.values(cards)) frame.contentWindow?.__SGT_CANCEL_REALTIME_POINTERS__?.();
  if (!activeInteractionRole) return;
  const role = activeInteractionRole;
  activeInteractionRole = null;
  if (activeInteractionSession !== sessionId || sessionId === '0') return;
  postToHost({{role,body:'interactionEnd',scale:physicalScale(),session_id:sessionId}});
}}
window.addEventListener('mouseup', endActiveInteraction);
window.addEventListener('blur', endActiveInteraction);
window.applyRealtimeLayout = function(next, paintRequest, nextSession) {{
  if (typeof nextSession === 'string' && nextSession !== sessionId) {{
    sessionId = nextSession;
    activeInteractionRole = null;
    activeTextRole = null;
    for (const frame of Object.values(cards)) frame.contentWindow?.__SGT_REALTIME_SESSION_CHANGED__?.();
  }}
  model.transcription = next.transcription;
  model.translation = next.translation;
  applyCard('transcription');
  applyCard('translation');
  syncCardVisibility();
  if (paintRequest) window.__sgtAfterPresent(() =>
    postToHost({{role:'compositor',body:'layout_painted:' + paintRequest,scale:physicalScale()}}));
}};
window.runRealtimeCardScript = function(role, script) {{
  const target = cards[role] && cards[role].contentWindow;
  if (!target) return;
  target.eval(script);
}};
for (const role of Object.keys(cards)) {{
  const frame = cards[role];
  frame.addEventListener('load', function() {{
    const target = frame.contentWindow;
    const missing = requiredCardGlobals.filter(name => typeof target?.[name] !== 'function');
    if (missing.length) {{
      postToHost({{role:'compositor',body:'card_init_failed:' + role + ':missing=' + missing.join(','),scale:physicalScale()}});
      return;
    }}
    target.addEventListener?.('error', function(event) {{
      const name = event.error?.name || 'Error';
      const message = event.error?.message || event.message || 'unknown';
      postToHost({{role:'compositor',body:'card_error:' + role + ':' + name + ': ' + message,scale:physicalScale()}});
    }});
    frame.classList.add('ready');
    applyCard(role);
    syncCardVisibility();
    loaded += 1;
    if (loaded === 2) {{
      postToHost({{role:'compositor',body:'ready',scale:physicalScale()}});
    }}
  }}, {{once:true}});
  frame.srcdoc = source[role];
}}
</script>
</body>
</html>"#
    )
}

fn script_string(value: &str) -> String {
    crate::overlay::utils::inline_script_json(
        &serde_json::to_string(value).unwrap_or_else(|_| "\"\"".into()),
    )
}

#[cfg(test)]
mod tests {
    use super::compositor_document;

    #[test]
    fn one_document_hosts_both_realtime_cards_and_one_native_ipc_bridge() {
        let document = compositor_document("<p>mic</p>", "<p>translation</p>");
        assert_eq!(document.matches("<iframe").count(), 2);
        assert_eq!(document.matches("window.ipc.postMessage").count(), 1);
        assert!(document.contains("card_init_failed:"));
        assert!(document.contains("syncCardVisibility"));
        assert!(document.contains("if (paintRequest) window.__sgtAfterPresent("));
        assert!(document.contains("applyRealtimeLayout"));
        assert!(document.contains("runRealtimeCardScript"));
        assert_eq!(document.matches("</script>").count(), 1);
    }

    #[test]
    fn iframe_apertures_leave_css_in_charge_of_rounded_corners() {
        let document = compositor_document("", "");
        assert!(document.contains("border:0;background:transparent"));
    }

    #[test]
    fn parent_document_recovers_an_interaction_that_leaves_the_card() {
        let document = compositor_document("", "");
        assert!(document.contains("window.addEventListener('mouseup', endActiveInteraction)"));
        assert!(document.contains("window.addEventListener('blur', endActiveInteraction)"));
    }

    #[test]
    fn realtime_surface_does_not_propagate_a_square_root_background() {
        let css = crate::overlay::html_components::css_main::get("#00C8FF", 16, true);
        assert!(css.contains("background: transparent;"));
        assert!(css.contains("#container {"));
        assert!(css.contains("background: #1C1B1F;"));
    }
}
