import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import { runInNewContext } from "node:vm";

const read = path => readFileSync(new URL("../../" + path, import.meta.url), "utf8");
const fixture = JSON.parse(read("parity-fixtures/live-translate/word-diff.json"));
const source = read("ui-shared/live-translate/realtime_overlay/logic.js");

function span() {
  const node = { style: {}, className: "" };
  node.classList = {
    add: name => { if (!node.classList.contains(name)) node.className += " " + name; },
    contains: name => node.className.split(" ").includes(name),
  };
  return node;
}

function card(inlineDiffEnabled = true) {
  const children = [];
  const timers = new Map();
  const frames = [];
  const events = new Map();
  let selected = false, serial = 0;
  const fragment = () => ({ children: [], appendChild(node) { this.children.push(node); } });
  const withClass = name => children.filter(node => node.classList.contains(name));
  const content = {
    offsetHeight: 150, style: {},
    appendChild: node => children.push(node),
    insertBefore: (frag, node) => children.splice(children.indexOf(node), 0, ...frag.children),
    replaceChildren: frag => children.splice(0, children.length, ...frag.children),
    get childElementCount() { return children.length; },
    get textContent() { return children.map(node => node.textContent).join(""); },
    set innerHTML(markup) {
      assert.equal(markup, "placeholder");
      children.length = 0;
    },
    querySelector: selector => content.querySelectorAll(selector)[0],
    querySelectorAll: selector => children.filter(node =>
      selector.split(", ").some(part => {
        const [name, exclude] = part.split(":not(");
        return node.classList.contains(name.slice(1)) &&
          (!exclude || !node.classList.contains(exclude.slice(1, -1)));
      })),
  };
  const document = {
    getElementById: () => null, createElement: span, createDocumentFragment: fragment,
    createRange() {
      let stop;
      return {
        selectNodeContents: node => assert.equal(node, content),
        setEndBefore: node => { stop = children.indexOf(node); },
        toString: () => children.slice(0, stop).map(node => node.textContent).join(""),
        deleteContents: () => children.splice(0, stop),
      };
    },
    addEventListener: (name, fn) => events.set(name, fn),
    removeEventListener: name => events.delete(name),
  };
  const window = { getPlaceholderMarkup: () => "placeholder", getSelection: () => ({ isCollapsed: !selected, containsNode: el => el === content }) };
  const context = {
    content, document, window, inlineDiffEnabled,
    viewport: { offsetHeight: 100, scrollTop: 24 },
    isFirstText: true, previousFullText: "", currentOldTextLength: 0,
    minContentHeight: 0, targetScrollTop: 0, currentScrollTop: 0, animationFrame: null,
    requestAnimationFrame: fn => frames.push(fn),
    animateScroll: () => { context.animationFrame = null; },
    setTimeout: (fn, ms) => { timers.set(++serial, { fn, ms }); return serial; },
    clearTimeout: id => timers.delete(id),
  };
  const api = runInNewContext(source + "\n;({ tokenizeForDiff, wordDiff })", context);
  const frame = () => frames.splice(0).forEach(fn => fn());
  return {
    ...api, ...window, content, children, context, withClass, frame,
    select(value) {
      selected = value;
      const handler = events.get("selectionchange");
      events.delete("selectionchange");
      handler?.();
    },
    fire(ms) {
      for (const [id, task] of [...timers]) {
        if (task.ms === ms && timers.delete(id)) task.fn();
      }
    },
    settle() {
      frame();
      for (const [id, { fn }] of [...timers].sort((a, b) => a[1].ms - b[1].ms)) {
        if (timers.delete(id)) fn();
      }
    },
  };
}

test("shared tokenizer preserves Unicode, whitespace and complete word boundaries", () => {
  const { tokenizeForDiff, wordDiff } = card();
  for (const { text, tokens } of fixture.cases) {
    assert.deepEqual(Array.from(tokenizeForDiff(text)), tokens);
  }
  for (const { before, after, changed } of fixture.corrections) {
    const delta = wordDiff(before, after);
    assert.deepEqual(Array.from(delta?.tokens ?? []).filter(t => /\S/u.test(t)), changed);
    if (delta) assert.equal(after.slice(delta.start, delta.end), delta.tokens.join(""));
  }
});

for (const enabled of [false, true]) {
  test((enabled ? "translation" : "transcription") + " preserves committed/draft state", () => {
    const c = card(enabled);
    for (const { committed, draft, highlight } of fixture.sequence) {
      c.updateText(committed, draft);
      assert.equal(c.content.textContent, committed + draft);
      assert.deepEqual(c.withClass("diff-updating").filter(s => !s.classList.contains("settled"))
        .map(s => s.textContent), enabled ? highlight : []);
      c.settle();
      assert.equal(c.content.textContent, committed + draft);
      const committedText = c.children.filter(n => n.classList.contains("old") ||
        (n.classList.contains("commit-promoting") && n.classList.contains("settled")));
      assert.equal(committedText.map(s => s.textContent).join(""), committed);
    }
    assert.equal(c.context.viewport.scrollTop, 0);
    assert.equal(c.context.previousFullText, "");
  });
}

test("long correction creates spans for the changed word and tone boundaries", () => {
  const c = card();
  const prefix = "part ".repeat(2500);
  c.updateText(prefix, "remain here");
  c.updateText(prefix, "return here");
  assert.deepEqual(c.withClass("diff-updating").map(n => n.textContent), ["return"]);
  assert.equal(c.children.length, 3);
  c.settle();
  assert.deepEqual(c.children.map(n => n.textContent), [prefix, "return here"]);
  c.updateText("s", "ame");
  c.updateText("s", "tart");
  assert.deepEqual(c.withClass("diff-updating").map(n => n.textContent), ["s", "tart"]);
});

test("settling preserves a selection and scroll and skips stale animations after clear", () => {
  const c = card();
  const committed = "long ".repeat(200);
  c.updateText(committed, "");
  for (let i = 1; i <= 30; i++) c.updateText(committed, " tail".repeat(i));
  c.select(true);
  c.settle();
  assert.equal(c.withClass("commit-promoting").length, 200);
  assert.equal(c.withClass("appearing").length, 0);
  c.select(false);
  assert.deepEqual(c.children.map(s => s.textContent), [committed, " tail".repeat(30)]);
  assert.equal(c.context.viewport.scrollTop, 24);
  c.updateText(committed, " tail".repeat(32));
  c.frame();
  c.clearText();
  c.settle();
  assert.equal(c.children.length, 0);
  assert.equal(c.context.isFirstText, true);
  assert.equal(c.context.viewport.scrollTop, 0);
});

test("continuous draft compacts without replacing a still appearing suffix", () => {
  const c = card();
  c.updateText("committed", " draft");
  c.updateText("committed", " draft first");
  c.frame();
  c.fire(350);
  c.updateText("committed", " draft first second");
  c.frame();
  const [pending] = c.withClass("appearing");
  assert.equal(pending.textContent, " second");
  c.fire(900);
  assert.equal(c.children.length, 3);
  assert.equal(c.children[2], pending);
  assert.equal(c.content.textContent, "committed draft first second");
  c.settle();
  assert.deepEqual(c.children.map(n => n.textContent), ["committed", " draft first second"]);
});
