import { createHash } from "node:crypto";
import { readdir, readFile } from "node:fs/promises";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { defineConfig, type Plugin, type UserConfig } from "vite";
import hljs from "highlight.js/lib/core";
import json from "highlight.js/lib/languages/json";
import shell from "highlight.js/lib/languages/shell";
import typescript from "highlight.js/lib/languages/typescript";
import xml from "highlight.js/lib/languages/xml";
import yaml from "highlight.js/lib/languages/yaml";
import { chapters, planned } from "./src/chapters.js";

hljs.registerLanguage("json", json);
hljs.registerLanguage("sh", shell);
hljs.registerLanguage("ts", typescript);
hljs.registerLanguage("xml", xml);
hljs.registerLanguage("yaml", yaml);

const bookRoot = dirname(fileURLToPath(import.meta.url));
const out = resolve(process.env.BOOK_OUT_DIR || join(bookRoot, "dist"));
const origin = "https://tiny-agent.geminixiang.com";
const repo = "https://github.com/geminixiang/tiny-agent";
const escape = (value: string): string =>
    String(value).replaceAll("&", "&amp;").replaceAll('"', "&quot;").replaceAll("<", "&lt;").replaceAll(">", "&gt;");
const cspHash = (content: string): string => `'sha256-${createHash("sha256").update(content).digest("base64")}'`;

function architectureCsp(html: string): { scripts: string; styles: string } {
    const scripts = [...html.matchAll(/<script([^>]*)>([\s\S]*?)<\/script>/g)]
        .filter((match) => !match[1].includes("type="))
        .map((match) => cspHash(match[2]));
    const styles = [...html.matchAll(/<style[^>]*>([\s\S]*?)<\/style>/g)].map((match) => cspHash(match[1]));
    return { scripts: scripts.join(" "), styles: styles.join(" ") };
}

function chapterGroups(current: string) {
    let part = "";
    return chapters
        .map((chapter, index) => {
            const heading = chapter.part === part ? "" : `<li class="nav-part">${escape((part = chapter.part))}</li>`;
            return `${heading}<li><a href="/${chapter.slug}/"${chapter.slug === current ? ' aria-current="page"' : ""}><span class="chapter-number">${String(index).padStart(2, "0")}</span> <span>${escape(chapter.title)}</span></a></li>`;
        })
        .join("");
}

function layout({ title, description, path, current = "", body, assets, opening = "", closing = "", type = "article" }) {
    const canonical = `${origin}${path}`;
    return `<!doctype html>
<html lang="zh-Hant-TW">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width,initial-scale=1">
<meta name="color-scheme" content="light dark">
<title>${escape(title)}｜tiny-agent Book</title>
<meta name="description" content="${escape(description)}">
<link rel="canonical" href="${canonical}">
<link rel="icon" type="image/png" sizes="64x64" href="/assets/${assets.favicon}">
<meta property="og:type" content="${type === "home" ? "website" : "article"}">
<meta property="og:title" content="${escape(title)}｜tiny-agent Book">
<meta property="og:description" content="${escape(description)}">
<meta property="og:url" content="${canonical}">
<script src="/assets/${assets.theme}"></script>
<link rel="stylesheet" href="/assets/${assets.css}">
<script src="/assets/${assets.js}" defer></script>
</head>
<body>
<a class="skip-link" href="#main">跳到主要內容</a>
<header class="topbar">
<a class="brand" href="/">tiny-agent</a>
<button class="menu-button" type="button" aria-haspopup="dialog" aria-controls="contents">☰　全書目次</button>
<span class="topbar-spacer"></span>
<a class="icon-button" href="${repo}" aria-label="GitHub repository"><svg viewBox="0 0 16 16" width="18" height="18" fill="currentColor" aria-hidden="true"><path d="M8 0C3.58 0 0 3.58 0 8c0 3.54 2.29 6.53 5.47 7.59.4.07.55-.17.55-.38 0-.19-.01-.82-.01-1.49-2.01.37-2.53-.49-2.69-.94-.09-.23-.48-.94-.82-1.13-.28-.15-.68-.52-.01-.53.63-.01 1.08.58 1.23.82.72 1.21 1.87.87 2.33.66.07-.52.28-.87.51-1.07-1.78-.2-3.64-.89-3.64-3.95 0-.87.31-1.59.82-2.15-.08-.2-.36-1.02.08-2.12 0 0 .67-.21 2.2.82.64-.18 1.32-.27 2-.27.68 0 1.36.09 2 .27 1.53-1.04 2.2-.82 2.2-.82.44 1.1.16 1.92.08 2.12.51.56.82 1.27.82 2.15 0 3.07-1.87 3.75-3.65 3.95.29.25.54.73.54 1.48 0 1.07-.01 1.93-.01 2.2 0 .21.15.46.55.38A8.01 8.01 0 0 0 16 8c0-4.42-3.58-8-8-8z"/></svg></a>
<button class="icon-button theme-button" type="button" data-theme-toggle aria-label="切換主題"><svg class="icon-sun" viewBox="0 0 24 24" width="18" height="18" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" aria-hidden="true"><circle cx="12" cy="12" r="4.2"/><path d="M12 2.5v2.4M12 19.1v2.4M4.9 4.9l1.7 1.7M17.4 17.4l1.7 1.7M2.5 12h2.4M19.1 12h2.4M4.9 19.1l1.7-1.7M17.4 6.6l1.7-1.7"/></svg><svg class="icon-moon" viewBox="0 0 24 24" width="18" height="18" fill="currentColor" aria-hidden="true"><path d="M20.6 15.3a8.6 8.6 0 0 1-10.9-10.9 1 1 0 0 0-1.3-1.2A10.6 10.6 0 1 0 21.8 16.6a1 1 0 0 0-1.2-1.3z"/></svg></button>
</header>
<dialog class="sidebar" id="contents" aria-label="全書目次" closedby="any">
<form method="dialog"><strong>全書目次</strong><button class="icon-button" aria-label="關閉目次">×</button></form>
<nav aria-label="全書章節"><ol class="chapter-nav">${chapterGroups(current)}</ol></nav>
</dialog>
<main id="main" tabindex="-1">
${opening}
<div class="paper">
<div class="folio" aria-hidden="true"><span>${current ? escape(title) : "tiny-agent"}</span><span>${current ? "tiny-agent" : "從第一性原理打造可靠 AI Agent"}</span></div>
<div class="reader">${body}<footer class="footer">MIT © 2026 Ying Xiang · <a href="${repo}">Source on GitHub</a></footer></div>
<div class="folio numbers" aria-hidden="true"><span></span><span></span></div>
</div>
${closing}
</main>
<progress class="progress-line" aria-label="本章閱讀進度" max="1" value="0"></progress>
<nav class="pager" aria-label="翻頁">
<button type="button" rel="prev" aria-keyshortcuts="ArrowLeft k">←　上一頁</button>
<span role="status"></span>
<button type="button" rel="next" aria-keyshortcuts="ArrowRight j">下一頁　→</button>
</nav>
</body>
</html>`;
}

function decodeCode(value: string) {
    return value
        .replaceAll("&lt;", "<")
        .replaceAll("&gt;", ">")
        .replaceAll("&quot;", '"')
        .replaceAll("&#39;", "'")
        .replaceAll("&amp;", "&");
}

const calloutArt = {
    tip: `<svg class="callout-art" viewBox="0 0 48 48" width="44" height="44" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M22 15v-4"/><path d="M22 6l1.3 2.7L26 10l-2.7 1.3L22 14l-1.3-2.7L18 10l2.7-1.3Z" fill="currentColor" stroke="none"/><path d="M33 13a3 3 0 0 1 5.6-1 2.4 2.4 0 0 1 .4 4.7H32.5a2.3 2.3 0 0 1 .5-3.7Z"/><rect x="8" y="21" width="4" height="10" rx="1.8"/><rect x="12" y="16" width="22" height="17" rx="5"/><circle cx="19" cy="24" r="1.4" fill="currentColor" stroke="none"/><circle cx="27" cy="24" r="1.4" fill="currentColor" stroke="none"/><path d="M20.5 28.2c1.4 1.1 3.6 1.1 5 0"/><path d="M16 33v4a2 2 0 0 0 2 2h10a2 2 0 0 0 2-2v-4"/><path d="M19 39v3M27 39v3"/></svg>`,
    reading: `<svg class="callout-art" viewBox="0 0 48 48" width="44" height="44" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M24 13v-4"/><circle cx="24" cy="7.5" r="1.8"/><rect x="13" y="13" width="22" height="15" rx="4.5"/><circle cx="20" cy="20.5" r="1.3" fill="currentColor" stroke="none"/><circle cx="28" cy="20.5" r="1.3" fill="currentColor" stroke="none"/><path d="M9 32c5-1.6 10-1 15 1.8C29 31 34 30.4 39 32v9.5c-5-1.5-10-.8-15 1.7-5-2.5-10-3.2-15-1.7Z"/><path d="M24 33.8v9.4M13.5 35.5l6.5 1.2M34.5 35.5l-6.5 1.2"/></svg>`,
    warning: `<svg class="callout-art" viewBox="0 0 48 48" width="44" height="44" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M18 16v-3.5"/><circle cx="18" cy="10.5" r="1.6"/><rect x="8" y="16" width="20" height="16" rx="4.5"/><circle cx="14.5" cy="23.5" r="1.3" fill="currentColor" stroke="none"/><circle cx="21.5" cy="23.5" r="1.3" fill="currentColor" stroke="none"/><path d="M15.5 28h5"/><path d="M13 32v5M23 32v5"/><path d="M36 14l8 14a1.6 1.6 0 0 1-1.4 2.4h-16A1.6 1.6 0 0 1 25.2 28l8-14a1.6 1.6 0 0 1 2.8 0Z"/><path d="M34.6 20v4.2"/><circle cx="34.6" cy="27.2" r="1" fill="currentColor" stroke="none"/></svg>`,
};

function decorateCallouts(content: string) {
    return content.replace(/<aside class="(note|warning)"([^>]*)>([\s\S]*?)<\/aside>/g, (_, kind, attrs, inner) => {
        const isReading = kind === "note" && /<strong>\s*(?:對照|延伸閱讀)/.test(inner);
        const variant = kind === "warning" ? "warning" : isReading ? "reading" : "tip";
        const label = kind === "warning" ? "注意" : isReading ? "延伸" : "提示";
        return `<aside class="${kind} callout callout-${variant}"${attrs}><div class="callout-badge" aria-hidden="true">${calloutArt[variant]}<span>${label}</span></div><div class="callout-body">${inner}</div></aside>`;
    });
}

function wrapTables(content: string) {
    return content.replace(/<table\b[\s\S]*?<\/table>/g, (table) => `<div class="table-wrap">${table}</div>`);
}

function highlightCodeBlocks(content: string) {
    return content.replace(/<pre data-lang="([^"]+)"><code>([\s\S]*?)<\/code><\/pre>/g, (_, language, code) => {
        const source = decodeCode(code);
        const highlighted = language === "text" ? escape(source) : hljs.highlight(source, { language }).value;
        return `<pre data-lang="${language}"><code class="hljs language-${language}">${highlighted}</code></pre>`;
    });
}

function extractToc(content: string) {
    const headings = [...content.matchAll(/<h2 id="([^"]+)">([\s\S]*?)<\/h2>/g)];
    if (!headings.length) return "";
    const items = headings.map(([, id, html]) => `<a href="#${id}">${html.replace(/<[^>]+>/g, "")}</a>`).join("");
    return `<nav class="chapter-toc" aria-label="本章節點"><p class="chapter-toc-label">本章節點</p>${items}</nav>`;
}

function takeawaysBox(takeaways: string[]) {
    if (!takeaways?.length) return "";
    const items = takeaways.map((item) => `<li>${escape(item)}</li>`).join("");
    return `<aside class="takeaways"><p class="takeaways-label">本章重點</p><ul>${items}</ul></aside>`;
}

function articlePage(chapter, index: number, content: string, assets) {
    const previous = chapters[index - 1];
    const next = chapters[index + 1];
    const navigation = `<nav class="chapter-footer" aria-label="章節前後導覽">
${previous ? `<a rel="prev" href="/${previous.slug}/"><small>上一章</small> ${escape(previous.title)}</a>` : `<a rel="prev" href="/#path-title"><small>回到目次</small> 全書學習路徑</a>`}
${next ? `<a rel="next" href="/${next.slug}/"><small>下一章</small> ${escape(next.title)}</a>` : `<a rel="next" href="#back-cover"><small>全書終</small> 翻至封底</a>`}
</nav>`;
    const closing = next
        ? ""
        : `<section class="closing" id="back-cover" aria-label="封底" hidden>
<div class="colophon">
<small>全書終　／　FIN</small>
<div><h2>tiny-agent</h2><p class="colophon-motto">小而深的核心，清楚的邊界。</p><p class="colophon-note">從第一性原理到四語言正式實作的開源 AI Agent 工程書。</p></div>
<div class="ornament" aria-hidden="true">✧</div>
<small>TypeScript　·　Go　·　Python　·　Rust</small>
<p class="colophon-meta">MIT © 2026 Ying Xiang</p>
<div class="colophon-actions"><button class="closing-link" type="button" data-open-contents>開啟全書目次</button><a class="closing-link" href="${repo}">GitHub 原始碼</a></div>
</div>
<div class="scene scene-closing"><img src="/assets/${assets.hero}" alt="延伸向海天交界的開闊天空" loading="lazy" width="1915" height="821"></div>
</section>`;
    return layout({
        title: chapter.title,
        description: chapter.description,
        path: `/${chapter.slug}/`,
        current: chapter.slug,
        assets,
        opening: `<header class="opening chapter-opening">
<div class="chapter-title">
<p class="chapter-mark"><span aria-label="第 ${index} 章">${String(index).padStart(2, "0")}</span>${escape(chapter.part)}</p>
<h1>${escape(chapter.title)}</h1>
<div class="chapter-rule" aria-hidden="true">✧</div>
<p class="synopsis">${escape(chapter.description)}</p>
<p class="chapter-time">約 ${chapter.minutes} 分鐘　·　第 ${index + 1} / ${chapters.length} 章</p>
<button class="opening-action" type="button" data-start-reading>翻開正文　→</button>
</div>
</header>`,
        closing,
        body: `<article class="article">${takeawaysBox(chapter.takeaways)}${extractToc(content)}${highlightCodeBlocks(wrapTables(decorateCallouts(content)))}</article>${navigation}`,
    });
}

function homePage(assets) {
    const total = chapters.reduce((sum, chapter) => sum + chapter.minutes, 0);
    const cards = chapters
        .map(
            (chapter, index) =>
                `<a class="path-card" href="/${chapter.slug}/"><span class="index">${String(index).padStart(2, "0")}</span> <span><h2>${escape(chapter.title)}</h2><p>${escape(chapter.description)}</p></span> <time>${chapter.minutes} 分鐘</time></a>`,
        )
        .join("");
    return layout({
        title: "從第一性原理打造可靠 AI Agent",
        description:
            "寫給軟體工程師的繁體中文 AI Agent 工程書：從精簡的 tiny-agent 核心閉環、Tools 與 Context 開始，一路走到可恢復的 Session、測試、安全邊界與可觀測性。",
        path: "/",
        type: "home",
        assets,
        opening: `<div class="opening">
<div class="scene"><img src="/assets/${assets.hero}" alt="背著小包的機器人站在山丘上，望向海天交界" fetchpriority="high" width="1915" height="821"></div>
<div class="titlepage">
<small>繁體中文開源工程書　／　全 ${chapters.length} 章</small>
<div><h1>tiny-agent</h1><p>從第一性原理打造可靠的 AI Agent</p></div>
<div class="ornament" aria-hidden="true">✧</div>
<small>TypeScript　·　Go　·　Python　·　Rust</small>
<a href="#path-title">翻開目次　→</a>
</div></div>`,
        body: `<article class="article home-intro"><p class="eyebrow">序</p><h2>從精簡核心出發，理解 AI Agent 的真實取捨</h2><p class="deck">這不是功能清單，也不是提示詞技巧大全。我們先用共同語言看清楚模型實際收到什麼，再從極簡的 tiny-agent 核心迴圈、工具與上下文管理出發，逐步拆解崩潰復原、取消競爭、自動壓縮、測試安全與追蹤投影。</p><div class="meta"><span>全 ${chapters.length} 章</span> <span>約 ${total} 分鐘</span> <span>TypeScript 為主・對照 Go / Python / Rust</span></div><p><a href="/${chapters[0].slug}/">從第零章開始閱讀 →</a></p><figure class="step-flow" id="fig-home-map" aria-labelledby="fig-home-map-caption"><ol><li><span class="step-label">第零、一部</span><p>共同語言與最小閉環</p></li><li class="step-arrow" aria-hidden="true">→</li><li><span class="step-label">第二部</span><p>工具防線與漸進上下文</p></li><li class="step-arrow" aria-hidden="true">→</li><li><span class="step-label">第三部</span><p>意圖落盤、復原與壓縮</p></li><li class="step-arrow" aria-hidden="true">→</li><li><span class="step-label">第四部</span><p>測試、隔離與追蹤投影</p></li></ol><figcaption id="fig-home-map-caption">全書閱讀路線：前半本建立簡易 tiny-agent 的核心直覺，後半本直面真實執行與上線壓力。</figcaption></figure><section class="path" aria-labelledby="path-title"><h2 id="path-title">全書目次</h2>${cards}</section><aside class="acknowledgement"><h2>感謝 Pi 帶來的啟發</h2><p>本書與 tiny-agent 的許多核心取捨受到 <a href="https://github.com/earendil-works/pi">Pi</a> 啟發，特別是精簡的 agent loop、Tool 介面、skills 漸進載入與 compaction 設計。tiny-agent 不是 Pi 的 fork，而是獨立的四語言教學實作，並延伸出跨語言一致的 Session 復原與 lifecycle 契約。</p></aside><p class="version-note">本書內容對照 repository 目前正式程式碼，以 TypeScript 作為主要閱讀入口；四語言細節請以原始碼為準。</p><section class="planned"><h2 id="planned-title">後續規劃主題</h2><p>以下為預計補充的延伸篇，先公開方向，不建立空白章節。</p><ul>${planned.map((item) => `<li>${escape(item)}</li>`).join("")}</ul></section></article>`,
    });
}

function bookPlugin(): Plugin {
    const imageSizes = new Map<string, string>();
    const assetRefs = new Map();
    let assetCount = 0;

    return {
        name: "tiny-agent-book",
        enforce: "pre",
        resolveId(id) {
            if (id === "virtual:book") return "\0virtual:book";
        },
        load(id) {
            if (id === "\0virtual:book") return "export default {};";
        },
        async buildStart() {
            const assetsDir = join(bookRoot, "src/assets");
            for (const fileName of await readdir(assetsDir)) {
                const source = await readFile(join(assetsDir, fileName));
                if (fileName.endsWith(".png")) {
                    imageSizes.set(fileName, `width="${source.readUInt32BE(16)}" height="${source.readUInt32BE(20)}"`);
                }
                assetRefs.set(fileName, this.emitFile({ type: "asset", name: fileName, source }));
            }
            assetCount = assetRefs.size;
        },
        async generateBundle(_, bundle) {
            for (const [fileName, item] of Object.entries(bundle)) {
                if (item.type === "chunk") delete bundle[fileName];
            }

            const assetMap = new Map([...assetRefs].map(([name, ref]) => [name, this.getFileName(ref)]));
            const assetName = (name: string) => assetMap.get(name)?.split("/").at(-1);
            const assets = {
                css: assetName("styles.css"),
                js: assetName("book.js"),
                theme: assetName("theme.js"),
                favicon: assetName("favicon.png"),
                hero: assetName("hero.png"),
            };
            const emit = (fileName: string, source: string) => this.emitFile({ type: "asset", fileName, source });

            emit("index.html", homePage(assets));
            for (const [index, chapter] of chapters.entries()) {
                let content = await readFile(join(bookRoot, "src/chapters", chapter.file), "utf8");
                content = content.replaceAll(/src="<!-- ASSET:([a-zA-Z0-9._-]+) -->"/g, (_, rawName) => {
                    const hashed = assetMap.get(rawName);
                    if (!hashed) throw new Error(`Chapter ${chapter.file} references missing asset: ${rawName}`);
                    return `src="/${hashed}" ${imageSizes.get(rawName)}`;
                });
                emit(`${chapter.slug}/index.html`, articlePage(chapter, index, content, assets));
            }

            const architectureSource = await readFile(resolve(bookRoot, "../docs/tiny-ts-architecture.html"), "utf8");
            const architectureHtml = architectureSource
                .replace("      padding: 2rem;", "      padding: 1rem;")
                .replace("      max-width: var(--archify-reader-width, 1440px);", "      max-width: none;");
            const architectureHashes = architectureCsp(architectureHtml);
            emit("00-foundations/architecture/index.html", architectureHtml);

            const urls = ["/", ...chapters.map((chapter) => `/${chapter.slug}/`), "/00-foundations/architecture/"];
            emit(
                "sitemap.xml",
                `<?xml version="1.0" encoding="UTF-8"?>\n<urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9">\n${urls.map((path) => `  <url><loc>${origin}${path}</loc></url>`).join("\n")}\n</urlset>\n`,
            );
            emit("robots.txt", `User-agent: *\nAllow: /\nSitemap: ${origin}/sitemap.xml\n`);
            emit(
                "404.html",
                layout({
                    title: "找不到頁面",
                    description: "這個頁面不存在。",
                    path: "/404.html",
                    assets,
                    body: `<article class="article"><p class="eyebrow">404</p><h1>這裡沒有章節</h1><p class="deck">連結可能已經改變，回到全書目次繼續閱讀。</p><p><a href="/">返回全書目次 →</a></p></article>`,
                }),
            );
            emit(
                "_headers",
                `/*\n  X-Content-Type-Options: nosniff\n  Referrer-Policy: strict-origin-when-cross-origin\n  Permissions-Policy: camera=(), microphone=(), geolocation=(), payment=()\n  Content-Security-Policy: default-src 'self'; script-src 'self' https://static.cloudflareinsights.com ${architectureHashes.scripts}; style-src 'self' ${architectureHashes.styles}; img-src 'self' data: blob:; font-src 'self' data:; connect-src https://cloudflareinsights.com; frame-src 'self' https://www.youtube.com; object-src 'self'; frame-ancestors 'self'; base-uri 'self'; form-action 'self'\n\n/assets/*\n  Cache-Control: public, max-age=31536000, immutable\n`,
            );
            emit("_redirects", "/index.html / 301\n");
            emit(
                "search-index.json",
                JSON.stringify(
                    chapters.map(({ slug, title, description, part }) => ({ slug, title, description, part })),
                    null,
                    2,
                ),
            );
        },
        writeBundle() {
            console.log(`Built ${chapters.length + 1} pages with ${assetCount} assets in ${out}`);
        },
    };
}

const config: UserConfig = {
    build: {
        outDir: out,
        emptyOutDir: true,
        rollupOptions: {
            input: "virtual:book",
            output: { assetFileNames: "assets/[name].[hash][extname]" },
        },
    },
    plugins: [bookPlugin()],
};

export default defineConfig(config);
