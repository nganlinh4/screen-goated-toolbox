/// The recording page redraws its waveform on every display frame for as long as
/// the document lives. Hold that loop while its frame is not displayed, so a
/// badge or notification does not pay for an invisible waveform.
const PARKED_FRAME_LOOP: &str = r#"<script>(() => {
  const request = window.requestAnimationFrame.bind(window);
  let shown = false;
  let held = [];
  window.requestAnimationFrame = callback => {
    if (shown) return request(callback);
    held.push(callback);
    return -1;
  };
  window.__sgtSetFrameShown = value => {
    shown = value;
    if (shown) held.splice(0).forEach(callback => request(callback));
  };
})();</script>"#;

fn bridged_document(name: &str, document: &str) -> String {
    let bridge = format!(
        r#"<script>window.ipc={{postMessage:(message)=>parent.__sgtStatusFrameMessage({name:?},message)}};</script>"#
    );
    let frame_loop = if name == "recording" {
        PARKED_FRAME_LOOP
    } else {
        ""
    };
    let document = document.replacen("<head>", &format!("<head>{bridge}{frame_loop}"), 1);
    if name == "recording" {
        document
            .replace(".btn:hover {", ".btn:hover, .btn.sgt-native-hover {")
            .replace(".btn:active {", ".btn:active, .btn.sgt-native-active {")
    } else {
        document
    }
}

pub(super) fn document() -> String {
    let recording = bridged_document("recording", &crate::overlay::recording::ui::generate_html());
    let notification =
        bridged_document("notification", &crate::overlay::auto_copy_badge::document());
    let selection = bridged_document(
        "selection",
        &crate::overlay::text_selection::html::get_html("Select text..."),
    );
    let documents = crate::overlay::utils::inline_script_json(
        &serde_json::json!({
            "recording": recording,
            "notification": notification,
            "selection": selection,
        })
        .to_string(),
    );

    let font_url = crate::overlay::html_components::font_manager::product_font_url();
    use crate::compressed_assets::{TextAsset, text};
    sgt_templates::packed_format!(
        r#"<!doctype html>
<html><head><meta charset="utf-8"><style>
* {{ box-sizing: border-box; }}
html, body {{ width: 100%; height: 100%; margin: 0; overflow: hidden; background: transparent; }}
.status-frame {{ position: absolute; display: none; border: 0; background: transparent; }}
#recording {{ pointer-events: auto; }}
#notification, #selection {{ pointer-events: none; }}
</style></head><body>
<iframe class="status-frame" id="recording"></iframe>
<iframe class="status-frame" id="notification"></iframe>
<iframe class="status-frame" id="selection"></iframe>
<script>
const documents = {documents};
const frames = Object.fromEntries(['recording','notification','selection'].map(name => [name, document.getElementById(name)]));
let virtualX = 0;
let virtualY = 0;
let displayScale = 1;
const frameRects = {{}};
const designSizes = {{
  recording: {{width: {recording_width}, height: {recording_height}}},
  selection: {{width: {badge_width}, height: {badge_height}}}
}};
let textVisible = false;
let imageVisible = false;
let captureVisible = true;
let notificationWatermark = 0;
let progressWatermark = 0;

function post(value) {{ window.ipc.postMessage(JSON.stringify(value)); }}
// Removing the last content also puts the renderer to sleep, and a sleeping page
// presents nothing further.
function afterRemoval(done) {{ window.__sgtAfterPresent(done, {{hiddenCounts:true}}); }}
function frameWindow(name) {{ return frames[name].contentWindow; }}
function invoke(name, method, ...args) {{
  const fn = frameWindow(name)?.[method];
  if (typeof fn === 'function') fn(...args);
}}
{frame_placement}
function place(name, rect) {{
  frameRects[name] = rect;
  placeFrame(frames[name], rect, {{x: virtualX, y: virtualY, scale: displayScale}}, designSizes[name]);
  if (name === 'recording') requestAnimationFrame(reportRecordingRegions);
}}
function show(name) {{ frames[name].style.display = 'block'; invoke(name, '__sgtSetFrameShown', true); }}
function hide(name) {{ frames[name].style.display = 'none'; invoke(name, '__sgtSetFrameShown', false); }}
// Laying out the hidden state first gives its fade-in a starting point.
function revealRecording() {{
  const body = frameWindow('recording').document.body;
  void body.offsetWidth;
  body.classList.add('visible');
}}
function recordingElementRect(selector) {{
  const frameRect = frames.recording.getBoundingClientRect();
  const elementRect = frameWindow('recording')?.document.querySelector(selector)?.getBoundingClientRect();
  if (!elementRect) return null;
  const fit = frameRect.width / frames.recording.offsetWidth;
  return {{
    x: Math.round(virtualX + (frameRect.left + elementRect.left * fit) * displayScale),
    y: Math.round(virtualY + (frameRect.top + elementRect.top * fit) * displayScale),
    width: Math.round(elementRect.width * fit * displayScale),
    height: Math.round(elementRect.height * fit * displayScale)
  }};
}}
function reportRecordingRegions() {{
  if (rehearsal.running()) return;
  const pause = recordingElementRect('#btn-pause');
  const cancel = recordingElementRect('.btn-close');
  if (pause && cancel) post({{type:'recording_regions',pause,cancel}});
}}
function recordingTheme(isDark) {{
  const values = isDark
    ? ['rgba(18, 18, 18, 0.85)','rgba(255, 255, 255, 0.1)','white','rgba(255, 255, 255, 0.7)','rgba(255, 255, 255, 0.05)','rgba(255, 255, 255, 0.15)','rgba(255, 255, 255, 0.8)','0 1px 2px rgba(0, 0, 0, 0.3)']
    : ['rgba(255, 255, 255, 0.92)','rgba(0, 0, 0, 0.1)','#222222','rgba(0, 0, 0, 0.6)','rgba(0, 0, 0, 0.05)','rgba(0, 0, 0, 0.1)','rgba(0, 0, 0, 0.7)','0 1px 2px rgba(255, 255, 255, 0.3)'];
  invoke('recording', 'updateTheme', isDark, ...values);
}}
function applyTheme(isDark) {{
  recordingTheme(isDark);
  invoke('notification', 'setTheme', isDark);
  invoke('selection', 'updateTheme', isDark);
}}
function updateSelectionFrameVisibility() {{
  frames.selection.style.visibility = captureVisible ? 'visible' : 'hidden';
  if (textVisible || imageVisible) show('selection'); else setTimeout(() => {{
    if (!textVisible && !imageVisible) hide('selection');
  }}, 160);
}}
function applySnapshot(scene) {{
  applyTheme(scene.is_dark);
  invoke('notification', 'resetNotifications');
  notificationWatermark = 0;
  progressWatermark = 0;
  hide('notification');
  place('notification', scene.notification_rect);
  if (scene.recording) {{
    invoke('recording', 'setRecordingSessionId', scene.recording.session_id);
    place('recording', scene.recording.rect);
    invoke('recording', 'updateSubtext', scene.recording.subtext);
    invoke('recording', 'updateState', scene.recording.state, scene.recording.rms);
    frameWindow('recording').document.body.classList.toggle('visible', scene.recording.visible);
    if (scene.recording.visible) show('recording'); else hide('recording');
  }} else {{
    invoke('recording', 'hideState'); hide('recording');
  }}
  const notificationItems = (scene.notifications || []).map(notification => ({{
    order: notification.id || 0, notification
  }}));
  if (scene.progress) notificationItems.push({{order: scene.progress.order || 0, progress: scene.progress}});
  notificationItems.sort((left, right) => left.order - right.order);
  for (const item of notificationItems) {{
    show('notification');
    if (item.notification) {{
      const notification = item.notification;
      notificationWatermark = Math.max(notificationWatermark, notification.id || 0);
      invoke('notification', 'addNotification', notification.title, notification.snippet,
        notification.kind, notification.duration_ms);
    }} else {{
      const progress = item.progress;
      progressWatermark = Math.max(progressWatermark, progress.order || 0);
      invoke('notification', 'upsertProgressNotification', progress.title, progress.snippet, progress.progress);
    }}
  }}
  const selection = scene.selection;
  place('selection', selection.rect);
  textVisible = selection.text_visible;
  imageVisible = selection.image_visible;
  captureVisible = selection.capture_visible;
  invoke('selection', 'updateState', selection.selecting, selection.text);
  invoke('selection', 'updateImageText', selection.image_text);
  if (textVisible) invoke('selection', 'playEntry');
  if (imageVisible) invoke('selection', 'showImageBadge');
  updateSelectionFrameVisibility();
}}
window.applyStatusCommand = command => {{
  if (command.type !== 'theme') rehearsal.end();
  switch (command.type) {{
    case 'snapshot': applySnapshot(command.scene); break;
    case 'theme': applyTheme(command.is_dark); break;
    case 'recording_prepare':
      invoke('recording', 'updateSubtext', command.scene.subtext);
      place('recording', command.scene.rect); hide('recording'); invoke('recording', 'resetState', command.scene.session_id); break;
    case 'recording_show':
      place('recording', command.rect); show('recording');
      revealRecording(); break;
    case 'recording_update': invoke('recording', 'updateState', command.state, command.rms); break;
    case 'recording_hide': invoke('recording', 'hideState'); hide('recording'); break;
    case 'notification_add':
      place('notification', command.rect);
      notificationWatermark = Math.max(notificationWatermark, command.notification.id || 0);
      show('notification');
      invoke('notification', 'addNotification', command.notification.title, command.notification.snippet,
        command.notification.kind, command.notification.duration_ms); break;
    case 'progress_upsert':
      progressWatermark = Math.max(progressWatermark, command.progress.order || 0);
      place('notification', command.rect);
      show('notification');
      invoke('notification', 'upsertProgressNotification', command.progress.title,
        command.progress.snippet, command.progress.progress); break;
    case 'progress_remove': invoke('notification', 'removeProgressNotification'); break;
    case 'progress_remove_before_capture': {{
      const notificationDocument = frameWindow('notification')?.document;
      notificationDocument?.getElementById('progress-badge')?.remove();
      const container = notificationDocument?.getElementById('notifications');
      if (!container || container.children.length === 0) hide('notification');
      afterRemoval(() => post({{type:'progress_removal_applied',request_id:command.request_id}}));
      break;
    }}
    case 'selection_show':
      place('selection', command.rect); textVisible = true; show('selection');
      invoke('selection', 'updateState', false, command.text); invoke('selection', 'playEntry');
      updateSelectionFrameVisibility(); break;
    case 'selection_hide': textVisible = false; invoke('selection', 'playExit'); updateSelectionFrameVisibility(); break;
    case 'selection_update': invoke('selection', 'updateState', command.selecting, command.text); break;
    case 'selection_position': place('selection', command.rect); break;
    case 'image_badge_show':
      place('selection', command.rect); imageVisible = true; show('selection');
      if (!textVisible) invoke('selection', 'playExit');
      invoke('selection', 'updateImageText', command.text); invoke('selection', 'showImageBadge');
      updateSelectionFrameVisibility(); break;
    case 'image_badge_hide': imageVisible = false; invoke('selection', 'hideImageBadge'); updateSelectionFrameVisibility(); break;
    case 'selection_capture':
      captureVisible = command.visible; updateSelectionFrameVisibility();
      afterRemoval(() => post({{type:'selection_capture_applied',request_id:command.request_id}})); break;
  }}
}};
window.moveStatusRecording = rect => place('recording', rect);
window.statusDisplayChanged = display => {{
  virtualX = display.x;
  virtualY = display.y;
  displayScale = Math.max(1, Number(display.scale) || 1);
  for (const [name, rect] of Object.entries(frameRects)) place(name, rect);
}};
window.statusFirstFrame = request => window.__sgtAfterPresent(() => post({{type:'scene_painted',request}}));
{frame_fonts}
const statusFonts = prepareStatusFonts(frames, {font_url});
window.statusHeartbeat = fontLoaded => {{
  post({{type:'heartbeat'}});
  if (fontLoaded) statusFonts.restore();
}};
window.setStatusRecordingPointer = (target, active) => {{
  const pause = frameWindow('recording')?.document.querySelector('#btn-pause');
  const cancel = frameWindow('recording')?.document.querySelector('.btn-close');
  for (const [name, element] of [['pause', pause], ['cancel', cancel]]) {{
    element?.classList.toggle('sgt-native-hover', target === name);
    element?.classList.toggle('sgt-native-active', active && target === name);
  }}
}};
window.__sgtStatusFrameMessage = (frame, message) => {{
  const failed = String(message).startsWith('error:');
  if (rehearsal.running() && !failed) return;
  if (frame === 'recording') {{
    if (message?.type === 'ready' && typeof message.session_id === 'string') post({{type:'recording_ready',session_id:message.session_id}});
    else if (message?.type === 'pause_toggle' && typeof message.session_id === 'string') post({{type:'recording_pause_toggle',session_id:message.session_id}});
    else if (message?.type === 'cancel' && typeof message.session_id === 'string') post({{type:'recording_cancel',session_id:message.session_id}});
  }} else if (frame === 'notification' && message === 'finished') {{
    hide('notification'); post({{type:'notification_finished',through_id:notificationWatermark,through_progress_order:progressWatermark}});
  }} else if (failed) {{
    post({{type:'renderer_error',source:frame,error:String(message)}});
  }}
}};
{host_frames}
installHostFrames(window.applyStatusCommand);
{rehearsal}
const rehearsal = createRehearsal({{
  invoke,
  place: (name, rect) => place(name, {{
    x: virtualX + rect.x * displayScale, y: virtualY + rect.y * displayScale,
    width: rect.width * displayScale, height: rect.height * displayScale }}),
  reveal: () => {{ Object.keys(frames).forEach(show); revealRecording(); }},
  clear: () => {{
    invoke('recording', 'updateState', 'warmup', 0);
    invoke('recording', 'hideState');
    invoke('notification', 'resetNotifications');
    invoke('selection', 'updateState', false, '');
    invoke('selection', 'playExit');
    invoke('selection', 'hideImageBadge');
    for (const name of Object.keys(frames)) {{ hide(name); delete frameRects[name]; }}
  }},
  // Layers that grow or fade need programs of their own, so a scene stays up until
  // its longest transition has been drawn, not only its first frame.
  played: () => new Promise(resolve => window.__sgtAfterPresent(() => setTimeout(resolve, 400))),
  finished: () => post({{type:'rehearsed'}}),
}});
window.statusRehearse = () => rehearsal.run();
Promise.all(Object.entries(frames).map(([name, frame]) => new Promise(resolve => {{
  frame.addEventListener('load', resolve, {{once:true}}); frame.srcdoc = documents[name];
}}))).then(statusFonts.warm).then(() => post({{type:'ready'}}))
  .catch(error => post({{type:'renderer_error',source:'bootstrap',error:String(error)}}));
</script></body></html>"#,
        documents = documents,
        font_url = serde_json::json!(font_url),
        frame_fonts = text(TextAsset::StatusFonts),
        host_frames = text(TextAsset::HostFrames),
        rehearsal = text(TextAsset::StatusRehearsal),
        frame_placement = text(TextAsset::StatusPlacement),
        recording_width = crate::overlay::recording::layout::WIDTH,
        recording_height = crate::overlay::recording::layout::HEIGHT,
        badge_width = crate::overlay::text_selection::BADGE_WIDTH,
        badge_height = crate::overlay::text_selection::BADGE_HEIGHT,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compositor_keeps_passive_frames_non_interactive() {
        let html = document();
        assert!(html.contains("#notification, #selection { pointer-events: none; }"));
        assert!(html.contains("#recording { pointer-events: auto; }"));
        assert!(html.contains("recording_regions"));
        assert!(html.contains("setStatusRecordingPointer"));
        assert!(html.contains(".btn:hover, .btn.sgt-native-hover"));
        assert!(html.contains("displayScale = Math.max(1, Number(display.scale) || 1)"));
        assert!(html.contains("Object.entries(frameRects)"));
        assert!(html.contains("invoke('notification', 'resetNotifications')"));
        assert!(html.contains("progress_removal_applied"));
        assert!(html.contains("getElementById('progress-badge')?.remove()"));
        assert!(html.contains("classList.toggle('visible', scene.recording.visible)"));
    }

    #[test]
    fn acknowledgements_follow_presentation_not_animation_frames() {
        let html = document();
        assert!(html.contains("window.statusFirstFrame = request => window.__sgtAfterPresent("));
        for event in ["progress_removal_applied", "selection_capture_applied"] {
            assert!(html.contains(&format!("afterRemoval(() => post({{type:'{event}'")));
        }
        assert!(html.contains("window.__sgtAfterPresent(done, {hiddenCounts:true})"));
        assert!(
            crate::overlay::compositor_renderer::RENDERER_BOOTSTRAP.contains("__sgtAfterPresent")
        );
    }

    #[test]
    fn a_real_command_ends_the_rehearsal_before_it_is_applied() {
        let html = document();
        assert!(html.contains("window.statusRehearse = () => rehearsal.run()"));
        assert!(html.contains(
            "window.applyStatusCommand = command => {\n  if (command.type !== 'theme') rehearsal.end();"
        ));
        assert!(html.contains("if (rehearsal.running() && !failed) return;"));
    }

    #[test]
    fn a_sleeping_page_is_probed_by_its_host() {
        let html = document();
        assert!(html.contains("window.statusHeartbeat = fontLoaded => {"));
        assert!(html.contains("post({type:'heartbeat'});"));
        assert!(html.contains(".then(statusFonts.warm).then(() => post({type:'ready'}))"));
        assert!(html.contains("if (fontLoaded) statusFonts.restore();"));
        assert!(!html.contains("setInterval(() => post({type:'heartbeat'})"));
    }
}
