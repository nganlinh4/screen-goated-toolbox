// The style at which every one of `texts` fits `available` CSS pixels. Letters
// get narrower first, on the font's `wdth` axis. Only what still does not fit,
// such as a script the font cannot narrow, gets smaller, down to `smallest` of
// its size; beyond that the element's own ellipsis takes over.
function lettersThatFit(element, texts, available, { widest, narrowest, smallest = 0.8, otherAxes = '' }) {
    const ruler = element.cloneNode();
    ruler.style.cssText = 'position:absolute;visibility:hidden;max-width:none';
    element.parentNode.append(ruler);
    const widthAt = letters => {
        ruler.style.fontVariationSettings = `${otherAxes}'wdth' ${letters}`;
        return Math.max(...texts.map(text => {
            ruler.textContent = text;
            return ruler.getBoundingClientRect().width;
        }));
    };
    let low = narrowest;
    let high = widest;
    let fontSize = '';
    if (widthAt(widest) <= available) low = widest;
    else {
        const tightest = widthAt(narrowest);
        if (tightest > available) {
            const size = parseFloat(getComputedStyle(ruler).fontSize);
            fontSize = `${size * Math.max(smallest, 0.99 * available / tightest)}px`;
        } else {
            for (let step = 0; step < 8; step++) {
                const middle = (low + high) / 2;
                if (widthAt(middle) <= available) low = middle; else high = middle;
            }
        }
    }
    ruler.remove();
    return { fontVariationSettings: `${otherAxes}'wdth' ${low}`, fontSize };
}
