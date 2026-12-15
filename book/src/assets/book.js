const root = document.documentElement;
root.classList.add("js");
const themeButton = document.querySelector("[data-theme-toggle]");
const menuButton = document.querySelector(".menu-button");
const contents = document.querySelector("#contents");
menuButton?.addEventListener("click", () => contents?.showModal());

function effectiveTheme() {
    return root.dataset.theme || (matchMedia("(prefers-color-scheme: dark)").matches ? "dark" : "light");
}

function syncThemeButton() {
    if (!themeButton) return;
    const theme = effectiveTheme();
    themeButton.dataset.activeTheme = theme;
    themeButton.setAttribute("aria-label", theme === "dark" ? "切換亮色主題" : "切換暗色主題");
}

syncThemeButton();
themeButton?.addEventListener("click", () => {
    const theme = effectiveTheme() === "dark" ? "light" : "dark";
    root.dataset.theme = theme;
    localStorage.setItem("book-theme", theme);
    syncThemeButton();
});

const architectureDialog = document.querySelector("#architecture-dialog");
document.querySelector("[data-architecture-open]")?.addEventListener("click", () => {
    if (architectureDialog instanceof HTMLDialogElement) architectureDialog.showModal();
});
architectureDialog?.querySelector("[data-architecture-close]")?.addEventListener("click", () => architectureDialog.close());
architectureDialog?.addEventListener("click", (event) => {
    if (event.target === architectureDialog) architectureDialog.close();
});

document.querySelectorAll("figure.data-anim").forEach((figure) => {
    const button = document.createElement("button");
    button.className = "anim-toggle";
    button.type = "button";
    button.textContent = "⏸ 暫停動畫";
    button.setAttribute("aria-pressed", "false");
    button.addEventListener("click", () => {
        const paused = figure.classList.toggle("paused");
        button.textContent = paused ? "▶ 播放動畫" : "⏸ 暫停動畫";
        button.setAttribute("aria-pressed", String(paused));
    });
    figure.append(button);
});

document.querySelectorAll("pre").forEach((pre) => {
    const button = document.createElement("button");
    button.className = "copy-button";
    button.type = "button";
    button.textContent = "複製";
    button.setAttribute("aria-label", "複製程式碼");
    button.addEventListener("click", async () => {
        const code = pre.querySelector("code")?.textContent || pre.textContent;
        await navigator.clipboard.writeText(code);
        button.textContent = "已複製";
        setTimeout(() => (button.textContent = "複製"), 1200);
    });
    pre.append(button);
});

const reader = document.querySelector(".reader");
const opening = document.querySelector(".opening");
const closing = document.querySelector(".closing");
const previous = document.querySelector(".pager [rel=prev]");
const next = document.querySelector(".pager [rel=next]");
const statusText = document.querySelector(".pager [role=status]");
const [left, right] = document.querySelectorAll(".numbers span");
const prevLink = document.querySelector(".chapter-footer a[rel=prev]");
const firstChapter = document.querySelector(".path-card");
const nextLink = firstChapter || (!closing ? document.querySelector(".chapter-footer a[rel=next]") : null);
const progressLine = document.querySelector(".progress-line");
let page = opening ? -1 : 0;
let spread = 2;
let stride = 0;
let total = 1;
let landmark;
const blocks = reader.querySelectorAll(".article > *, .path-card, .chapter-footer, .footer");

function pageOf(element) {
    if (!stride || !Number.isFinite(stride)) return 0;
    const offset = element.getBoundingClientRect().left - reader.getBoundingClientRect().left + reader.scrollLeft;
    return Math.max(0, Math.floor((offset + 1) / stride));
}

function nextLabel(last) {
    if (page < 0) return prevLink ? "開始閱讀　→" : "翻開序言　→";
    if (last < total) return "下一頁　→";
    if (closing) return "翻至封底　→";
    if (firstChapter) return "開始第零章　→";
    if (nextLink) return "下一章　→";
    return "下一頁　→";
}

function displayPage(number) {
    if (closing && number >= total) {
        page = total;
        if (opening) opening.hidden = true;
        closing.hidden = false;
        landmark = null;
        left.textContent = "";
        right.textContent = "";
        previous.disabled = false;
        next.disabled = true;
        next.textContent = "全書終";
        statusText.textContent = "封底";
        if (progressLine) progressLine.value = 1;
        return;
    }
    if (closing) closing.hidden = true;
    page = Math.floor(Math.max(0, Math.min(number, total - 1)) / spread) * spread;
    if (opening) {
        opening.hidden = number >= 0;
        if (!opening.hidden) page = -1;
    }
    reader.scrollLeft = Math.max(page, 0) * stride;
    const last = Math.min(page + spread, total);
    const bounds = reader.getBoundingClientRect();
    landmark =
        page > 0 &&
        Array.from(blocks).find((block) => {
            const rect = block.getClientRects()[0];
            return rect && rect.left >= bounds.left - 1 && rect.left < bounds.right;
        });
    left.textContent = page + 1;
    right.textContent = last > page + 1 ? last : "";
    previous.disabled = !prevLink && page === (opening ? -1 : 0);
    next.disabled = page >= 0 && last >= total && !closing && !nextLink;
    next.textContent = nextLabel(last);
    const range = last > page + 1 ? `${page + 1}–${last}` : last;
    statusText.textContent = page < 0 ? (prevLink ? "章扉" : "扉頁") : `${range} / ${total}`;
    if (progressLine) progressLine.value = page < 0 ? 0 : last / total;
}

function layoutPages() {
    const style = getComputedStyle(reader);
    const nextSpread = Number(style.columnCount);
    const width = reader.getBoundingClientRect().width;
    if (!nextSpread || !width) return;
    const onClosing = Boolean(closing && page >= total);
    spread = nextSpread;
    stride = (width + parseFloat(style.columnGap)) / spread;
    total = Math.max(1, pageOf(reader.lastElementChild) + 1);
    displayPage(onClosing ? total : landmark ? pageOf(landmark) : page);
}

function followFragment() {
    if (closing && location.hash === "#back-cover") {
        displayPage(total);
        return;
    }
    const target = document.getElementById(location.hash.slice(1));
    if (target && reader.contains(target)) displayPage(pageOf(target));
    else displayPage(location.hash === "#end" ? total - 1 : opening ? -1 : 0);
}

function navigatePrevious() {
    if (!prevLink) return;
    const destination = new URL(prevLink.href);
    if (!destination.hash) destination.hash = destination.pathname === "/" ? "#path-title" : "#end";
    location.assign(destination.href);
}

function turn(direction) {
    if (closing && page >= total) {
        if (direction < 0) displayPage(total - 1);
        return;
    }
    if (direction < 0 && page < 0) {
        navigatePrevious();
        return;
    }
    if (direction < 0 && page === 0 && !opening) {
        navigatePrevious();
        return;
    }
    if (direction > 0 && page >= 0 && page + spread >= total) {
        if (closing) {
            displayPage(total);
            return;
        }
        if (nextLink) location.assign(nextLink.href);
        return;
    }
    displayPage(page < 0 ? 0 : page + direction * spread);
}

document.querySelector("[data-start-reading]")?.addEventListener("click", () => displayPage(0));
document.querySelectorAll("[data-open-contents]").forEach((button) => {
    button.addEventListener("click", () => contents?.showModal());
});
previous.addEventListener("click", () => turn(-1));
next.addEventListener("click", () => turn(1));
document.addEventListener("keydown", (event) => {
    if (
        event.defaultPrevented ||
        event.isComposing ||
        event.altKey ||
        event.metaKey ||
        event.ctrlKey ||
        event.shiftKey ||
        document.querySelector("dialog[open]")
    )
        return;
    if (event.target?.isContentEditable || event.target?.closest?.("pre, table, figure, input, textarea, select, [contenteditable]"))
        return;
    if (event.key === "ArrowRight" || event.key === "j") {
        event.preventDefault();
        turn(1);
    } else if (event.key === "ArrowLeft" || event.key === "k") {
        event.preventDefault();
        turn(-1);
    }
});

let touch;
const book = document.querySelector("main");
book.addEventListener(
    "touchstart",
    (event) => {
        touch = event.touches.length === 1 && !event.target.closest("pre, table, figure") ? event.touches[0] : null;
    },
    { passive: true },
);
book.addEventListener(
    "touchend",
    (event) => {
        if (!touch) return;
        const end = event.changedTouches[0];
        const dx = end.clientX - touch.clientX;
        if (Math.abs(dx) > 52 && Math.abs(dx) > 2 * Math.abs(end.clientY - touch.clientY)) turn(dx > 0 ? -1 : 1);
        touch = null;
    },
    { passive: true },
);

reader.addEventListener("focusin", (event) => displayPage(pageOf(event.target)));
reader.addEventListener("toggle", layoutPages, true);
window.addEventListener("hashchange", followFragment);
book.addEventListener("click", (event) => {
    const link = event.target.closest('a[href^="#"]');
    if (!link || event.metaKey || event.ctrlKey || event.shiftKey || event.altKey) return;
    event.preventDefault();
    if (location.hash !== link.hash) history.pushState(null, "", link.hash);
    followFragment();
});
layoutPages();
followFragment();
new ResizeObserver(layoutPages).observe(reader);
document.fonts.ready.then(layoutPages);
