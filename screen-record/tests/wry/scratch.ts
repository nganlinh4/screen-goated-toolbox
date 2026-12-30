import path from "node:path";

// Nested test runners can inherit a scoped TEMP. Keep the profile shallow
// enough for WebView2 and the installed worker's own directories.
export function wryScratchParent(temp: string): string {
  const base = path.resolve(temp);
  const root = path.parse(base).root;
  const parts = base.slice(root.length).split(path.sep);
  const scope = "screen-goated-toolbox";
  const tests = "unit-tests";
  const existing = parts.findIndex((part, i) =>
    part.toLowerCase() === scope && parts[i + 1]?.toLowerCase() === tests,
  );
  if (existing >= 0) return path.join(root, ...parts.slice(0, existing + 2));
  return path.basename(base).toLowerCase() === scope
    ? path.join(base, tests)
    : path.join(base, scope, tests);
}
