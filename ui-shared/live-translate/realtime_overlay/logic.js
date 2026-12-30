function createChunk(text, tone, extraClass = '') {
    const chunk = document.createElement('span');
    chunk.className = ['text-chunk', tone, extraClass].filter(Boolean).join(' ');
    chunk.textContent = text;
    return chunk;
}

function appendClassifiedText(target, text, startIndex, committedLength, extraClass = '') {
    const boundary = Math.min(text.length, Math.max(0, committedLength - startIndex));
    if (boundary) target.appendChild(createChunk(text.slice(0, boundary), 'old', extraClass));
    if (boundary < text.length) target.appendChild(createChunk(text.slice(boundary), 'new', extraClass));
}

function replaceTextChunks(frag) {
    cancelCompaction();
    content.replaceChildren(frag);
}

function rebuildStaticText(fullText, committedLength) {
    const frag = document.createDocumentFragment();
    appendClassifiedText(frag, fullText, 0, committedLength);
    replaceTextChunks(frag);
}

let settleFrame = 0;
let compactTimer = 0;

function scheduleCompaction() {
    // Last promotion delay is 320 ms and the transition lasts 420 ms.
    if (!compactTimer && content.childElementCount > 2) compactTimer = setTimeout(compactText, 900);
}

function compactText() {
    cancelCompaction();
    if (isFirstText || content.childElementCount <= 2) return;
    const selection = window.getSelection();
    if (selection && !selection.isCollapsed && selection.containsNode(content, true)) {
        document.addEventListener('selectionchange', compactText, {once: true});
        return;
    }
    if (content.textContent !== previousFullText) return;

    const pending = content.querySelector('.appearing');
    if (!pending) return rebuildStaticText(previousFullText, currentOldTextLength);

    // A continuous draft might never go idle. Replace only the prefix so
    // the recent additions keep their running transitions.
    const prefix = document.createRange();
    prefix.selectNodeContents(content);
    prefix.setEndBefore(pending);
    const frag = document.createDocumentFragment();
    appendClassifiedText(frag, prefix.toString(), 0, currentOldTextLength);
    prefix.deleteContents();
    content.insertBefore(frag, pending);
    scheduleCompaction();
}

function cancelCompaction() {
    clearTimeout(compactTimer);
    compactTimer = 0;
    document.removeEventListener('selectionchange', compactText);
}

// Settle only the latest visible spans when updates share a frame.
function animateText() {
    if (settleFrame) return;
    settleFrame = requestAnimationFrame(() => {
        settleFrame = 0;
        for (const chunk of content.querySelectorAll('.commit-promoting:not(.settled), .diff-updating:not(.settled)')) {
            chunk.classList.add('settled');
        }
        const deltas = content.querySelectorAll('.appearing:not(.show)');
        if (deltas.length) {
            for (const chunk of deltas) chunk.classList.add('show');
            setTimeout(() => {
                for (const chunk of deltas) chunk.className = 'text-chunk new';
            }, 350);
        }
        scheduleCompaction();
    });
}

function tokenizeForDiff(text) {
    return text.match(/\s+|[^\s]+/gu) || [];
}

// A match must cover complete whitespace or non-whitespace runs on both
// sides. Expand a shared partial word back into the changed range.
function tokenEdge(text, pos) {
    return pos === 0 || pos === text.length || /\s/u.test(text[pos - 1]) !== /\s/u.test(text[pos]);
}

function wordDiff(previous, next) {
    let start = 0;
    const common = Math.min(previous.length, next.length);
    while (start < common && previous.charCodeAt(start) === next.charCodeAt(start)) start++;
    while (!tokenEdge(previous, start) || !tokenEdge(next, start)) start--;

    let a = previous.length;
    let b = next.length;
    while (a > start && b > start && previous.charCodeAt(a - 1) === next.charCodeAt(b - 1)) {
        a--;
        b--;
    }
    while (!tokenEdge(previous, a) || !tokenEdge(next, b)) {
        a++;
        b++;
    }

    let before = 0;
    const scan = /\S+/gu;
    const replaced = previous.slice(start, a);
    while (scan.test(replaced)) {
        if (++before > 8) return null;
    }
    if (!before) return null;
    const tokens = tokenizeForDiff(next.slice(start, b));
    const words = tokens.filter(token => !/^\s/u.test(token));
    if (words.length !== before || !words.every(token => /^[\p{L}\p{N}'’"-]+$/u.test(token))) {
        return null;
    }
    return {start, end: b, tokens};
}

function renderCommitAdvance(fullText, previousCommittedLength, committedLength) {
    const frag = document.createDocumentFragment();

    const prefixText = fullText.substring(0, previousCommittedLength);
    const promotingText = fullText.substring(previousCommittedLength, committedLength);
    const suffixText = fullText.substring(committedLength);
    const wordMatches = Array.from(promotingText.matchAll(/[^\s]+/gu));
    const highlightableCount = wordMatches.length;
    const highlightStep = highlightableCount > 1 ? Math.min(55, 320 / (highlightableCount - 1)) : 0;
    let highlightIndex = 0;
    let localIndex = 0;

    appendClassifiedText(frag, prefixText, 0, committedLength);

    for (const match of wordMatches) {
        const wordStart = match.index ?? 0;
        const wordText = match[0];
        const gapText = promotingText.substring(localIndex, wordStart);
        if (gapText) {
            appendClassifiedText(frag, gapText, previousCommittedLength + localIndex, committedLength);
        }

        const chunk = createChunk(wordText, 'new', 'commit-promoting');
        chunk.style.transitionDelay = `${Math.round(highlightIndex * highlightStep)}ms`;
        frag.appendChild(chunk);
        highlightIndex += 1;
        localIndex = wordStart + wordText.length;
    }

    const trailingGap = promotingText.substring(localIndex);
    if (trailingGap) {
        appendClassifiedText(frag, trailingGap, previousCommittedLength + localIndex, committedLength);
    }

    appendClassifiedText(frag, suffixText, committedLength, committedLength);

    replaceTextChunks(frag);
    animateText();
}

function renderWordDiff(text, committedLength, change) {
    const frag = document.createDocumentFragment();
    appendClassifiedText(frag, text.slice(0, change.start), 0, committedLength);
    let pos = change.start;
    for (const token of change.tokens) {
        const effect = /^\s/u.test(token) ? '' : 'diff-updating';
        appendClassifiedText(frag, token, pos, committedLength, effect);
        pos += token.length;
    }
    appendClassifiedText(frag, text.slice(change.end), change.end, committedLength);
    replaceTextChunks(frag);
    animateText();
}

function clearText() {
    cancelCompaction();
    content.innerHTML = window.getPlaceholderMarkup();
    content.style.minHeight = '';
    isFirstText = true;
    minContentHeight = 0;
    targetScrollTop = 0;
    currentScrollTop = 0;
    viewport.scrollTop = 0;
    currentOldTextLength = 0;
    previousFullText = '';
}

function updateText(oldText, newText) {
    if (!oldText && !newText) return clearText();

    const fullText = oldText + newText;
    const previousCommittedLength = currentOldTextLength;
    const committedAdvanced = oldText.length > previousCommittedLength;
    isFirstText = false;

    if (committedAdvanced) {
        renderCommitAdvance(fullText, previousCommittedLength, oldText.length);
    } else if (oldText.length < previousCommittedLength &&
        (previousFullText === fullText || !previousFullText.startsWith(fullText))) {
        rebuildStaticText(fullText, oldText.length);
    } else if (previousFullText !== fullText) {
        if (previousFullText && fullText.startsWith(previousFullText)) {
            // The committed boundary stayed put. The delta is entirely draft.
            content.appendChild(createChunk(fullText.slice(previousFullText.length), 'appearing'));
            animateText();
        } else {
            const change = previousFullText && inlineDiffEnabled && wordDiff(previousFullText, fullText);
            if (change) renderWordDiff(fullText, oldText.length, change);
            else rebuildStaticText(fullText, oldText.length);
        }
    }

    currentOldTextLength = oldText.length;
    previousFullText = fullText;

    const naturalHeight = content.offsetHeight;
    if (naturalHeight > minContentHeight) {
        minContentHeight = naturalHeight;
    }
    content.style.minHeight = minContentHeight + 'px';
    const viewportHeight = viewport.offsetHeight;
    if (minContentHeight > viewportHeight) {
        const maxScroll = minContentHeight - viewportHeight;
        if (maxScroll > targetScrollTop) {
            targetScrollTop = maxScroll;
        }
    }
    if (!animationFrame) {
        animationFrame = requestAnimationFrame(animateScroll);
    }
}

window.updateText = updateText;
window.clearText = clearText;

// The transcription header uses a fixed-size canvas. The translation
// card has no canvas and never starts a frame loop.
const volumeCanvas = document.getElementById('volume-canvas');
const volumeCtx = volumeCanvas?.getContext('2d');
const BAR_WIDTH = 4;
const BAR_SPACING = 7;
const REST_HEIGHT = 3;
const MIN_FRAME_MS = 13;
const barHeights = new Array(14).fill(REST_HEIGHT);
let latestHeight = REST_HEIGHT;
let scrollProgress = 0;
let lastTime = 0;
let waveformRunning = false;

function waveformPaint(ctx, width, height) {
    const bars = ctx.createLinearGradient(0, height, 0, 0);
    bars.addColorStop(0, '#00a8e0');
    bars.addColorStop(0.5, '#00c8ff');
    bars.addColorStop(1, '#40e0ff');
    const left = ctx.createLinearGradient(0, 0, 15, 0);
    left.addColorStop(0, 'black');
    left.addColorStop(1, 'transparent');
    const right = ctx.createLinearGradient(width - 15, 0, width, 0);
    right.addColorStop(0, 'transparent');
    right.addColorStop(1, 'black');
    return {bars, left, right};
}

const volumePaint = volumeCtx && waveformPaint(volumeCtx, volumeCanvas.width, volumeCanvas.height);

function updateVolume(rms) {
    if (!volumeCtx) return;
    const lift = rms * 180;
    latestHeight = lift < 2 ? REST_HEIGHT : Math.min(volumeCanvas.height - 2, REST_HEIGHT + lift);
    if (!waveformRunning && latestHeight > REST_HEIGHT) {
        waveformRunning = true;
        lastTime = 0;
        requestAnimationFrame(drawWaveform);
    }
}

function drawWaveform(timestamp) {
    if (lastTime && timestamp - lastTime < MIN_FRAME_MS) {
        requestAnimationFrame(drawWaveform);
        return;
    }

    // One new bar every 200 ms. Discard history outside the visible window.
    scrollProgress += (lastTime ? (timestamp - lastTime) / 1000 : 0.016) / 0.2;
    lastTime = timestamp;
    const steps = Math.floor(scrollProgress);
    if (steps) {
        scrollProgress -= steps;
        const count = Math.min(steps, barHeights.length);
        barHeights.copyWithin(0, count);
        barHeights.fill(latestHeight, barHeights.length - count);
    }

    const {width, height} = volumeCanvas;
    volumeCtx.clearRect(0, 0, width, height);
    volumeCtx.fillStyle = volumePaint.bars;
    for (let i = 0; i < barHeights.length; i++) {
        const x = i * BAR_SPACING - scrollProgress * BAR_SPACING;
        if (x <= -BAR_WIDTH || x >= width) continue;
        const h = barHeights[i];
        volumeCtx.beginPath();
        volumeCtx.roundRect(x, (height - h) / 2, BAR_WIDTH, h, BAR_WIDTH / 2);
        volumeCtx.fill();
    }

    volumeCtx.save();
    volumeCtx.globalCompositeOperation = 'destination-out';
    volumeCtx.fillStyle = volumePaint.left;
    volumeCtx.fillRect(0, 0, 15, height);
    volumeCtx.fillStyle = volumePaint.right;
    volumeCtx.fillRect(width - 15, 0, 15, height);
    volumeCtx.restore();

    waveformRunning = latestHeight > REST_HEIGHT || barHeights.some(h => h > REST_HEIGHT);
    if (waveformRunning) requestAnimationFrame(drawWaveform);
}

if (volumeCtx) {
    waveformRunning = true;
    requestAnimationFrame(drawWaveform);
}
window.updateVolume = updateVolume;
