"use strict";
const element = id => document.getElementById(id);
const query = element("query"), language = element("language");
const pages = element("pages"), back = element("back"), statusText = element("status");
const send = (action, fields = {}) => window.ipc.postMessage(JSON.stringify({action, ...fields}));
for (const edge of ["n", "s", "e", "w", "nw", "ne", "sw", "se"]) {
    const grip = document.createElement("div");
    grip.className = "grip";
    grip.dataset.edge = edge;
    grip.style.cursor = edge + "-resize";
    grip.onmousedown = event => {
        if (event.button !== 0) return;
        event.preventDefault();
        send("resize", {edge});
    };
    document.body.append(grip);
}
const tags = new Set("section header div p h2 h3 ol ul li span small b strong i em u s br hr blockquote table tbody tr td th sup sub ruby rt details summary".split(" "));
const styles = "color background-color font-size font-weight font-style text-decoration border border-color border-radius margin margin-left margin-top padding-left padding-right padding-top padding-bottom text-align".split(" ");
let revision = 0, pinned = false, current = null, pending = null;
let inFlight = null, composing = false;
let timing = false, probe = false;
const history = [];
const tools = element("tools");
const copy = element("copy");
copy.onclick = () => {
    const text = current?.data.context || query.value;
    if (text) send("copy", {text});
};
const navigation = settingsNavigation(tools,element,send);
const recordings = localAudio(element, send, () => current, statusText);
const translations = localTranslation(element, send, () => current);
const appearance = profileAppearance(element);
const cards = ankiCards(element, send, statusText, recordings);
const popupPreview = settingsPreview(element, send);
const editor = layoutEditor(() => popupPreview.page() || current, () => language.value, (language, name, layout) =>
    send("preset", {language, name, layout}));

const visits = historyBrowser(element, send, item => {
    const profile = Object.keys(profiles).find(id => profiles[id].language === item.language);
    const id = profiles[language.value]?.language === item.language ? language.value : profile;
    if (!id) { statusText.textContent = "Profile unavailable."; return; }
    if (id !== language.value) {
        language.value = id;
        restoredVisit = item;
        changeProfile("select");
    } else lookup(item.form, {profile:id, nested:true, restored:item});
});
let restoredVisit = null;

function painted(id, start) {
    const layout = current?.layout || "";
    if (!timing) return;
    const ready = [document.fonts.ready];
    let playback;
    if (probe && current) {
        const play = current.article.querySelector(".play-clip");
        if (play?.dataset.recording && id) ready.push(recordings.exercise(play).then(result => { playback = result; }));
        for (const image of current.article.querySelectorAll("img")) ready.push(image.decode().catch(() => {}));
    }
    requestAnimationFrame(() => Promise.all(ready).then(() => requestAnimationFrame(() => {
        const page = probe && id && current ? {text: current.article.innerText, playback, layout,
            pitch: [...current.article.querySelectorAll(".mora")].map(m => [m.textContent, m.className]),
            ruby: [...current.article.querySelectorAll("h2 rt")].map(rt => rt.textContent),
            kanji: [...current.article.querySelectorAll("button.kanji")].map(b => b.textContent),
            headings: [...current.article.querySelectorAll("h2")].map(h => [h.textContent, h.dir]),
            senses: [...current.article.querySelectorAll("li")].map(li => getComputedStyle(li).direction),
            images: [...current.article.querySelectorAll("img")].map(i => [i.alt, i.naturalWidth, i.naturalHeight]), span: current.data.span,
            ids: current.data.entries.map(entry => entry.id), language: current.profile, active:language.value, matches:current.data.matches, query: query.value} : undefined;
        send("painted", {id, elapsed: performance.now() - start, probe:page});
    })));
}

// Parse in an inert template. Only copy display elements into the live document.
function content(html, images = {}) {
    const template = document.createElement("template");
    template.innerHTML = html;
    function copy(node) {
        if (node.nodeType === Node.TEXT_NODE) return document.createTextNode(node.data);
        const tag = node.localName;
        if (tag === "img") {
            const src = node.getAttribute("src");
            if (Object.hasOwn(images, src) && images[src].startsWith("data:image/png;base64,")) {
                const image = document.createElement("img");
                image.src = images[src];
                image.alt = node.getAttribute("alt") || "";
                for (const attr of ["width", "height"]) {
                    if (node.hasAttribute(attr) && node[attr] > 0) image[attr] = node[attr];
                }
                return image;
            }
        }
        if (!tag || ["style", "script", "iframe", "object", "img", "svg", "math"].includes(tag))
            return document.createDocumentFragment();
        const href = tag === "a" ? node.getAttribute("href") || "" : "";
        const result = document.createElement(tags.has(tag) ? tag : "span");
        if (tag === "section" && node.hasAttribute("data-dictionary")) result.dataset.dictionary = node.dataset.dictionary;
        if (tag === "section" && node.hasAttribute("data-group")) result.dataset.group = "";
        if (["headword", "dictionaries"].includes(node.dataset?.slot)) result.dataset.slot = node.dataset.slot;
        if (["rtl", "ltr", "auto"].includes(node.dir)) result.dir = node.dir;
        if (["en","tr"].includes(node.lang)) result.lang = node.lang;
        if (node.className && typeof node.className === "string") result.className = node.className;
        if (tag === "span" && ["frequency","tr-grammar-tag"].includes(node.className)) result.title = node.title;
        if (tag === "details") result.open = node.open;
        if (tag === "ol" && node.hasAttribute("start")) result.start = node.start;
        for (const key of styles) {
            const value = node.style?.getPropertyValue(key);
            if (value && (!/[()\\]/.test(value) || /^rgba?\([\d.,%\s]+\)$/.test(value)))
                result.style.setProperty(key, value);
        }
        for (const child of node.childNodes) result.append(copy(child));
        if (/^suggest:\d+$/.test(href)) {
            const button = document.createElement("button");
            button.className = "suggestion";
            button.textContent = result.textContent;
            button.addEventListener("click", () => lookup(button.textContent, {nested:true}));
            return button;
        }
        return result;
    }
    const output = document.createDocumentFragment();
    for (const child of template.content.childNodes) output.append(copy(child));
    return output;
}

function matchTabs() {
    const nav = element("matches");
    const choices = current?.data.matches;
    nav.hidden = !choices?.length || current.fromHover;
    nav.replaceChildren();
    if (nav.hidden) return;
    for (const id of choices) {
        const tab = document.createElement("button");
        const profile = profiles[id];
        const code = (profile.language || id).toUpperCase();
        tab.textContent = profile.name ? code + " · " + profile.name : code;
        tab.setAttribute("aria-current", String(id === current.profile));
        tab.onclick = () => {
            if (id !== current.profile) lookup(current.data.context, {preferred:id});
        };
        nav.append(tab);
    }
}
function controls() {
    matchTabs();
    if (!probe) cards.check(current);
    recordings.display();
    translations.display();
    if (current?.sentence) current.sentence.hidden = !pinned || !current.fromHover;
    element("scan").disabled = pinned || Boolean(dictionaries.dataset.busy);
    copy.hidden = !current?.data.display?.copyButton || !current?.data.context || Boolean(current.kanjiPanel);
    copy.disabled = !current;
    copy.title = current ? "Copy sentence\n\n" + (current.data.context || current.data.text) : "Copy sentence";
    const display = current?.data.display || profiles?.[language.value]?.display;
    back.hidden = display?.backButton === false || (!history.length && !current?.kanjiPanel);
    element("dismiss").hidden = display?.closeButton === false;
    document.body.classList.toggle("from-hover", Boolean(current?.fromHover));
    displayMode(document.body, current);
}

function displayMode(root, page) {
    root.classList.toggle("preview", Boolean(page?.preview));
    root.classList.toggle("compact", Boolean(page?.preview && page.data.display?.compactPreview !== false));
    if (page?.data.display) {
        const mode = page.preview ? "preview" : "pinned";
        for (const key of ["Pitch", "Frequency", "PartsOfSpeech", "Grammar", "Inflections"])
            page.article.classList.toggle("hide" + key, !page.data.display[mode + key]);
        page.article.classList.toggle("hideRuby", !page.data.display.definitionFurigana);
    }
}

async function fit(placeAtSource = false) {
    const page = current;
    if (!page?.fromHover) { send("fit", {height:null}); return; }
    await document.fonts.ready;
    if (page !== current || !page.fromHover) return;
    const chrome = document.body.getBoundingClientRect().height - pages.getBoundingClientRect().height;
    const height = Math.ceil(page.article.firstElementChild.getBoundingClientRect().height + chrome);
    // Use the same compact and pinned bounds as QuickLookupWindow.
    const anchor = page.data.anchor;
    send("fit", {height: Math.min(anchor?.area[3] ?? screen.availHeight, 340, Math.max(page.preview ? 72 : 190, height)),
        anchor: placeAtSource && page.preview ? anchor : null, generation: page.data.generation || undefined});
}

function closeKanji(page = current) {
    if (!page?.kanjiPanel) return;
    page.kanjiPanel.remove();
    page.kanjiPanel = null;
    page.article.firstElementChild.hidden = false;
    page.article.scrollTop = page.previousScroll;
    if (page.previousSelection) getSelection().setBaseAndExtent(...page.previousSelection);
    if (!page.sample) controls();
}

function kanjiLine(body, label, values, examples = false) {
    const line = document.createElement("p");
    if (label) {
        const small = document.createElement("small");
        small.textContent = label;
        line.append(small, " ");
    }
    const group = document.createElement("span");
    if (label === "音" || label === "訓") group.className = "kanji-reading";
    values.forEach((v,i) => {
        if (examples) group.append(document.createElement("br"));
        else if (i) group.append(" · ");
        group.append(v);
    });
    line.append(group);
    body.append(line);
}

function kanjiCards(body, rows, characters, page) {
    const grid = document.createElement("div");
    grid.className = "kanji-cards";
    grid.style.setProperty("--columns",Math.min(3,characters.size));
    for (const char of characters) {
        const group = rows.filter(r => r.character === char);
        const card = document.createElement("div"), info = document.createElement("div");
        const button = document.createElement("button");
        button.textContent = char;
        button.title = "Details";
        button.onmousedown = e => e.preventDefault();
        button.onclick = () => {
            const head = [...body.querySelectorAll("h2 button.kanji")].find(b => b.textContent === char);
            const heading = head?.closest("h2") || document.createElement("h2");
            if (!head) heading.textContent = char;
            showKanji(heading, char, page);
        };
        for (const row of group) {
            if (group.length > 1 && row.source) {
                const source = document.createElement("small");
                source.textContent = row.source;
                info.append(source);
            }
            for (const [key,label,max] of [["meanings","",3],["onyomi","音",4],["kunyomi","訓",4]]) {
                const values = row[key] || [];
                if (values.length) {
                    const text = values.slice(0,max).join(" · ") + (values.length > max ? " …" : "");
                    kanjiLine(info,label,[text]);
                }
            }
        }
        card.append(button,info);
        grid.append(card);
    }
    body.append(grid);
}

function showKanji(heading, character, page = current) {
    if (page.preview) page.sample ? popupPreview.mode(true) : togglePin();
    const article = page.article;
    if (!page.kanjiPanel) {
        const selection = getSelection();
        page.previousSelection = article.contains(selection.anchorNode) && article.contains(selection.focusNode)
            ? [selection.anchorNode, selection.anchorOffset, selection.focusNode, selection.focusOffset] : null;
        page.previousScroll = article.scrollTop;
        page.kanjiPanel = document.createElement("section");
        page.kanjiPanel.lang = "ja";
        page.kanjiPanel.setAttribute("aria-label", "Kanji details");
        article.firstElementChild.hidden = true;
        article.append(page.kanjiPanel);
    }
    const panel = page.kanjiPanel;
    const title = heading.cloneNode(true);
    for (const button of title.querySelectorAll("button"))
        button.setAttribute("aria-pressed", String(button.textContent === character));
    panel.replaceChildren(title);
    const rows = page.data.kanji.filter(row => row.character === character);
    const detail = document.createElement("div"), glyph = document.createElement("button"), body = document.createElement("div");
    detail.className = "kanji-detail";
    glyph.textContent = character;
    glyph.title = "Back";
    glyph.onclick = () => closeKanji(page);
    detail.append(glyph, body);
    panel.append(detail);
    const japanese = /[\u3040-\u30ff\u3400-\u9fff\uff66-\uff9f\u{20000}-\u{323af}]/u;
    const sources = new Map();
    for (const row of rows) {
        for (const field of ["meanings","onyomi","kunyomi","examples","components"]) {
            for (const value of row[field] || []) {
                const key = JSON.stringify([field,value]);
                if (!sources.has(key)) sources.set(key,new Set());
                if (row.source) sources.get(key).add(row.source);
            }
        }
    }
    for (const row of rows) {
        for (const [field, label, filter] of [
            ["meanings", "", value => !japanese.test(value)],
            ["onyomi", "音"], ["kunyomi", "訓"], ["meanings", "", value => japanese.test(value)],
            ["examples","Examples"], ["components","Parts"]
        ]) {
            const values = [];
            for (const value of row[field] || []) {
                const key = JSON.stringify([field,value]);
                if (!value || !sources.has(key) || (filter && !filter(value))) continue;
                const span = document.createElement("span");
                span.title = [...sources.get(key)].join(" · ");
                sources.delete(key);
                if (typeof value === "object") {
                    const word = document.createElement("b");
                    word.textContent = value.w || value.c || "";
                    span.append(word);
                    if (value.r) {
                        const reading = document.createElement("span");
                        reading.className = "kanji-reading";
                        reading.textContent = " " + value.r;
                        span.append(reading);
                    }
                    if (value.m) span.append(" " + value.m);
                } else span.textContent = value;
                values.push(span);
            }
            if (values.length) kanjiLine(body, label, values, field === "examples");
        }
    }
    article.scrollTop = 0;
    if (!page.sample) controls();
}

pages.addEventListener("click", event => {
    if (!beforeScan || !current?.preview || event.button !== 0) return;
    if (event.target.closest(".form-link")) return;
    event.preventDefault();
    event.stopImmediatePropagation();
    togglePin();
}, true);

pages.addEventListener("click", event => {
    const button = event.target.closest("button.kanji");
    if (button && current?.article.contains(button)) showKanji(button.closest("h2"), button.textContent);
});

// turkdict embeds homonyms and literal sense numbers inside a single explanation.
function groupHomonyms(block, word) {
    for (const explanation of block.querySelectorAll(".entry-senses > .sense .explanation")) {
        let container = explanation;
        while (container.childNodes.length === 1 && container.firstElementChild?.localName === "div")
            container = container.firstElementChild;
        const groups = [...container.children];
        if (groups.length < 2 || groups.length !== container.childNodes.length || !groups.every(group => {
            const heading = group.firstElementChild;
            return group.children.length > 1 && heading?.style.fontWeight === "bold"
                && !heading.childElementCount && heading.textContent.trim() === word;
        })) continue;
        const list = document.createElement("ol");
        for (const group of groups) {
            group.firstElementChild.remove();
            const numbers = [...group.querySelectorAll("div")].filter(node =>
                !node.closest("details:not(.dictionary > details)") && node.firstChild?.nodeType === Node.TEXT_NODE
                && /^\d+\.\s+/.test(node.firstChild.data));
            const senses = numbers.length && numbers.map(node => node.textContent).join("").trim() === group.textContent.trim()
                ? numbers : [group];
            for (const sense of senses) {
                if (sense !== group) sense.firstChild.data = sense.firstChild.data.replace(/^\d+\.\s+/, "");
                const item = document.createElement("li");
                item.append(...sense.childNodes);
                list.append(item);
            }
        }
        explanation.replaceChildren(list);
        explanation.closest(".sense")?.classList.remove("sense");
    }
}

function previewMeanings(block, maximum) {
    if (!maximum) return;
    let count = 0;
    const shown = new Set();
    for (const item of block.querySelectorAll("li,.sense")) {
        if (item.closest(".related,.example,.grammar,details:not(.dictionary > details)")) continue;
        if (item.parentElement.closest("li,.sense") || item.matches(":has(> details:only-child, > .meaning > details:only-child)")) continue;
        const section = item.closest(".entry-senses");
        if (++count <= maximum) shown.add(section);
        else (section && !shown.has(section) ? section : item).classList.add("extra-meaning");
    }
}
function groupEntryLabels(block) {
    for (const list of block.querySelectorAll(".entry-senses > div > ol:not([start]):has(> li + li)")) {
        if ([...list.children].every(item => item.firstChild?.localName === "div"))
            list.classList.add("numbered-senses");
    }
    for (const tags of block.querySelectorAll("li .sense-tags:first-child")) {
        const parent = tags.parentElement;
        const extra = parent.querySelector(":scope > :is(details,ul,ol,.example,.related)");
        parent.insertBefore(tags, extra);
    }
    for (const part of block.querySelectorAll(".entry-senses > .part-of-speech")) {
        const body = part.nextElementSibling;
        if (body?.localName !== "div" || !body.firstChild?.classList?.contains("grammar-label")) continue;
        const line = document.createElement("div");
        line.className = "entry-labels";
        part.before(line);
        line.append(part, body.firstChild);
    }
}

// Keep source order. A shared bilingual heading can span multiple tagged rows.
function enhancedEntries(block) {
    block.classList.add("turkdict");
    const rows = [...block.querySelectorAll(".entry-senses")];
    let lastPart = "", number = 0;
    for (const row of rows) {
        const sense = row.querySelector(":scope > .sense");
        if (!sense) continue;
        if (sense.querySelector(".overview")) {
            sense.classList.remove("sense");
            lastPart = "";
            continue;
        }
        const part = row.querySelector(":scope > .part-of-speech");
        const label = part?.textContent || "";
        if (part && label === lastPart) part.remove();
        lastPart = label;
        const heading = sense.querySelector(".reading-heading");
        const continued = heading?.parentElement.classList.contains("continued") && number > 0;
        if (continued) heading.remove();
        else {
            const marker = document.createElement("span");
            marker.className = "sense-number";
            marker.textContent = ++number + ".";
            sense.prepend(marker);
        }
        const usage = sense.querySelector(":scope > .grammar-label");
        if (usage) {
            const definition = sense.querySelector('div[lang="tr"]:not(.example *)');
            const badges = document.createDocumentFragment();
            for (const text of usage.textContent.replace(/^\[|\]$/g, "").split(" \u00b7 ")) {
                const tag = document.createElement("span");
                tag.className = "usage";
                tag.textContent = text;
                badges.append(tag, " ");
            }
            if (definition) {
                usage.remove();
                definition.prepend(badges);
            } else usage.replaceWith(badges);
        }
    }
    block.classList.toggle("numbered", number > 1);
}

function groupExamples(block) {
    for (const examples of block.querySelectorAll(".entry-senses details.example:not(.examples-section)")) {
        const previous = examples.previousSibling;
        if (block.dataset.dictionary === "turkdict" && previous?.matches?.("details.examples-section") &&
            previous.firstElementChild?.localName === "summary" && examples.firstElementChild?.localName === "summary") {
            previous.firstElementChild.textContent = "Examples";
            examples.firstElementChild.remove();
            previous.append(...examples.childNodes);
            examples.remove();
        } else {
            examples.classList.add("examples-section");
        }
    }
}

function linkEnglishForm(body, page) {
    const {entries, recordings} = page.data;
    if (page.data.source !== "en" || entries?.[0]?.route !== "exact" || !recordings?.length) return;
    // Keep dictionary order, ignoring indirect spelling links and ambiguous participles.
    const first = entries.find(entry => entry.route === "form" && entry.inflection?.length === 1 &&
        !/\b(alternative|alt-of)\b/i.test(entry.inflection[0]) &&
        /\b(past simple|simple past|present|plural|comparative|superlative)\b/i.test(entry.inflection[0]));
    if (!first) return;
    const base = entries.find(entry => entry.route === "form" && entry.term === first.term.toLowerCase()) || first;
    const index = recordings.findIndex(([term,reading]) => term === base.term && reading === base.reading);
    const groups = body.querySelectorAll("[data-group]");
    if (index <= 0 || !groups[index]) return;
    page.article.classList.add("linked-form");
    const link = document.createElement("button");
    link.className = "form-link";
    link.textContent = "→ " + base.term;
    link.title = "Jump to " + base.term;
    link.onclick = () => {
        if (page.preview) page.sample ? popupPreview.mode(true) : togglePin();
        const box = page.article;
        box.scrollTop += groups[index].getBoundingClientRect().top - box.getBoundingClientRect().top;
    };
    groups[0].querySelector(".headword h2").after(link);
}

function updatePopup(id, prefs) {
    for (const page of [current, ...history, beforeScan?.current, ...(beforeScan?.history || [])]) {
        if (page?.profile !== id || page.data.display === prefs) continue;
        const old = page.data.display;
        page.data.display = prefs;
        applyDisplay(page.article, page.article, page, old);
    }
    if (!current || current.profile === id) {
        appearance.apply(prefs.appearance);
        controls();
        if (current?.fromHover) fit();
    }
}

function applyDisplay(article, body, page, old) {
    const prefs = page.data.display || {};
    article.classList.toggle("snap", prefs.snapScrolling !== false);
    article.classList.toggle("hideSources", prefs.dictionaryLabels === false);
    const limit = prefs.examplesPerMeaning;
    if ((old?.examplesPerMeaning ?? null) !== (limit ?? null)) {
        article.classList.toggle("inline-examples", limit != null);
        for (const row of body.querySelectorAll(".turkdict .entry-senses")) {
            row.querySelectorAll(".example-card").forEach((card, i) => card.hidden = limit > 0 && i >= limit);
        }
        for (const examples of body.querySelectorAll("details.examples-section")) {
            examples.open = limit != null;
            let index = 0;
            for (const item of examples.children) {
                if (item.localName !== "summary") item.hidden = limit > 0 && ++index > limit;
            }
        }
    }
    for (const button of body.querySelectorAll(".save-note")) button.hidden = prefs.ankiButton === false;
    for (const button of body.querySelectorAll(".play-clip,.audio-settings")) button.hidden = prefs.wordAudioButton === false;
    for (const block of body.querySelectorAll("[data-dictionary]")) {
        const name = block.dataset.dictionary;
        if ((page.preview || page.sample) && (!old || old.previewDefinitions !== prefs.previewDefinitions)) {
            for (const item of block.querySelectorAll(".extra-meaning")) item.classList.remove("extra-meaning");
            previewMeanings(block, prefs.previewDefinitions ?? 3);
        }
        if (!wiktionary(name)) continue;
        const pack = packs.find(p => p.title === name && p.language === page.data.source);
        for (const [key, selector] of sections) {
            const hidden = !sectionVisible(prefs, key, name, pack?.id);
            for (const node of block.querySelectorAll(selector)) node.hidden = hidden;
        }
    }
}

function display(article, html, page = current) {
    const body = document.createElement("section");
    body.append(content(html, page.data.images));
    for (const block of body.querySelectorAll("[data-dictionary]")) {
        const name = block.dataset.dictionary;
        const enhanced = name.startsWith("turkdict Enhanced - ") ||
            (name === "turkdict" && block.querySelector(".reading-heading, .overview, .gloss, .example-card"));
        if (enhanced) enhancedEntries(block);
        else if (name === "turkdict") groupHomonyms(block, block.closest("[data-group]")?.querySelector("h2")?.textContent.trim());
        if (page.data.source !== "ja") {
            groupExamples(block);
            groupEntryLabels(block);
            for (const tag of block.querySelectorAll("li .sense-tags > .part-of-speech")) {
                const label = tag.textContent.trim().toLowerCase();
                if (["vt","vi","vdt","transitive verb","intransitive verb","ditransitive verb"].includes(label)) {
                    tag.className = "grammar-label";
                    const kind = {vt:"transitive",vi:"intransitive",vdt:"ditransitive"}[label] || label.split(" ")[0];
                    tag.textContent = "[" + kind + "]";
                }
            }
        }
    }
    applyDisplay(article, body, page);
    linkEnglishForm(body, page);
    const characters = new Set((page.data.kanji || []).map(k => k.character));
    if (characters.size) {
        let headings = body.querySelectorAll(".headword h2");
        if (!headings.length && !page.data.entries.length) {
            const heading = document.createElement("h2");
            heading.textContent = page.data.text;
            body.prepend(heading);
            headings = [heading];
        }
        for (const heading of headings) {
            const base = heading.querySelector("ruby > span") || heading;
            base.replaceChildren(...Array.from(base.textContent, char => {
                if (!characters.has(char)) return char;
                const button = document.createElement("button");
                button.className = "kanji";
                button.textContent = char;
                button.onmousedown = event => event.preventDefault();
                return button;
            }));
        }
        kanjiCards(body, page.data.kanji, characters, page);
    }
    page.passage = body.querySelector(".lookup-text");
    if (!page.passage && page.fromHover && (page.sample || page.data.display?.pinnedSentence) && page.data.context) {
        const sentence = document.createElement("button");
        sentence.className = "context";
        sentence.dir = "auto";
        sentence.textContent = page.data.context;
        if (!page.sample) sentence.onclick = () => window.translateCurrent();
        body.prepend(sentence);
        page.sentence = sentence;
    }
    if (page.sample) {
        for (const header of body.querySelectorAll("[data-group] > .headword")) {
            const audio = document.createElement("button");
            audio.className = "play-clip";
            audio.title = "Word audio";
            audio.disabled = true;
            audio.append(element("audio-mark").content.cloneNode(true));
            header.append(audio);
        }
    } else {
        cards.attach(body, page.data.ankiToken, page);
        recordings.attach(body, page);
    }
    for (const header of body.querySelectorAll("[data-group] > .headword")) {
        const icons = document.createElement("span");
        icons.className = "entry-actions";
        for (const button of header.querySelectorAll(".save-note,.play-clip,.audio-settings")) icons.append(button);
        if (icons.childElementCount) header.prepend(icons);
    }
    article.replaceChildren(body);
}

function lookup(text, {preview = false, offset = 0, profile = language.value, nested = false, selection = false, vertical = false, restored = null, preferred = null} = {}) {
    if (preview && pinned) return;
    if (pending && pending.text === text && pending.preview === preview && pending.offset === offset
        && pending.profile === profile && pending.nested === nested && pending.vertical === vertical && pending.restored === restored && pending.preferred === preferred) return;
    pending = {id: ++revision, text, preview, offset, profile, nested, selection, vertical, restored, preferred, start: performance.now()};
    statusText.textContent = "";
    dispatch();
}

function dispatch() {
    if (inFlight !== null || !pending) return;
    const {id, text, profile, preview, offset, vertical} = pending;
    inFlight = id;
    const visit = pending.restored;
    const restored = visit && Number.isInteger(visit.start) && Number.isInteger(visit.end)
        ? [visit.context, visit.start, visit.end] : undefined;
    send("lookup", {id, text, language: profile, preview, offset, vertical, restored, preferred:pending.preferred});
}

function remember() {
    if (!current) return;
    const selection = getSelection();
    if (selection.rangeCount && current.article.contains(selection.anchorNode) && current.article.contains(selection.focusNode)) {
        current.selection = [selection.anchorNode, selection.anchorOffset, selection.focusNode, selection.focusOffset];
    } else current.selection = null;
    current.scroll = current.article.scrollTop;
    current.article.hidden = true;
    history.push(current);
}

function show(data) {
    if (!pending || data.id !== revision || pinned && pending.preview) return;
    const {preview, profile, start, nested, restored, translate, selection} = pending;
    pending = null;
    if (data.error) {
        if (!nested && !beforeScan && !pinned) {
            current = null;
            history.length = 0;
            pages.replaceChildren();
            controls();
        }
        statusText.textContent = data.error;
        return;
    }
    if (nested) {
        if (beforeScan && current?.fromHover) {
            if (!pinned) togglePin();
            data.generation = current.data.generation;
        }
        remember();
    }
    else {
        history.length = 0;
        pages.replaceChildren();
    }
    const article = document.createElement("article");
    article.lang = data.source;
    article.tabIndex = 0;
    if (restored) {
        data.context = restored.context;
        data.span = [restored.start, restored.end];
    }
    current = {article, data, preview, profile:data.owner || profile, fromHover:preview || Boolean(nested && beforeScan)};
    display(article, data.full);
    pages.append(article);
    editor.render(current);
    appearance.apply(data.display?.appearance);
    if (preview || nested || query.value.trim() !== data.text) query.value = data.text;
    language.value = profile;
    controls();
    if (!nested) fit(preview);
    visits.display(current, preview ? "hover" : "manual", Boolean(restored));
    if (!probe && (current.fromHover || selection)) recordings.autoplay(current, "lookup", beforeScan?.played);
    if (translate || (!preview && !restored && selection && data.autoTranslate))
        window.translateCurrent();
    painted(data.id, start);
}

const dictionaries = element("dictionaries"), packDialog = element("packs"), packList = element("pack-list");
const importStatus = element("import-status");
let packs = [];
function profilePacks() {
    const source = profiles?.[activeProfile]?.language || activeProfile;
    return packs.filter(pack => pack.language === source);
}
element("bundle-export").onclick = () => send("bundlepick",{export:true});
element("bundle-import").onclick = () => send("bundlepick",{export:false});
element("bundle-stop").onclick = () => send("canceljob");
function refreshPacks(data) {
    packs = data.packs;
    navigation.storage({});
    popupPreview.invalidate();
    for (const code of data.languages) {
        if (![...language.options].some(o => o.value === code)) {
            language.add(new Option(code.toUpperCase(), code));
            element("startup").add(new Option(code.toUpperCase(), code));
        }
    }
    if (!pinned && !composing && query.value.trim()) lookup(query.value);
}
const recommended = element("recommended-packs");
let downloading = false, startupImport = false;
element("stop-download").onclick = () => send("canceljob");
function packControls() {
    const rows = [...packList.children];
    const busy = downloading || Boolean(dictionaries.dataset.busy);
    element("import").disabled = busy;
    for (const button of recommended.querySelectorAll("button")) button.disabled = busy;
    element("stop-download").hidden = !busy;
    element("installed-packs").hidden = !rows.length;
    rows.forEach((row, i) => {
        row.querySelector("input").disabled = busy;
        row.children[3].disabled = row.children[4].disabled = element("import").disabled;
        row.children[1].disabled = busy || i === 0;
        row.children[2].disabled = busy || i === rows.length - 1;
    });
}
dictionaries.onclick = () => {
    const owner=activeProfile;
    const available = (profiles?.[owner]?.recommendations || []).filter(d => !profilePacks().some(p => p.id === d.id));
    recommended.replaceChildren(...available.map(item => {
        const row = document.createElement("div");
        const button = document.createElement("button");
        button.value = item.id;
        button.textContent = "Download";
        button.onclick = () => send("downloaddictionary",{owner,id:item.id});
        row.append(item.title, button);
        return row;
    }));
    element("recommended").hidden = !available.length;
    if (!downloading && !dictionaries.dataset.busy) element("pack-error").textContent = "";
    packList.replaceChildren();
    for (const pack of profilePacks()) {
        const row = document.createElement("div"), label = document.createElement("label");
        const check = document.createElement("input");
        check.type = "checkbox";
        check.checked = pack.enabled;
        check.value = pack.id;
        check.onchange = savePacks;
        label.append(check, " " + pack.title);
        row.append(label);
        for (const up of [true, false]) {
            const button = document.createElement("button");
            button.textContent = up ? "↑" : "↓";
            button.title = up ? "Move up" : "Move down";
            button.onclick = () => {
                if (up) row.previousElementSibling.before(row);
                else row.nextElementSibling.after(row);
                packControls();
                savePacks();
                button.focus();
            };
            row.append(button);
        }
        const remove = document.createElement("button");
        remove.textContent = "Remove";
        remove.onclick = () => {
            const confirm = element("confirm-remove");
            element("remove-title").textContent = "Remove all revisions of " + pack.title + "?";
            element("keep-pack").onclick = () => confirm.close();
            element("remove-pack").onclick = () => {
                confirm.close();
                send("remove", {owner,id: pack.id});
            };
            confirm.showModal();
        };
        const replace = document.createElement("button");
        replace.textContent = "Replace";
        replace.onclick = () => send("replace", {owner,id: pack.id});
        row.append(replace, remove);
        packList.append(row);
    }
    packControls();
    navigation.present(packDialog);
};
function savePacks() {
    const checks = [...packList.querySelectorAll("input")];
    send("preferences", {owner:activeProfile,order: checks.map(c => c.value), disabled: checks.filter(c => !c.checked).map(c => c.value)});
}
element("import").onclick = () => send("import",{owner:activeProfile});
const profileEditor = element("profile-editor"), target = element("profile-target"), profileName = element("profile-name");
const sourceSelect = element("profile-source");
let profiles, activeProfile, catalogLanguages = [];
const languageNames = new Intl.DisplayNames(["en"], {type:"language"});
const extraNames = {
    "arz": "Egyptian Arabic",
    "afb": "Gulf Arabic",
    "apc": "North Levantine Arabic",
    "ajp": "South Levantine Arabic",
    "xcl": "Old Armenian",
    "rup": "Aromanian",
    "aii": "Assyrian Neo-Aramaic",
    "bcl": "Central Bikol",
    "cmn": "Mandarin Chinese",
    "cim": "Cimbrian",
    "crh": "Crimean Tatar",
    "zlw-ocs": "Old Czech",
    "dum": "Middle Dutch",
    "egy": "Egyptian",
    "enm": "Middle English",
    "ang": "Old English",
    "frm": "Middle French",
    "fro": "Old French",
    "goh": "Old High German",
    "got": "Gothic",
    "grc": "Ancient Greek",
    "izh": "Ingrian",
    "sga": "Old Irish",
    "csb": "Kashubian",
    "kix": "Khiamniungan Naga",
    "kmr": "Northern Kurdish",
    "lzz": "Laz",
    "liv": "Livonian",
    "nrf": "Norman",
    "no": "Norwegian",
    "non": "Old Norse",
    "rsk": "Pannonian Rusyn",
    "pdt": "Plautdietsch",
    "zlw-opl": "Old Polish",
    "urj-fin-pro": "Proto-Finnic",
    "gem-pro": "Proto-Germanic",
    "sla-pro": "Proto-Slavic",
    "gmw-pro": "Proto-West Germanic",
    "sco": "Scots",
    "sh": "Serbo-Croatian",
    "syc": "Classical Syriac",
    "tl": "Tagalog",
    "ota": "Ottoman Turkish",
    "vot": "Votic",
    "ady": "West Circassian"
};
function languageName(code) {
    if (Object.hasOwn(extraNames,code)) return extraNames[code];
    try { return languageNames.of(code) || code; } catch { return code; }
}
function languageChoices() {
    return [...new Set([...catalogLanguages, "en","ja","tr", ...packs.map(pack => pack.language),
        ...Object.values(profiles).flatMap(p => [p.language,p.target]).filter(Boolean)])]
        .sort((a,b) => languageName(a).localeCompare(languageName(b)));
}
function fillLanguages(select, codes, selected) {
    select.replaceChildren(...codes.map(code => new Option(languageName(code),code)));
    select.value = selected;
}
const createProfile = element("create-profile"), createName = element("create-name");
const createTarget = element("create-target"), submitProfile = element("create-submit");
element("new-profile").onclick = () => {
    const codes = languageChoices();
    fillLanguages(sourceSelect, codes, "");
    sourceSelect.prepend(new Option("Choose a language…","",true,true));
    createName.value = "";
    createName.placeholder = "Optional";
    createTarget.replaceChildren();
    submitProfile.disabled = true;
    element("create-error").textContent = "";
    createProfile.showModal();
    sourceSelect.focus();
};
sourceSelect.onchange = () => {
    const source = sourceSelect.value;
    submitProfile.disabled = !source;
    createName.placeholder = source ? languageName(source) : "";
    const target = source === "en" ? "ja" : "en";
    fillLanguages(createTarget,languageChoices().filter(code => code !== source),target);
};
element("cancel-create").onclick = () => createProfile.close();
element("create-form").onsubmit = event => {
    event.preventDefault();
    if (!sourceSelect.value || submitProfile.disabled) return;
    let name = createName.value.trim() || createName.placeholder;
    if (!createName.value.trim()) {
        const used = new Set(Object.values(profiles).map(p=>p.name || languageName(p.language)));
        for (let i=2;used.has(name);i++) name = createName.placeholder + " " + i;
    }
    submitProfile.disabled = true;
    send("profile",{id:activeProfile,operation:"new",name,source:sourceSelect.value,target:createTarget.value,
        lookup:{paddle:sourceSelect.value === "tr" && !!profiles[activeProfile]?.paddleInstalled}});
};
const previewLimit = element("previewDefinitions");
const exampleLimit = element("examplesPerMeaning");
for (const select of [previewLimit, exampleLimit])
    for (let n = 1; n <= 50; n++) select.add(new Option(String(n), String(n)));
const displayOptions = [...element("display-options").querySelectorAll("input[type=checkbox]")];
const sections = [["shownGrammar",".grammar-section"],["shownEtymology",".etymology-section"],["hiddenExamples",".examples-section"]];
const wiktionary = title => /wiktionary|^wty-[a-z-]+$/i.test(title);
function sectionVisible(prefs, key, title, id) {
    return (prefs[key] || []).some(v => v === title || v === id) !== (key === "hiddenExamples");
}
function editSections(prefs) {
    const list = element("section-list");
    list.replaceChildren();
    for (const pack of profilePacks().filter(p => wiktionary(p.title))) {
        const row = list.insertRow();
        row.insertCell().textContent = pack.title;
        for (const [key] of sections) {
            const box = document.createElement("input");
            box.type = "checkbox";
            box.dataset.key = key;
            box.dataset.title = pack.title;
            box.value = pack.id;
            box.checked = sectionVisible(prefs, key, pack.title, pack.id);
            row.insertCell().append(box);
        }
    }
    element("sections").hidden = !list.rows.length;
}
function sectionPrefs() {
    const prefs = profiles?.[language.value]?.display || {};
    const choices = Object.fromEntries(sections.map(([key]) => [key,new Set(prefs[key] || [])]));
    for (const box of element("section-list").querySelectorAll("input")) {
        const key = box.dataset.key;
        choices[key].delete(box.dataset.title);
        choices[key].delete(box.value);
        if (box.checked !== (key === "hiddenExamples")) choices[key].add(box.value);
    }
    return Object.fromEntries(sections.map(([key]) => [key,[...choices[key]]]));
}
function changeProfile(operation) {
    if (!["lookup","popup","save"].includes(operation)) { ++revision; pending = null; }
    send("profile", {id:language.value, operation, name:profileName.value, source:profiles?.[language.value]?.language || language.value, target:target.value,
        lookup:{refresh:!element("lookup-freeze").checked, selection:element("selection-lookup").checked, automatic:element("automaticSelection").checked, all:element("search-all").checked, paddle:element("ocr-model").value==="paddle"},
        display:{...sectionPrefs(),examplesPerMeaning:exampleLimit.value === "" ? null : Number(exampleLimit.value),
            cursorCloseMargin:Math.min(300,Math.max(0,Math.round(Number(element("cursorCloseMargin").value)))),previewDefinitions:Number(previewLimit.value),appearance:appearance.read(), ...Object.fromEntries(displayOptions.map(field => [field.id, field.checked]))}});
}
profileEditor.onchange = event => {
    const field = event.target;
    if (!field.reportValidity()) return;
    if (field.closest(".lookup")) changeProfile("lookup");
    else if (field.closest("#appearance,#display-options,#sections")) changeProfile("popup");
    else if (field === profileName || field === target) changeProfile("save");
};
element("reset-lookup").onclick = () => {
    element("lookup-freeze").checked = false;
    changeProfile("lookup");
};
function populate(data) {
    profiles = data.profiles;
    if (data.catalogLanguages) catalogLanguages = data.catalogLanguages;
    activeProfile = data.language;
    appearance.apply(profiles?.[activeProfile]?.display?.appearance);
    const login = element("login");
    if (typeof data.login === "boolean") {
        login.parentElement.hidden = false;
        login.checked = data.login;
        if (data.scrollKeys) element("login-label").textContent = "Start with Windows";
        login.onchange = () => send("login", {enabled:login.checked});
    }
    const startup = element("startup");
    startup.replaceChildren(new Option("Last used", ""));
    const profileLabel = id => profiles?.[id]?.name || (profiles?.[id]?.language
        ? languageName(profiles[id].language) : data.profileNames?.[id] || id.toUpperCase());
    for (const id of data.languages) startup.add(new Option(profileLabel(id), id));
    startup.value = data.startup || "";
    const preload = element("preload");
    preload.checked = data.preload !== false;
    preload.onchange = startup.onchange = () => send("startup", {id:startup.value, preload:preload.checked});
    language.replaceChildren();
    for (const code of data.languages) {
        language.add(new Option(profileLabel(code), code));
    }
    language.value = activeProfile;
    keyHint();
}
element("profile").onclick = () => {
    const id = language.value;
    const source = profiles[id]?.language || id;
    const partner = profiles[id]?.target || (source === "en" ? "ja" : "en");
    appearance.load(profiles[id]?.display?.appearance);
    editSections(profiles[id]?.display || {});
    element("cursorCloseMargin").value = profiles[id]?.display?.cursorCloseMargin ?? 60;
    exampleLimit.value = profiles[id]?.display?.examplesPerMeaning ?? "";
    previewLimit.value = String(profiles[id]?.display?.previewDefinitions ?? 3);
    profileName.value = language.selectedOptions[0].text;
    for (const field of displayOptions) field.checked = profiles[id]?.display?.[field.id] ?? !["closeOnCursorLeave","headwordFurigana","pinnedSentence","sentenceAudioButton","copyButton","previewGrammar","pinnedGrammar","previewInflections","pinnedInflections"].includes(field.id);
    const showJapanese = () => {
        for (const node of profileEditor.querySelectorAll("[data-japanese]"))
            node.hidden = ![source, target.value].includes("ja");
    };
    element("lookup-freeze").checked = scanKeys[id]?.refresh === false;
    element("search-all").checked = Boolean(profiles[id]?.searchAll);
    element("automaticSelection").checked = Boolean(profiles[id]?.automaticSelection);
    element("selection-lookup").checked = Boolean(profiles[id]?.selection);
    fillLanguages(target, languageChoices().filter(code => code !== source), partner);
    const model = element("ocr-model");
    model.value = profiles[id]?.paddle ? "paddle" : "system";
    const paddle = model.options[1];
    paddle.disabled = !profiles[id]?.paddleInstalled;
    paddle.text = paddle.disabled ? "PaddleOCR (not installed)" : "PaddleOCR (local)";
    element("ocr-choice").hidden = source !== "tr";
    showJapanese();
    target.onchange = showJapanese;
    element("profile-error").textContent = "";
    element("profile-reset").open = false;
    resetScope.value = "popup";
    resetScope.onchange();
    element("delete-profile").textContent = "Delete";
    element("delete-profile").disabled = language.length < 2;
    navigation.present(profileEditor);
    if (!tools.open || tools.dataset.page === "switching") profileName.select();
};
const resetScope = element("reset-scope"), resetProfile = element("reset-profile");
resetScope.onchange = () => resetProfile.textContent = "Reset";
resetProfile.onclick = () => {
    if (resetProfile.textContent === "Reset") resetProfile.textContent = "Confirm reset";
    else changeProfile("reset-" + resetScope.value);
};
element("cancel-profile").onclick = () => profileEditor.close();
element("delete-profile").onclick = event => {
    if (event.target.textContent === "Delete") event.target.textContent = "Confirm delete";
    else changeProfile("delete");
};
element("duplicate-profile").onclick = () => changeProfile("duplicate");
const keyEditor = element("key-editor");
const standardKeys = {hold:"Shift,Middle", pin:"Click", dismiss:"Escape"};
let scanKeys = {}, draftKeys, recording, hoverStartup = false;
const keyLabel = code => code.split(",").map(group => group.split("+").map(key =>
    key.replace(/^Key/, "").replace(/(Left|Right)$/, " $1")).join("+")).join(" / ");
let shortcuts = {}, draftShortcuts = {}, shortcutKey = null;
const shortcutLabels = {search:"Search", translate:"Translate", grab:"Grab text", hover:"Hover scan", copyHover:"Copy hover area", scan:"Toggle Scan", next:"Next profile", previous:"Previous profile"};
const popupLabels = {back:"Back", anki:"Anki", replay:"Replay", history:"History"};
let shortcutPreset = {};
function shortcutSettings(data) {
    element("shortcut-options").hidden = !Object.hasOwn(data,"shortcuts");
    if (data.shortcutPreset) shortcutPreset = data.shortcutPreset;
    shortcuts = {back:shortcutPreset.back,...data.shortcuts};
    if (data.shortcutError) statusText.textContent = data.shortcutError;
}
function shortcutRows(active = null) {
    shortcutKey = active;
    for (const [id, title, labels] of [["shortcut-list","Global",shortcutLabels],["popup-keys","Popup",popupLabels]]) {
        const list = element(id);
        list.replaceChildren(title);
        for (const [name, label] of Object.entries(labels)) {
            const row = document.createElement("label");
            const record = document.createElement("button"), clear = document.createElement("button");
            record.textContent = active === name ? "Press keys" : keyLabel(draftShortcuts[name] || "Off");
            record.onclick = () => {
                showKeys(draftKeys);
                shortcutRows(active === name ? null : name);
            };
            clear.textContent = "×";
            clear.title = "Disable";
            clear.onclick = () => { draftShortcuts[name] = ""; saveShortcuts(); };
            row.append(label + " ", record, " ", clear);
            list.append(row);
        }
    }
}
element("shortcut-preset").onclick = () => {
    draftShortcuts = {...shortcutPreset};
    saveShortcuts();
};
function saveShortcuts() {
    shortcutRows();
    send("shortcuts",{owner:activeProfile,bindings:draftShortcuts});
}
let modifiers = [], alternative = false;
function keyHint() {
    const keys = scanKeys[language.value] || standardKeys;
    element("scan").title = `Hold ${keyLabel(keys.hold)} to scan · ${keyLabel(keys.pin)} to pin · ${keyLabel(keys.dismiss)} to return`;
}
function showKeys(keys, active = null) {
    draftKeys = {...keys};
    if (shortcutKey) shortcutRows();
    recording = active;
    modifiers = []; alternative = false;
    element("tray-scan").checked = !keys.manual_only;
    element("freeze-scan").checked = keys.refresh === false;
    element("auto-copy-hover").checked = Boolean(keys.auto_copy);
    element("reserve-keys").checked = Boolean(keys.reserve);
    element("scroll-keys").checked = Boolean(keys.scroll);
    element("key-error").textContent = "";
    for (const name of Object.keys(standardKeys)) {
        const button = element(name + "-key");
        button.textContent = name === active ? "Press a key" : keyLabel(keys[name]);
        button.onclick = () => showKeys(draftKeys, name === recording ? null : name);
    }
}
element("keys").onclick = () => {
    element("hover-startup").checked = hoverStartup;
    draftShortcuts = {...shortcuts};
    shortcutRows();
    showKeys(scanKeys[language.value] || standardKeys);
    navigation.present(keyEditor);
};
element("add-hold").onclick = () => {
    showKeys(draftKeys, "hold");
    alternative = true;
};
function captureKey(code) {
    const value = alternative ? [...new Set([...draftKeys.hold.split(","), code])].join(",") : code;
    saveKeys({...draftKeys, [recording]:value});
}
keyEditor.onmousedown = event => {
    if (recording !== "hold" || ![1,3,4].includes(event.button)) return;
    event.preventDefault();
    captureKey(({1:"Middle", 3:"Mouse4", 4:"Mouse5"})[event.button]);
};
keyEditor.onkeyup = event => {
    if (recording === "hold" && modifiers.length && modifiers.includes(event.key)) {
        event.preventDefault();
        captureKey(modifiers.join("+"));
    }
};
keyEditor.onkeydown = event => {
    if (shortcutKey) {
        event.preventDefault();
        event.stopPropagation();
        if (event.key === "Escape") { shortcutRows(); return; }
        if (/^(Control|Shift|Meta|Alt)/.test(event.code)) return;
        const mods = chordModifiers(event);
        if ((!Object.hasOwn(popupLabels,shortcutKey) && !mods.length && !/^F\d+$/.test(event.code)) ||
            !/^(Key[A-Z]|Digit\d|Arrow(Left|Right|Up|Down)|PageUp|PageDown|Space|F([1-9]|1[0-2]))$/.test(event.code)) {
            element("key-error").textContent = "Use a modifier or a function key.";
            return;
        }
        draftShortcuts[shortcutKey] = [...mods,event.code].join("+");
        element("key-error").textContent = "";
        saveShortcuts();
        return;
    }
    if (!recording) return;
    event.preventDefault();
    if (event.repeat) return;
    if (recording === "hold" && ["Control","Shift","Alt","Meta"].includes(event.key)) {
        if (!modifiers.includes(event.key)) modifiers.push(event.key);
        element("hold-key").textContent = modifiers.join("+");
        return;
    }
    if (!/^(Key[A-Z]|F([1-9]|1[0-2])|Escape|Space|Tab|(Shift|Control|Alt)(Left|Right))$/.test(event.code)) {
        element("key-error").textContent = "Unsupported key.";
        return;
    }
    captureKey([...modifiers, event.code].join("+"));
};
element("tray-scan").onchange = event => draftKeys.manual_only = !event.target.checked;
element("freeze-scan").onchange = event => draftKeys.refresh = !event.target.checked;
element("auto-copy-hover").onchange = event => draftKeys.auto_copy = event.target.checked;
element("reserve-keys").onchange = event => draftKeys.reserve = event.target.checked;
element("scroll-keys").onchange = event => draftKeys.scroll = event.target.checked;
function saveKeys(keys) {
    if (keys) showKeys(keys);
    send("scankeys", {language:activeProfile, keys:draftKeys, startup:element("hover-startup").checked});
}
keyEditor.onchange = () => saveKeys();
element("default-keys").onclick = () => saveKeys(standardKeys);
element("middle-key").onclick = () => saveKeys({...draftKeys, hold:"Middle"});
element("game-keys").onclick = () => saveKeys({...draftKeys, hold:"F8", pin:"F9", dismiss:"F10"});
element("cancel-keys").onclick = () => keyEditor.close();
let beforeScan = null, resumeScan = false;
window.switchProfile = id => {
    resumeScan = Boolean(beforeScan);
    if (resumeScan) window.endScan();
    profileEditor.close();
    keyEditor.close();
    packDialog.close();
    element("editor").close();
    if (pinned) togglePin();
    language.value = id;
    changeProfile("select");
};
window.beginHover = () => {
    if (pinned) togglePin();
    element("scan").click();
};
element("scan").onclick = () => startScan(false);
window.beginHold = () => {
    if (!document.querySelector("dialog[open]")) startScan(true);
};
function startScan(automatic) {
    navigation.close();
    if (pinned || composing || beforeScan) return;
    ++revision; pending = null;
    beforeScan = {current, played:automatic ? new Set() : null, history: history.slice(), text: query.value, scroll: current?.article.scrollTop};
    send("scan", {language: language.value, automatic});
}
window.endScan = (error, restoreFocus = false) => {
    if (!beforeScan) return;
    visits.reset();
    ++revision; pending = null;
    pinned = false;
    current = beforeScan.current;
    history.splice(0, history.length, ...beforeScan.history);
    pages.replaceChildren(...history.map(p => p.article));
    if (current) {
        pages.append(current.article);
        current.article.scrollTop = beforeScan.scroll;
        appearance.apply(current.data.display?.appearance);
    }
    query.value = beforeScan.text;
    const refresh = beforeScan.refresh;
    beforeScan = null;
    if (refresh && !error) edited();
    statusText.textContent = error || "";
    controls();
    if (restoreFocus) query.focus();
};
function snapping(box) {
    return box?.classList.contains("snap") && !current.preview && !current.kanjiPanel;
}

function scrollEntry(box, code, pixels) {
    const css = getComputedStyle(box);
    const line = parseFloat(css.lineHeight) || parseFloat(css.fontSize);
    const height = box.clientHeight;
    const page = Math.max(line, height - line);
    const delta = pixels ?? ({33:-page, 34:page, 38:-line, 40:line})[code];
    if (code === 35 || code === 36) {
        box.scrollTop = code === 35 ? box.scrollHeight : 0;
        return;
    }
    if (!delta) return;
    if (!snapping(box)) {
        box.scrollTop += delta;
        return;
    }
    const y = box.scrollTop, origin = box.getBoundingClientRect().top;
    const top = node => Math.round(node.getBoundingClientRect().top - origin + y);
    const groups = [...box.querySelectorAll(".word-group")].filter(node => node.offsetHeight);
    const max = box.scrollHeight - height;
    const starts = groups.map((group,i) => i ? Math.min(max, top(group)) : 0);
    if (code === 33 || code === 34) {
        const stops = new Set([0,max]);
        groups.forEach((group,i) => {
            const header = group.querySelector(":scope > .headword:first-child")?.offsetHeight || 0;
            const usable = Math.max(line, height - header);
            const step = usable - Math.min(usable / 3, 2 * line);
            const sources = [...group.querySelectorAll(".dictionary")].filter(node => node.offsetHeight);
            const positions = [starts[i], ...sources.slice(1).map(node => top(node) - header)];
            positions.forEach((start,j) => {
                const end = positions[j+1] ?? starts[i+1] ?? max + usable;
                stops.add(start);
                if (end - start <= usable) return;
                for (let pos = start + step; pos < end - usable; pos += step) stops.add(Math.round(pos));
                stops.add(Math.round(end - usable));
            });
        });
        const sorted = [...stops].sort((a,b) => a - b);
        box.scrollTop = !groups.length ? y + delta : delta > 0
            ? sorted.find(pos => pos > y + .5) ?? max
            : sorted.reverse().find(pos => pos < y - .5) ?? 0;
        return;
    }
    // Wheel and arrows finish the visible entry before crossing to the next headword.
    const next = starts.find(pos => pos > y + .5);
    const prev = starts.reverse().find(pos => pos < y - .5) ?? 0;
    let target = y + delta;
    if (delta > 0 && next !== undefined) {
        target = next - height <= y + .5 ? next : Math.min(target, next - height);
    } else if (delta < 0) {
        target = Math.max(prev, starts.some(pos => Math.abs(pos - y) <= .5) ? y - height : target);
    }
    box.scrollTop = target;
    return target !== y && (starts.includes(target) || target === next - height);
}

const wheelBoundaries = new WeakMap();
pages.addEventListener("wheel", event => {
    const box = event.target.closest("article");
    if (!snapping(box) || !event.deltaY || chordModifiers(event).length || !box.querySelector(".word-group + .word-group")) return;
    event.preventDefault();
    const direction = Math.sign(event.deltaY);
    const wheelBoundary = wheelBoundaries.get(box);
    const held = wheelBoundary?.direction === direction &&
        event.timeStamp - wheelBoundary.time < 180;
    const unit = event.deltaMode === 2 ? box.clientHeight : event.deltaMode === 1 ? parseFloat(getComputedStyle(box).fontSize) : 1;
    if (held || scrollEntry(box, 0, event.deltaY * unit))
        wheelBoundaries.set(box, {direction, time:event.timeStamp});
    else wheelBoundaries.delete(box);
}, {passive:false});

window.scrollScan = code => {
    if (!beforeScan || !pinned || !current || document.querySelector("dialog[open]")) return;
    scrollEntry(current.article, code);
};
window.unpinScan = () => { if (pinned && beforeScan) togglePin(); };
window.pinScan = (focus = true) => { if (!pinned && current?.fromHover) togglePin(focus); };
window.receive = data => {
    if (data.version !== 1) return;
    if (data.type === "sample") return popupPreview.receive(data);
    if (data.type === "init") {
        element("more").hidden = !!data.tray;
        recordings.configure(data.audio);
        translations.configure(data.translation);
        shortcutSettings(data);
        cards.configure(data.anki);
        hoverStartup = Boolean(data.hoverStartup);
        visits.preferences(data.history);
        element("reserve-option").hidden = element("scroll-option").hidden = !data.scrollKeys;
        element("scan").hidden = element("keys").hidden = !data.scan;
        scanKeys = data.scanKeys || {};
        element("bundle-controls").hidden = dictionaries.hidden = !data.writable;
        translations.models(data.modelChoices, data.manageModels);
        startupImport = Boolean(data.importing);
        packs = data.packs || [];
        editor.init(data.layouts);
        if (data.css) {
            const style = document.createElement("style");
            style.textContent = data.css;
            document.head.append(style);
        }
        element("profile").hidden = !data.profiles;
        populate(data);
        if (data.settingsOnly) { element("more").click(); return; }
        timing = data.timing;
        probe = data.probe;
        query.disabled = false;
        if (!data.hover && !data.startScan) query.focus();
        painted(0, performance.now());
        if (data.startScan) element("scan").click();
        else if (data.importing) query.value = data.initial;
        else if (data.initial) lookup(data.initial, {preview:data.hover, offset:data.offset, vertical:data.vertical});
    } else if (data.type === "download") {
        if (downloading !== !!data.busy) {
            downloading = !!data.busy;
            if (packDialog.open) packControls();
        }
        if (!data.busy && !data.error) {
            refreshPacks(data);
            if (packDialog.open) dictionaries.onclick();
        }
        element("pack-error").textContent = data.error || (!data.busy ? "" : data.bytes === 0 ?
            "Importing…" : data.bytes ? "Downloading… " + Math.floor(data.bytes / 1e6) + " MB" : "Downloading…");
    } else if (data.type === "bundle" || data.type === "updates") {
        element("check-updates").disabled = element("bundle-export").disabled = element("bundle-import").disabled = !!data.busy;
        element("bundle-stop").hidden = !data.busy;
        if (data.type === "updates") {
            if (data.install && data.packs) refreshPacks(data);
            navigation.storage(data.rows);
            element("bundle-status").textContent = data.error || (data.cancelled ? "Cancelled" : !data.busy ? "" : data.install ? "Updating…" : "Checking…");
            return;
        }
        navigation.storage();
        element("bundle-status").textContent = data.error || (data.busy ?
            (data.export ? "Exporting…" : "Importing…") : data.export ? "Exported" : "Imported");
        if (!data.busy && !data.error && !data.export) {
            refreshPacks(data);
            if (element("storage").open) navigation.refresh();
        }
    } else if (data.type === "audio" || data.type === "clip") recordings.receive(data);
    else if (data.type.startsWith("translation")) translations.receive(data);
    else if (data.type === "ankiBrowse") cards.discovered(data);
    else if (data.type === "ankiStatus") cards.checked(current, data);
    else if (data.type === "ankiSaved") cards.saved(data);
    else if (data.type === "ankiSettings") {
        element("anki-error").textContent = data.error || "";
        if (!data.error) {
            cards.configure(data.anki);
            if (current && !pinned && !current.fromHover) edited();
        }
    } else if (data.type.startsWith("history")) {
        visits.receive(data);
    } else if (data.type === "login") {
        element("login").checked = data.login;
        element("profile-error").textContent = data.error || "";
    } else if (data.type === "startup") {
        element("preload").checked = data.preload !== false;
        element("startup").value = data.startup || "";
        element("profile-error").textContent = data.error || "";
    } else if (data.type === "profileSettings") {
        if (data.language !== activeProfile) return;
        element("profile-error").textContent = data.error || "";
        if (data.error) return;
        const previous = profiles[activeProfile];
        profiles = data.profiles;
        const profile = profiles[activeProfile];
        if (data.operation === "popup") {
            updatePopup(activeProfile, profile.display);
            popupPreview.update();
        }
        else {
            for (const select of [language, element("startup")])
                for (const option of select.options) if (option.value === activeProfile) option.text = profile.name;
            if (previous.target !== profile.target && !pinned && !beforeScan && !current?.fromHover) edited();
        }
    } else if (data.type === "lookupSettings") {
        if (data.language !== activeProfile) return;
        const changed = profiles[activeProfile]?.searchAll !== data.profiles[activeProfile]?.searchAll;
        profiles = data.profiles;
        scanKeys = data.scanKeys || {};
        if (data.error && profileEditor.open) element("profile").onclick();
        element("profile-error").textContent = data.error || data.shortcutError || "";
        if (current?.data?.owner === activeProfile) current.data.selectionLookup = profiles[activeProfile].selection;
        if (changed && !pinned && !current?.fromHover) edited();
    } else if (data.type === "profile") {
        const created = data.operation === "new" && createProfile.open;
        if (created) {
            submitProfile.disabled = false;
            if (data.error) { element("create-error").textContent = data.error; return; }
            createProfile.close();
        }
        if (data.error) {
            (profileEditor.open ? element("profile-error") : statusText).textContent = data.error;
            restoredVisit = null;
            language.value = activeProfile;
            if (resumeScan) {
                resumeScan = false;
                element("scan").click();
            }
            return;
        }
        recordings.configure(data.audio);
        translations.configure(data.translation);
        shortcutSettings(data);
        cards.configure(data.anki, true);
        element("confirm-remove").close();
        profileEditor.close();
        scanKeys = data.scanKeys || {};
        editor.init(data.layouts);
        packs = data.packs;
        populate(data);
        navigation.storage({});
        popupPreview.invalidate();
        navigation.refresh(created && !dictionaries.hidden ? "dictionaries" : undefined);
        if (resumeScan) {
            resumeScan = false;
            current = null;
            history.length = 0;
            pages.replaceChildren();
            controls();
            element("scan").click();
            beforeScan.refresh = true;
        } else if (restoredVisit) {
            const item = restoredVisit;
            restoredVisit = null;
            lookup(item.form, {restored:item});
        } else edited();
    } else if (data.type === "shortcuts") {
        element("key-error").textContent = data.error || data.shortcutError || "";
        if (!data.error) shortcutSettings(data);
    } else if (data.type === "keys") {
        if (data.error) element("key-error").textContent = data.error;
        else {
            element("key-error").textContent = "";
            scanKeys[data.profile] = data.keys;
            hoverStartup = Boolean(data.hoverStartup);
            keyHint();
        }
    } else if (data.type === "scan") {
        if (pinned || composing || (data.profile && data.profile !== language.value)) return;
        if (data.error) {
            statusText.textContent = data.error;
            if (probe) send("painted", {id: 1, elapsed: 0, probe: {error: data.error}});
            return;
        }
        const prior = current?.data;
        if (current?.preview && current.fromHover && prior.profile === data.profile &&
            prior.source === data.source && prior.text === data.text &&
            ((prior.context === data.context && prior.span?.[0] === data.span?.[0] && prior.span?.[1] === data.span?.[1]) ||
             (data.anchor && JSON.stringify(prior.anchor) === JSON.stringify(data.anchor) &&
              Boolean(prior.context) === Boolean(data.context))) &&
            Boolean(prior.ankiToken) === Boolean(data.ankiToken) &&
            prior.full === data.full && JSON.stringify(prior.display) === JSON.stringify(data.display) &&
            JSON.stringify(prior.kanji) === JSON.stringify(data.kanji)) {
            // A new native generation still needs a fit acknowledgement. Keep the
            // existing nodes, selection, scroll and audio state.
            current.data = data;
            if (current.sentence && prior.context !== data.context) current.sentence.textContent = data.context;
            visits.display(current, "hover");
            fit(true);
            return;
        }
        data.id = ++revision;
        pending = {id: revision, preview: true, profile: data.profile, start: performance.now()};
        show(data);
    } else if (data.type === "preferences") {
        if (data.packs) refreshPacks(data);
        if (data.error && packDialog.open) dictionaries.onclick();
        element("pack-error").textContent = data.error || "";
    } else if (data.type === "import") {
        dictionaries.dataset.busy = data.busy ? "1" : "";
        element("scan").disabled = pinned || data.busy;
        if (!data.busy) refreshPacks(data);
        if (packDialog.open) {
            if (!data.busy) dictionaries.onclick();
            packControls();
            element("pack-error").textContent = data.busy ? (data.removing ? "Removing…" : "Importing…") : data.error || "";
        }
        if (!startupImport) return;
        if (!data.busy) startupImport = false;
        importStatus.textContent = data.busy ? (data.removing ? "Removing…" : "Importing…") :
            data.error || "Dictionaries updated.";
        importStatus.hidden = false;
    } else if (data.type === "preset") editor.saved(data);
    else if (data.type === "result" && data.id === inFlight) {
        inFlight = null;
        show(data);
        dispatch();
    }
};
window.openPanel = id => {
    if (!document.querySelector("dialog[open]")) element(id).click();
};
window.translateCurrent = () => {
    if (!document.querySelector("dialog[open]") && !element("translate").disabled) element("translate").click();
};
window.activateSearch = (text, translate = false, passive = false) => {
    if (document.querySelector("dialog[open]")) return;
    if (pinned) togglePin();
    if (current?.fromHover) openSearch();
    query.value = text;
    edited();
    if (pending && text) pending.selection = true;
    if (pending && translate) pending.translate = true;
    if (passive) return;
    query.focus();
    query.select();
};
element("search").onsubmit = event => {
    event.preventDefault();
    if (!composing && query.value.trim()) lookup(query.value);
};
function edited() {
    recordings.stop();
    translations.cancel();
    ++revision; pending = null; statusText.textContent = "";
    visits.reset();
    if (composing) return;
    if (query.value.trim()) lookup(query.value);
    else {
        current = null; history.length = 0; pages.replaceChildren();
        if (pinned) { pinned = false; send("pin", {pinned}); }
        controls(); fit();
    }
}
query.addEventListener("compositionstart", () => { composing = true; ++revision; pending = null; });
query.addEventListener("compositionend", () => { composing = false; edited(); });
query.oninput = event => { if (!event.isComposing) edited(); };
language.onchange = () => {
    if (profiles) return changeProfile("select");
    keyHint();
    ++revision; pending = null;
    if (query.value.trim()) lookup(query.value);
};
function togglePin(focus = true) {
    if (!current) return;
    ++revision; pending = null;
    if (pinned) closeKanji();
    pinned = !pinned;

    const article = current.article;
    const rect = article.getBoundingClientRect();
    const anchor = article.scrollTop && document.elementFromPoint(rect.left + rect.width / 2, rect.top + 1);
    const top = anchor && article.contains(anchor) ? anchor.getBoundingClientRect().top : null;
    if (current.fromHover && (!beforeScan || !history.length)) {
        current.preview = !pinned;
    }
    if (pinned) {
        visits.display(current, "pinned");
        if (current.fromHover && !probe) recordings.autoplay(current, "pin", beforeScan?.played);
    }
    send("pin", {pinned, focus});
    controls();
    if (top !== null && anchor.isConnected && anchor.getClientRects().length)
        article.scrollTop += anchor.getBoundingClientRect().top - top;
    fit();
};
function openSearch() {
    if (beforeScan) {
        beforeScan = null;
        pinned = false;
        current.data.generation = 0;
    }
    current.fromHover = false;
    current.preview = false;
    controls(); fit(); query.focus(); query.select();
};
back.onclick = () => {
    if (current?.kanjiPanel) return closeKanji();
    if (!history.length) return;
    ++revision; pending = null;
    current.article.remove();
    current = history.pop();
    current.article.hidden = false;
    appearance.apply(current.data.display?.appearance);
    editor.render(current);
    current.article.scrollTop = current.scroll;
    query.value = current.data.text;
    language.value = activeProfile || current.profile;
    statusText.textContent = "";
    controls();
    visits.display(current, "manual", true);
    if (current.selection && current.selection[0].isConnected && current.selection[2].isConnected)
        getSelection().setBaseAndExtent(...current.selection);
};
function lookupSelection() {
    const selection = getSelection();
    if (!current?.article.contains(selection.anchorNode) || !current.article.contains(selection.focusNode)) return;
    const word = selection.toString().trim();
    if (!word || Array.from(word).length > 2000) return false;
    if (beforeScan && current.fromHover && !pinned) togglePin();
    lookup(word, {nested:true, selection:true});
    return true;
}
window.toggleSearch = () => {
    if (document.querySelector("dialog[open]")) return;
    if (document.activeElement === query) {
        const part = query.value.slice(query.selectionStart, query.selectionEnd).trim();
        if (part && part !== query.value.trim()) {
            lookup(part, {nested:true, selection:true});
            return;
        }
    }
    if (!lookupSelection() && !beforeScan) send("close");
};
pages.onmouseup = event => {
    if (event.button === 0 && current?.data.selectionLookup && !event.target.closest("button,summary"))
        lookupSelection();
};
pages.onkeydown = event => {
    const code = {PageUp:33, PageDown:34, ArrowUp:38, ArrowDown:40}[event.key];
    const box = event.target.closest("article");
    if (code && snapping(box) && !chordModifiers(event).length && !event.target.closest("input,textarea,select,[contenteditable]")) {
        event.preventDefault();
        scrollEntry(box, code);
    }
    if (event.key === "Enter" && event.target.tagName === "ARTICLE") lookupSelection();
};
window.addEventListener("blur", () => {
    if (!beforeScan && !current?.fromHover && !document.querySelector("dialog[open]")) send("blur");
});
window.dismissInactive = () => {
    if (!document.hasFocus() && !beforeScan && !current?.fromHover && !document.querySelector("dialog[open]")) send("close");
};
element("dismiss").onclick = () => beforeScan && pinned ? togglePin() : send("close");
function chordModifiers(event) {
    return ["Control","Shift","Alt","Meta"].filter(key => event.getModifierState(key));
}
document.onkeydown = event => {
    if (event.isComposing || document.querySelector("dialog[open]")) return;
    if (event.key === "Escape") send("close");
    if (event.code === "KeyC" && (event.ctrlKey || event.metaKey) && !event.altKey &&
        !event.shiftKey && !event.target.closest?.("input,textarea,select,[contenteditable]")) {
        const selected = getSelection();
        if (!selected.isCollapsed && current?.article.contains(selected.anchorNode) &&
            current.article.contains(selected.focusNode)) {
            event.preventDefault();
            send("copy", {text:selected.toString()});
            return;
        }
    }
    if (event.target === query && snapping(current?.article) && !chordModifiers(event).length &&
        (event.key === "PageDown" || event.key === "PageUp")) {
        event.preventDefault();
        scrollEntry(current.article, event.key === "PageDown" ? 34 : 33);
    }
    if (!event.code || event.repeat || event.defaultPrevented) return;
    const chord = [...chordModifiers(event),event.code].join("+");
    let button;
    if (chord === shortcuts.back && (history.length || current?.kanjiPanel)) button = back;
    else if (event.target.closest?.("input,textarea,select,[contenteditable]")) return;
    else if (chord === shortcuts.anki) button = current?.article.querySelector(".save-note");
    else if (chord === shortcuts.replay) button = current?.article.querySelector(".play-clip");
    else if (chord === shortcuts.history) button = element("visits");
    if (button && !button.disabled) {
        event.preventDefault();
        button.click();
    }
};
send("ready");
