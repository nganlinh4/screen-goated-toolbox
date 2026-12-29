pub(crate) fn get_js() -> &'static str {
    sgt_templates::packed_str!(
        r#"
let currentRequestId = '';
let heartbeatTimer = null;
function stopHeartbeat() {
    if (heartbeatTimer !== null) clearInterval(heartbeatTimer);
    heartbeatTimer = null;
}
function select(idx) {
    stopHeartbeat();
    window.ipc.postMessage('select:' + currentRequestId + ':' + idx);
}

function dismiss() {
    stopHeartbeat();
    window.ipc.postMessage('dismiss:' + currentRequestId);
}

const grid = document.getElementById('grid');
let items = [];
const dismissBtn = document.querySelector('.dismiss-btn');

const MAX_SCALE = 1.10;
const MIN_SCALE = 1.0;
const EFFECT_RADIUS = 80;
const BASE_WEIGHT = 500;
const MAX_WEIGHT = 650;
const BASE_WIDTH = 100;
const MAX_WIDTH = 104;

let animationFrame = null;
let mouseX = -1000;
let mouseY = -1000;
let isMouseInGrid = false;
let itemCenters = new Map();

function cacheItemPositions() {
    items.forEach(item => {
        item.style.transform = 'scale(1)';
    });

    itemCenters.clear();
    items.forEach(item => {
        const rect = item.getBoundingClientRect();
        itemCenters.set(item, {
            x: rect.left + rect.width / 2,
            y: rect.top + rect.height / 2
        });
    });
}

function getItemCenter(item) {
    const cached = itemCenters.get(item);
    if (cached) return cached;

    const rect = item.getBoundingClientRect();
    const center = {
        x: rect.left + rect.width / 2,
        y: rect.top + rect.height / 2
    };
    itemCenters.set(item, center);
    return center;
}

function isMouseInRect(rect) {
    return mouseX >= rect.left && mouseX <= rect.right &&
           mouseY >= rect.top && mouseY <= rect.bottom;
}

function updateFisheye() {
    // Read every position before changing any style: alternating the two makes
    // the browser lay the page out again for each item.
    const hovered = isMouseInGrid
        ? items.find(item => isMouseInRect(item.getBoundingClientRect()))
        : undefined;
    items.forEach(getItemCenter);
    items.forEach(item => {
        if (!item.classList.contains('visible')) return;

        const center = getItemCenter(item);
        const dx = mouseX - center.x;
        const dy = mouseY - center.y;
        const distance = Math.sqrt(dx * dx + dy * dy);

        let influence = isMouseInGrid ? Math.max(0, 1 - distance / EFFECT_RADIUS) : 0;
        influence = influence * influence * (3 - 2 * influence);

        const scale = MIN_SCALE + (MAX_SCALE - MIN_SCALE) * influence;

        if (item === hovered) {
            item.classList.add('hovered');
            item.style.fontVariationSettings = '';
            item.style.letterSpacing = '';
        } else {
            item.classList.remove('hovered');
            const weight = BASE_WEIGHT + (MAX_WEIGHT - BASE_WEIGHT) * influence;
            const width = BASE_WIDTH + (MAX_WIDTH - BASE_WIDTH) * influence;
            item.style.fontVariationSettings = `'wght' ${weight.toFixed(0)}, 'wdth' ${width.toFixed(0)}, 'ROND' 100`;
            item.style.letterSpacing = '0';
        }

        item.style.transform = `scale(${scale.toFixed(3)})`;
    });
}

function onMouseMove(e) {
    mouseX = e.clientX;
    mouseY = e.clientY;

    if (!animationFrame) {
        animationFrame = requestAnimationFrame(() => {
            updateFisheye();
            animationFrame = null;
        });
    }
}

function onMouseEnter() {
    isMouseInGrid = true;
}

function onMouseLeave() {
    isMouseInGrid = false;
    mouseX = -1000;
    mouseY = -1000;

    items.forEach(item => {
        item.style.transform = 'scale(1)';
        item.style.fontVariationSettings = `'wght' ${BASE_WEIGHT}, 'wdth' ${BASE_WIDTH}, 'ROND' 100`;
        item.classList.remove('hovered');
    });
}

grid.addEventListener('mousemove', onMouseMove);
grid.addEventListener('mouseenter', onMouseEnter);
grid.addEventListener('mouseleave', onMouseLeave);

document.querySelector('.container').addEventListener('mousemove', (e) => {
    const gridRect = grid.getBoundingClientRect();
    const padding = 35;
    if (e.clientX >= gridRect.left - padding &&
        e.clientX <= gridRect.right + padding &&
        e.clientY >= gridRect.top - padding &&
        e.clientY <= gridRect.bottom + padding) {
        onMouseMove(e);
    }
});

function animateIn() {
    const windowCenterX = window.innerWidth / 2;
    const windowCenterY = window.innerHeight / 2;

    const itemsWithDistance = items.map(item => {
        const rect = item.getBoundingClientRect();
        const itemCenterX = rect.left + rect.width / 2;
        const itemCenterY = rect.top + rect.height / 2;
        const dx = itemCenterX - windowCenterX;
        const dy = itemCenterY - windowCenterY;
        const distance = Math.sqrt(dx * dx + dy * dy);
        return { item, distance };
    });

    itemsWithDistance.sort((a, b) => a.distance - b.distance);

    setTimeout(() => dismissBtn.classList.add('visible'), 0);

    // The ripple takes the same short time however many presets there are.
    const step = Math.min(12, 90 / itemsWithDistance.length);
    itemsWithDistance.forEach(({ item }, i) => {
        setTimeout(() => item.classList.add('visible'), i * step);
    });

    const totalAnimationTime = itemsWithDistance.length * step + 150;
    setTimeout(() => cacheItemPositions(), totalAnimationTime);
}

// The button outlives a request, so it must vanish without its fade: a fading
// button is still on screen when the next wheel is uncovered.
function hideDismissButton() {
    dismissBtn.style.transition = 'none';
    dismissBtn.classList.remove('visible');
    void dismissBtn.offsetWidth;
    dismissBtn.style.transition = '';
}

window.updateContent = function(itemsHtml, dismissLabel, requestId) {
    // The host repeats a request until the page answers it.
    if (currentRequestId === requestId) return;
    stopHeartbeat();
    currentRequestId = requestId;
    grid.innerHTML = itemsHtml;
    dismissBtn.innerText = dismissLabel;
    items = Array.from(document.querySelectorAll('.preset-item'));
    itemCenters.clear();

    hideDismissButton();

    window.__sgtAfterPresent(() => {
        if (currentRequestId !== requestId) return;
        window.ipc.postMessage('ready_to_show:' + requestId);
        heartbeatTimer = setInterval(() => {
            if (currentRequestId !== requestId) return;
            window.ipc.postMessage('heartbeat:' + requestId);
        }, 1000);
        setTimeout(() => requestAnimationFrame(animateIn), 16);

        setTimeout(() => {
            dismissBtn.classList.add('visible');
            items.forEach(item => item.classList.add('visible'));
        }, 300);
    });
};

window.clearContent = function(requestId) {
    if (currentRequestId !== requestId) return;
    stopHeartbeat();
    currentRequestId = '';
    grid.innerHTML = '';
    hideDismissButton();
};

document.addEventListener('keydown', (e) => {
    if (e.key === 'Escape') dismiss();
});
    "#
    )
}
