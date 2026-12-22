// Draws every overlay once in the window that is still hidden.
//
// The first time a browser profile draws a new kind of layer, the graphics
// driver builds a program for it, which can take half a second. Without this,
// the user waits that out on the first badge, selection, or recording after an
// update of SGT, WebView2, or the graphics driver.
//
// Runs only while the host has nothing to show. A real command ends it at once.
function createRehearsal({ invoke, place, reveal, clear, played, finished }) {
  let running = false;

  function end() {
    if (!running) return;
    running = false;
    clear();
    finished();
  }

  const scenes = [
    () => {
      place('recording', { x: 0, y: 0, width: 280, height: 70 });
      place('notification', { x: 0, y: 100, width: 700, height: 300 });
      place('selection', { x: 0, y: 400, width: 240, height: 140 });
      invoke('recording', 'updateState', 'recording', 0.2);
      invoke('notification', 'addNotification', 'SGT', 'SGT', 'success', 60000);
      invoke('selection', 'updateState', false, 'SGT');
      invoke('selection', 'updateImageText', 'SGT');
      invoke('selection', 'playEntry');
      invoke('selection', 'showImageBadge');
      reveal();
    },
    () => {
      invoke('recording', 'updateState', 'processing', 0);
      invoke('selection', 'updateState', true, 'SGT');
    },
  ];

  async function run() {
    if (running) return;
    running = true;
    try {
      for (const scene of scenes) {
        scene();
        await played();
        if (!running) return;
      }
    } finally {
      end();
    }
  }

  return { run, end, running: () => running };
}
