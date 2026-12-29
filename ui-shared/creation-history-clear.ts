/** One request at a time. Reconcile partial failures and concurrent completions. */
export function bindHistoryClear(remove: () => Promise<void>, refresh: () => Promise<void>) {
  const button = document.querySelector<HTMLButtonElement>("#deleteAllHistory")!;
  button.addEventListener("click", async () => {
    if (button.hidden || button.disabled) return;
    button.disabled = true;
    try {
      await remove();
      await refresh();
    } finally {
      button.disabled = false;
    }
  });
  return (hasResults: boolean) => { button.hidden = !hasResults; };
}
