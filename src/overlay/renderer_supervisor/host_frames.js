// The private pipe uses Serde's externally tagged enums. Adapt the fresh
// frame once, without copying any nested cards, before invoking the page API.
function installHostFrames(applyCommand) {
  window.applyHostFrame = function(frame) {
    if (typeof frame === 'string') return applyCommand({ type: frame });
    const type = Object.keys(frame)[0];
    const command = frame[type];
    command.type = type;
    return applyCommand(command);
  };
}
