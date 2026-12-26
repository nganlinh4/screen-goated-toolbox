(function() {
    var authoredStyles = new WeakMap();
    var allowedElements = new Set([
        'A', 'B', 'BLOCKQUOTE', 'BR', 'CODE', 'DEL', 'DIV', 'EM', 'H1', 'H2', 'H3',
        'H4', 'H5', 'H6', 'HR', 'I', 'IMG', 'INPUT', 'LI', 'OL', 'P', 'PRE', 'S',
        'SPAN', 'STRONG', 'SUB', 'SUP', 'TABLE', 'TBODY', 'TD', 'TH', 'THEAD', 'TR', 'U', 'UL'
    ]);
    var discardedElements = new Set([
        'SCRIPT', 'STYLE', 'IFRAME', 'OBJECT', 'EMBED', 'FORM', 'META', 'LINK',
        'BASE', 'SVG', 'MATH', 'TEMPLATE', 'AUDIO', 'VIDEO'
    ]);
    function safeUrl(value, image) {
        var trimmed = value.trim();
        if (image && /^data:image\/(?:png|jpeg|gif|webp);base64,[a-z0-9+/=\s]+$/i.test(trimmed)) return true;
        try {
            var url = new URL(trimmed, document.baseURI);
            return url.protocol === 'http:' || url.protocol === 'https:';
        } catch (_error) {
            return false;
        }
    }
    function safeAttribute(element, attribute) {
        var name = attribute.name.toLowerCase();
        var tag = element.tagName;
        if (name === 'class' || name === 'title') return true;
        if (name === 'href' && tag === 'A') return safeUrl(attribute.value, false);
        if (name === 'src' && tag === 'IMG') return safeUrl(attribute.value, true);
        if (tag === 'IMG' && ['alt', 'width', 'height'].includes(name)) return true;
        if (tag === 'INPUT' && name === 'type') return attribute.value.toLowerCase() === 'checkbox';
        if (tag === 'INPUT' && ['disabled', 'checked'].includes(name)) return true;
        if (tag === 'OL' && name === 'start') return /^\d+$/.test(attribute.value);
        if ((tag === 'TD' || tag === 'TH') && ['colspan', 'rowspan'].includes(name)) return /^\d+$/.test(attribute.value);
        if ((tag === 'TD' || tag === 'TH') && name === 'style') {
            return /^\s*text-align\s*:\s*(?:left|right|center)\s*;?\s*$/i.test(attribute.value);
        }
        return false;
    }
    function safeFragment(html) {
        var template = document.createElement('template');
        template.innerHTML = html;
        for (var element of template.content.querySelectorAll('*')) {
            if (element.namespaceURI !== 'http://www.w3.org/1999/xhtml' || discardedElements.has(element.tagName)) {
                element.remove();
                continue;
            }
            if (!allowedElements.has(element.tagName)) {
                element.replaceWith(...element.childNodes);
                continue;
            }
            for (var attribute of Array.from(element.attributes)) {
                if (!safeAttribute(element, attribute)) element.removeAttribute(attribute.name);
            }
            if (element.tagName === 'INPUT') {
                if (element.getAttribute('type') !== 'checkbox') element.remove();
                else element.disabled = true;
            }
        }
        return template.content;
    }
    window.__SGT_SAFE_FRAGMENT__ = safeFragment;
    function cloneAuthored(node) {
        var clone = node.cloneNode(true);
        if (clone.nodeType === Node.ELEMENT_NODE) {
            authoredStyles.set(clone, clone.getAttribute('style'));
            for (var element of clone.querySelectorAll('*')) {
                authoredStyles.set(element, element.getAttribute('style'));
            }
        }
        return clone;
    }
    function syncAttributes(current, fresh) {
        var style = fresh.getAttribute('style');
        // Unchanged source styles must not erase the fitter/reveal runtime's state.
        var preserveStyle = authoredStyles.has(current) && authoredStyles.get(current) === style
            && current.getAttribute('class') === fresh.getAttribute('class');
        for (var index = current.attributes.length - 1; index >= 0; index--) {
            var name = current.attributes[index].name;
            if (name === 'style' && preserveStyle) continue;
            if (!fresh.hasAttribute(name)) current.removeAttribute(name);
        }
        for (var next = 0; next < fresh.attributes.length; next++) {
            var attribute = fresh.attributes[next];
            if (attribute.name === 'style' && preserveStyle) continue;
            if (current.getAttribute(attribute.name) !== attribute.value) {
                current.setAttribute(attribute.name, attribute.value);
            }
        }
        authoredStyles.set(current, style);
    }

    function compatible(current, fresh) {
        return current.nodeType === fresh.nodeType
            && (current.nodeType !== Node.ELEMENT_NODE || current.nodeName === fresh.nodeName);
    }

    function syncNode(current, fresh) {
        if (!compatible(current, fresh)) {
            current.replaceWith(cloneAuthored(fresh));
            return;
        }
        if (current.nodeType === Node.TEXT_NODE) {
            if (current.nodeValue !== fresh.nodeValue) current.nodeValue = fresh.nodeValue;
            return;
        }
        if (current.nodeType !== Node.ELEMENT_NODE) return;
        if (current.classList.contains('sgt-math')
            && fresh.classList.contains('sgt-math')
            && current.getAttribute('class') === fresh.getAttribute('class')) {
            var nextSource = fresh.textContent || '';
            if (current.dataset.sgtMathRendered === nextSource && current.querySelector('.katex')) {
                return;
            }
            delete current.dataset.sgtMathRendered;
            delete current.dataset.sgtMathSource;
        }
        syncAttributes(current, fresh);
        syncChildren(current, fresh);
    }

    function syncChildren(current, fresh) {
        var index = 0;
        while (index < fresh.childNodes.length) {
            var next = fresh.childNodes[index];
            var existing = current.childNodes[index];
            if (!existing) current.appendChild(cloneAuthored(next));
            else syncNode(existing, next);
            index++;
        }
        while (current.childNodes.length > fresh.childNodes.length) {
            current.removeChild(current.lastChild);
        }
    }

    window.__SGT_PATCH_BODY__ = function(body, html) {
        syncChildren(body, safeFragment(html));
    };

    var mathCache = new Map();
    var MATH_CACHE_LIMIT = 256;

    function mathCacheKey(el, source) {
        return (el.classList.contains('sgt-math-display') ? 'D:' : 'I:') + source;
    }

    window.__SGT_REUSE_RENDERED_MATH__ = function(currentRoot, fragment) {
        if (!currentRoot || !fragment) return;
        var existing = currentRoot.querySelectorAll('.sgt-math[data-sgt-math-rendered]');
        if (!existing.length) return;
        var pool = new Map();
        for (var i = 0; i < existing.length; i++) {
            var node = existing[i];
            if (!node.querySelector('.katex')) continue;
            var key = mathCacheKey(node, node.dataset.sgtMathRendered || '');
            var list = pool.get(key);
            if (!list) {
                list = [];
                pool.set(key, list);
            }
            list.push(node);
        }
        if (!pool.size) return;
        var incoming = fragment.querySelectorAll('.sgt-math');
        for (var j = 0; j < incoming.length; j++) {
            var fresh = incoming[j];
            var source = fresh.textContent || '';
            var freshKey = mathCacheKey(fresh, source);
            var bucket = pool.get(freshKey);
            if (bucket && bucket.length) {
                fresh.replaceWith(bucket.shift());
            }
        }
    };

    window.__SGT_RENDER_MATH__ = function(root) {
        if (!root || typeof katex === 'undefined') return false;
        var nodes = root.querySelectorAll('.sgt-math');
        var changed = false;
        for (var i = 0; i < nodes.length; i++) {
            var el = nodes[i];
            var source = el.dataset.sgtMathSource;
            if (source === undefined) source = el.textContent || '';
            if (el.dataset.sgtMathRendered === source && el.querySelector('.katex')) {
                continue;
            }
            var displayMode = el.classList.contains('sgt-math-display');
            var key = (displayMode ? 'D:' : 'I:') + source;
            var cached = mathCache.get(key);
            if (cached) {
                el.replaceChildren(cached.cloneNode(true));
                el.dataset.sgtMathSource = source;
                el.dataset.sgtMathRendered = source;
                changed = true;
                continue;
            }
            try {
                katex.render(source, el, {
                    displayMode: displayMode,
                    output: 'html',
                    throwOnError: false,
                    strict: false,
                    trust: false,
                    maxExpand: 1000,
                    maxSize: 10
                });
                el.dataset.sgtMathSource = source;
                el.dataset.sgtMathRendered = source;
                if (el.firstChild) {
                    if (mathCache.size >= MATH_CACHE_LIMIT) {
                        mathCache.delete(mathCache.keys().next().value);
                    }
                    mathCache.set(key, el.firstChild.cloneNode(true));
                }
                changed = true;
            } catch (_error) {
                el.textContent = source;
                delete el.dataset.sgtMathRendered;
                delete el.dataset.sgtMathSource;
            }
        }
        return changed;
    };

    var BLOCK_TAGS = new Set([
        'ADDRESS', 'ARTICLE', 'ASIDE', 'BLOCKQUOTE', 'DD', 'DIV', 'DL', 'DT',
        'FIELDSET', 'FIGCAPTION', 'FIGURE', 'FOOTER', 'H1', 'H2', 'H3', 'H4',
        'H5', 'H6', 'HEADER', 'HR', 'LI', 'MAIN', 'NAV', 'OL', 'P', 'PRE',
        'SECTION', 'TABLE', 'TR', 'UL'
    ]);

    function closestMathNode(node) {
        if (!node) return null;
        var el = node.nodeType === Node.ELEMENT_NODE ? node : node.parentElement;
        return el && el.closest ? el.closest('.sgt-math[data-sgt-math-source]') : null;
    }

    function serializeSelectionFragment(node, state) {
        if (!node) return;
        if (node.nodeType === Node.TEXT_NODE) {
            state.out += node.nodeValue || '';
            return;
        }
        if (node.nodeType === Node.DOCUMENT_FRAGMENT_NODE) {
            for (var c = 0; c < node.childNodes.length; c++) {
                serializeSelectionFragment(node.childNodes[c], state);
            }
            return;
        }
        if (node.nodeType !== Node.ELEMENT_NODE) return;
        if (node.classList.contains('sgt-math') && node.dataset && node.dataset.sgtMathSource !== undefined) {
            state.out += node.dataset.sgtMathSource;
            return;
        }
        if (node.tagName === 'BR') {
            state.out += '\n';
            return;
        }
        var isBlock = BLOCK_TAGS.has(node.tagName);
        if (isBlock && state.out.length > 0 && !state.out.endsWith('\n')) {
            state.out += '\n';
        }
        for (var i = 0; i < node.childNodes.length; i++) {
            serializeSelectionFragment(node.childNodes[i], state);
        }
        if ((node.tagName === 'TD' || node.tagName === 'TH') && node.nextElementSibling) {
            state.out += '\t';
        } else if (isBlock && node.nextSibling && state.out.length > 0 && !state.out.endsWith('\n')) {
            state.out += '\n';
        }
    }

    function selectionRanges(sel, root) {
        if (root && typeof sel.getComposedRanges === 'function') {
            var composed = null;
            try { composed = sel.getComposedRanges({ shadowRoots: [root] }); } catch (_e1) {}
            if (!composed || !composed.length) {
                try { composed = sel.getComposedRanges(root); } catch (_e2) {}
            }
            if (composed && composed.length) {
                var live = [];
                for (var idx = 0; idx < composed.length; idx++) {
                    var sr = composed[idx];
                    if (!sr || !sr.startContainer || !sr.endContainer) continue;
                    try {
                        var range = document.createRange();
                        range.setStart(sr.startContainer, sr.startOffset);
                        range.setEnd(sr.endContainer, sr.endOffset);
                        live.push(range);
                    } catch (_e3) {}
                }
                if (live.length) return live;
            }
        }
        var ranges = [];
        for (var i = 0; i < sel.rangeCount; i++) {
            ranges.push(sel.getRangeAt(i));
        }
        return ranges;
    }

    window.__SGT_SELECTION_TEXT__ = function(selection, root) {
        var sel = (root && typeof root.getSelection === 'function' && root.getSelection())
            || selection
            || (window.getSelection ? window.getSelection() : null);
        if (!sel) return '';
        var ranges = selectionRanges(sel, root);
        if (!ranges.length) return sel.toString();
        var parts = [];
        var touchedMath = false;
        for (var i = 0; i < ranges.length; i++) {
            var range = ranges[i];
            if (range.collapsed) continue;
            var startMath = closestMathNode(range.startContainer);
            var endMath = closestMathNode(range.endContainer);
            if (startMath && startMath === endMath) {
                touchedMath = true;
                parts.push(startMath.dataset.sgtMathSource || '');
                continue;
            }
            var expanded = range.cloneRange();
            if (startMath) expanded.setStartBefore(startMath);
            if (endMath) expanded.setEndAfter(endMath);
            var fragment = expanded.cloneContents();
            var hasMath = Boolean(fragment.querySelector && fragment.querySelector('.sgt-math[data-sgt-math-source]'));
            if (!hasMath) {
                parts.push(range.toString());
                continue;
            }
            touchedMath = true;
            var state = { out: '' };
            serializeSelectionFragment(fragment, state);
            parts.push(state.out);
        }
        if (!touchedMath) return sel.toString();
        return parts.join('\n');
    };
})();
