// Tab inventory and tab effects through chrome.tabs (not a CDP domain). Every
// effect runs under the request's admission lease and the user's revocations.
async function handleTabs(msg, reply, admission) {
  try {
    if (["activate", "navigate", "remove"].includes(msg.action)) await debuggerRevocations.prepare(msg.tabId);
    if (msg.action === "list") {
      if (!admission || !(await admission.requestGrant())) throw new Error("tab list cancelled before admission");
      const tabs = await admission.invoke(() => chrome.tabs.query({}));
      reply({ id: msg.id, ok: true, result: tabs.map((t) => ({
        id: t.id,
        title: t.title,
        url: t.url || null,
        pendingUrl: t.pendingUrl || null,
        active: t.active,
        windowId: t.windowId,
      })) });
    } else if (msg.action === "active") {
      if (!admission || !(await admission.requestGrant())) throw new Error("active tab lookup cancelled before admission");
      const [tab] = await admission.invoke(() => chrome.tabs.query({ active: true, lastFocusedWindow: true }));
      if (!tab || !tab.id) throw new Error("no active tab");
      if (!admission.valid()) throw new Error("active tab lookup expired");
      const browserWindow = await chrome.windows.get(tab.windowId);
      if (!browserWindow || !browserWindow.focused) throw new Error("active browser window is not OS-focused");
      reply({ id: msg.id, ok: true, result: {
        id: tab.id, title: tab.title, url: tab.url, windowId: tab.windowId,
        windowFocused: true,
      } });
    } else if (msg.action === "activate") {
      if (!Number.isInteger(msg.tabId) || msg.tabId <= 0) throw new Error("activate requires a positive tab id");
      if (!admission || !(await admission.requestGrant())) throw new Error("tab activation cancelled before admission");
      const focusWindow = msg.focusWindow === true;
      const windowFocused = await admission.invoke(async () => {
        debuggerRevocations.assertAllowed(msg.tabId);
        const tab = await chrome.tabs.update(msg.tabId, { active: true });
        return focusWindow ? focusTabWindow(tab) : null;
      });
      reply({ id: msg.id, ok: true, result: focusWindow ? { windowFocused } : {} });
    } else if (msg.action === "navigate") {
      if (!Number.isInteger(msg.tabId) || msg.tabId <= 0) throw new Error("navigate requires a positive exact tab id");
      if (typeof msg.url !== "string" || !msg.url) throw new Error("navigate requires a non-empty URL");
      if (!admission || !admission.valid()) throw new Error("navigation expired before preparation");
      const before = await admission.wait(chrome.tabs.get(msg.tabId));
      if (!(await admission.requestGrant())) throw new Error("navigation cancelled before admission");
      const tab = await admission.invoke(() => { debuggerRevocations.assertAllowed(msg.tabId); return chrome.tabs.update(msg.tabId, { url: msg.url }); });
      if (!tab || tab.id !== msg.tabId) throw new Error("exact target tab changed during navigation dispatch");
      reply({ id: msg.id, ok: true, result: {
        id: tab.id,
        beforeUrl: before.url || "",
        url: tab.url || "",
        pendingUrl: tab.pendingUrl || "",
      } });
    } else if (msg.action === "create") {
      if (typeof msg.url !== "string" || !msg.url.trim()) throw new Error("create requires a non-empty URL");
      if (!admission || !admission.valid()) throw new Error("tab creation expired before preparation");
      if (!(await admission.requestGrant())) throw new Error("tab creation cancelled before admission");
      const tab = await admission.invoke(() => chrome.tabs.create({ url: msg.url, active: msg.active !== false }));
      if (!tab || !Number.isInteger(tab.id) || tab.id <= 0) throw new Error("created tab omitted its id");
      reply({ id: msg.id, ok: true, result: {
        id: tab.id,
        url: tab.url || null,
        pendingUrl: tab.pendingUrl || null,
        requestedUrl: msg.url,
      } });
    } else if (msg.action === "remove") {
      if (!admission || !(await admission.requestGrant())) throw new Error("tab removal cancelled before admission");
      await admission.invoke(() => { debuggerRevocations.assertAllowed(msg.tabId); return chrome.tabs.remove(msg.tabId); });
      reply({ id: msg.id, ok: true, result: {} });
    } else {
      reply({ id: msg.id, ok: false, code: "ERR_BROWSER_CAPABILITY_UNSUPPORTED", capability: `tabs.${msg.action || "unknown"}`, error: "unsupported tabs action" });
    }
  } catch (e) {
    reply(failureReply(msg.id, e));
  }
}

// Switching to a tab brings its browser window to the front, as a user's switch
// would. The OS may still refuse foreground; report only what Chrome observes.
async function focusTabWindow(tab) {
  if (!tab || !Number.isInteger(tab.windowId)) return false;
  try {
    await chrome.windows.update(tab.windowId, { focused: true });
    const browserWindow = await chrome.windows.get(tab.windowId);
    return browserWindow?.focused === true;
  } catch (_) {
    return false;
  }
}

async function activeTabId() {
  const [tab] = await chrome.tabs.query({ active: true, lastFocusedWindow: true });
  return tab && tab.id;
}
