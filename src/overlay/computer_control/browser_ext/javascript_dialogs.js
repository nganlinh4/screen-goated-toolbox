// A page JavaScript dialog (alert, confirm, prompt, beforeunload) blocks its
// page: input and evaluation commands for the tab are not answered until the
// dialog closes. The registry follows each tab's open dialog from CDP events so
// that a command in flight settles at once, and later page commands are refused
// before dispatch with the dialog as observable state.
const JAVASCRIPT_DIALOG_HANDLER = "Page.handleJavaScriptDialog";
const MAX_DIALOG_MESSAGE_CHARS = 1024;

function createJavaScriptDialogs() {
  const open = new Map();
  const watchers = new Map();
  const describe = params => ({
    type: typeof params?.type === "string" ? params.type.slice(0, 32) : "unknown",
    message: typeof params?.message === "string" ? params.message.slice(0, MAX_DIALOG_MESSAGE_CHARS) : "",
  });
  function assertNoDialog(tabId) {
    const dialog = open.get(tabId);
    if (dialog) throw javaScriptDialogError(dialog, false);
  }
  return {
    record(source, method, params) {
      const tabId = source?.tabId;
      if (!Number.isInteger(tabId)) return;
      if (method === "Page.javascriptDialogOpening") {
        const dialog = describe(params);
        open.set(tabId, dialog);
        for (const notify of [...(watchers.get(tabId) || [])]) notify(javaScriptDialogError(dialog, true));
      } else if (method === "Page.javascriptDialogClosed") {
        open.delete(tabId);
      }
    },
    // Without a debugger session the closing event can no longer arrive.
    forget(tabId) { open.delete(tabId); },
    // Only the dialog handler itself is answered while a dialog is open.
    assertCommandAllowed(tabId, method) {
      if (method !== JAVASCRIPT_DIALOG_HANDLER) assertNoDialog(tabId);
    },
    assertTabReadable: assertNoDialog,
    // `opened` resolves with the error for a dialog that opens on `tabId`
    // before `stop()`.
    watch(tabId) {
      let notify = null;
      const opened = new Promise(resolve => { notify = resolve; });
      const set = watchers.get(tabId) || new Set();
      watchers.set(tabId, set);
      set.add(notify);
      return {
        opened,
        stop() {
          set.delete(notify);
          if (!set.size && watchers.get(tabId) === set) watchers.delete(tabId);
        },
      };
    },
  };
}

function javaScriptDialogError(dialog, effectMayHaveOccurred) {
  return Object.assign(new Error(`a page JavaScript ${dialog.type} dialog is open in this tab`), {
    code: "ERR_BROWSER_JAVASCRIPT_DIALOG_OPEN", dialog: { ...dialog }, effectMayHaveOccurred,
  });
}

// Dialog events are part of the Page domain. Enabling it is not awaited: a page
// already blocked by a dialog may not answer, and attachment must not wait.
function enableJavaScriptDialogEvents(tabId) {
  try {
    void debuggerCommand({ tabId }, "Page.enable", {}).catch(() => {});
  } catch (_) { /* a revoked tab sends nothing */ }
}
