"use strict";
if (window.wordcelMacOS) {
    document.documentElement.classList.add("macos");
    if (!window.wordcelSettings) document.documentElement.classList.add("macos-popup");
}
const element = id => document.getElementById(id);
const query = element("query"), language = element("language");
const pages = element("pages"), back = element("back"), statusText = element("status");
const searchSuggestions = element("search-suggestions");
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
let timing = false, probe = false, trace = false, smokeSetup, smokeVoice;
const history = [];
const tools = element("tools");
const navigation = settingsNavigation(tools,element,send);
const recordings = localAudio(element, send, () => current, statusText, lookupSelection);
const appearance = profileAppearance(element);
const popupPreview = settingsPreview(element, send);
function painted(id, start) {
    if (!timing) return;
    const ready = [document.fonts.ready];
    let playback;
    if (probe && current) {
        if (smokeVoice && current.preview) togglePin(false);
        const line = smokeVoice === "line";
        const play = current.article.querySelector(line ? '.lookup-text[data-speak]' : '[data-speak="headword"]');
        if (play && id && (smokeVoice || recordings.hasDatabase(current))) {
            ready.push(recordings.exercise(play, smokeVoice === "default" || line ? undefined : smokeVoice)
                .then(result => { playback = result; }));
        }
        for (const image of current.article.querySelectorAll("img")) ready.push(image.decode().catch(() => {}));
    }
    requestAnimationFrame(() => Promise.all(ready).then(() => requestAnimationFrame(() => {
        const css = () => [...current.article.querySelectorAll(".dictionary")].map(block => [
            block.dataset.dictionary, getComputedStyle(block).color, getComputedStyle(block).fontSize,
            ...[".part-of-speech", ".example-item"].map(selector => {
                const nodes = [...block.querySelectorAll(selector)];
                return [nodes.length, nodes.filter(node => node.getClientRects().length).length];
            })
        ]);
        const page = probe && id && current ? {text: current.article.innerText, playback,
            pitch: [...current.article.querySelectorAll(".mora")].map(m => [m.textContent, m.className]),
            ruby: [...current.article.querySelectorAll("h2 rt")].map(rt => rt.textContent),
            kanji: [...current.article.querySelectorAll(".kanji-cards button")].map(b => b.textContent),
            headings: [...current.article.querySelectorAll("h2")].map(h => [h.textContent, h.dir]),
            senses: [...current.article.querySelectorAll("li")].map(li => getComputedStyle(li).direction),
            images: [...current.article.querySelectorAll("img")].map(i => [i.alt, i.naturalWidth, i.naturalHeight]), span: current.data.span,
            ids: current.data.entries.map(entry => entry.id), language: current.profile, active:language.value,
            matches:current.data.matches, offerOtherProfiles:Boolean(current.article.querySelector(".search-other-profiles")), query: query.value, css:css()} : undefined;
        send("painted", {id, elapsed: performance.now() - start, probe:page});
    })));
}

// Parse in an inert template. Only copy display elements into the live document.
function content(html, images = {}) {
    const template = document.createElement("template");
    template.innerHTML = html;
    function appendChildren(source, target) {
        for (const child of source.childNodes) {
            const rendered = copy(child);
            const previous = target.lastChild;
            if (rendered.dataset?.lookupTerm && previous?.nodeType === Node.TEXT_NODE && /►\s*$/.test(previous.data)) {
                rendered.prepend(previous.splitText(previous.data.lastIndexOf("►")));
            }
            target.append(rendered);
        }
    }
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
        const term = href.startsWith("?query=") ? new URLSearchParams(href.slice(1)).get("query")?.trim() : "";
        const reference = term && Array.from(term).length <= 2000;
        const result = document.createElement(reference ? "a" : tags.has(tag) ? tag : "span");
        if (reference) {
            result.dataset.lookupTerm = term;
            result.setAttribute("role", "link");
            result.tabIndex = 0;
        }
        if (tag === "section" && node.hasAttribute("data-dictionary")) result.dataset.dictionary = node.dataset.dictionary;
        if (tag === "section" && node.hasAttribute("data-group")) result.dataset.group = "";
        if (["headword", "dictionaries"].includes(node.dataset?.slot)) result.dataset.slot = node.dataset.slot;
        if (["rtl", "ltr", "auto"].includes(node.dir)) result.dir = node.dir;
        if (/^[a-z0-9-]{1,35}$/i.test(node.lang)) result.lang = node.lang;
        if (node.className && typeof node.className === "string") result.className = node.className;
        if (tag === "span" && (["frequency","tr-grammar-tag","usage"].includes(node.className) ||
            node.classList.contains("inline-pos"))) result.title = node.title;
        if (tag === "small" && node.parentElement?.classList.contains("source")) result.title = node.title;
        if (node.classList.contains("freq-dots")) {
            result.title = node.title;
            result.setAttribute("role", "img");
            result.setAttribute("aria-label", node.getAttribute("aria-label") || "");
        }
        if (tag === "details") result.open = node.open;
        if (tag === "ol" && node.hasAttribute("start")) result.start = node.start;
        for (const key of styles) {
            const value = node.style?.getPropertyValue(key);
            if (value && (!/[()\\]/.test(value) || /^rgba?\([\d.,%\s]+\)$/.test(value)))
                result.style.setProperty(key, value);
        }
        appendChildren(node, result);
        if (/^suggest:\d+$/.test(href)) {
            const button = document.createElement("button");
            button.className = "suggestion";
            button.dataset.lookupTerm = result.querySelector("strong")?.textContent || result.textContent;
            button.append(...result.childNodes);
            return button;
        }
        return result;
    }
    const output = document.createDocumentFragment();
    appendChildren(template.content, output);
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
            if (id !== current.profile) lookup(current.data.context, {preferred:id, otherProfiles:true});
        };
        nav.append(tab);
    }
}
function controls() {
    const suggestions = !current?.fromHover && current?.suggestions;
    if (suggestions && searchSuggestions.firstElementChild !== suggestions)
        searchSuggestions.replaceChildren(suggestions);
    if (!suggestions) {
        const mounted = searchSuggestions.firstElementChild;
        if (mounted && mounted === current?.suggestions)
            current.article.querySelector(".lookup-entries").append(mounted);
        else searchSuggestions.replaceChildren();
    }
    searchSuggestions.hidden = !suggestions;
    matchTabs();
    if (current?.sentence) current.sentence.hidden = !pinned || !current.fromHover;
    back.hidden = !history.length || Boolean(current?.kanjiPanel);
    document.body.classList.toggle("from-hover", Boolean(current?.fromHover));
    displayMode(document.body, current);
    if (current) applyDisplay(current.article, current);
    syncFooter(element("actions"), current, !back.hidden);
    recordings.display();
}

function syncFooter(footer, page, showBack = false) {
    const tabs = !page?.kanjiPanel && page?.dictionaries?.visible ? page.dictionaries.nav : null;
    const previous = footer.querySelector(".dictionary-tabs");
    if (previous !== tabs) {
        previous?.remove();
        if (tabs) footer.append(tabs);
    }
    const popupControls = window.wordcelMacOS && !window.wordcelSettings && !page?.preview;
    element("popup-close").hidden = !popupControls;
    footer.hidden = !tabs && !showBack && !popupControls;
}

element("popup-close").onclick = () => send("close");

function displayMode(root, page) {
    root.classList.toggle("preview", Boolean(page?.preview));
    root.classList.toggle("compact", Boolean(page?.preview));
}

async function fit(placeAtSource = false) {
    const page = current;
    if (!page?.fromHover) { send("fit", {height:null}); return; }
    const {preview, data} = page;
    if (preview) await document.fonts.ready;
    if (page !== current || page.preview !== preview || page.data !== data || !page.fromHover) return;
    const chrome = document.body.getBoundingClientRect().height - pages.getBoundingClientRect().height;
    const layout = page.kanjiPanel || page.article.firstElementChild;
    const height = Math.ceil(Math.max(layout.getBoundingClientRect().height, layout.scrollHeight) + chrome);
    const anchor = page.data.anchor;
    send("fit", {height: Math.min(anchor?.area[3] ?? screen.availHeight, Math.max(page.preview ? 72 : 190, height)),
        anchor: placeAtSource && page.preview ? anchor : null, generation: page.data.generation || undefined});
}

function closeKanji(page = current) {
    if (!page?.kanjiPanel) return;
    page.kanjiPanel.remove();
    page.kanjiPanel = null;
    page.article.firstElementChild.hidden = false;
    if (page.kanjiOpener?.isConnected) page.kanjiOpener.focus({preventScroll:true});
    page.kanjiOpener = null;
    page.article.scrollTop = page.previousScroll;
    if (page.previousSelection) getSelection().setBaseAndExtent(...page.previousSelection);
    if (!page.sample) {
        controls();
        if (page.fromHover) fit();
    }
}

function kanjiLine(body, label, values, examples = false) {
    const line = document.createElement("p");
    if (label) {
        const small = document.createElement("small");
        small.textContent = label;
        line.append(small, " ");
    }
    const group = document.createElement("span");
    if (label === "On (音)" || label === "Kun (訓)") group.className = "kanji-reading";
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
    for (const char of characters) {
        const group = rows.filter(r => r.character === char);
        const card = document.createElement("div"), info = document.createElement("div");
        const button = document.createElement("button");
        button.textContent = char;
        button.title = "Kanji details";
        button.setAttribute("aria-label", "Kanji: " + char);
        button.onmousedown = e => e.preventDefault();
        button.onclick = () => {
            const head = [...body.querySelectorAll("h2")].find(h => (h.querySelector("ruby > span") || h).textContent.includes(char));
            const heading = head || document.createElement("h2");
            if (!head) heading.textContent = char;
            showKanji(heading, char, page, button);
        };
        for (const row of group) {
            if (group.length > 1 && row.source) {
                const source = document.createElement("small");
                source.textContent = row.source;
                info.append(source);
            }
            for (const [key,label,max] of [["meanings","",3],["onyomi","On (音)",4],["kunyomi","Kun (訓)",4]]) {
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

function kanjiButtons(heading, characters) {
    const base = heading.querySelector("ruby > span") || heading;
    base.replaceChildren(...Array.from(base.textContent, char => {
        if (!characters.has(char)) return char;
        const button = document.createElement("button");
        button.className = "kanji";
        button.textContent = char;
        button.title = "Kanji details";
        button.setAttribute("aria-label", "Kanji: " + char);
        button.onmousedown = event => event.preventDefault();
        return button;
    }));
}

function wordReading(word, reading) {
    const fragment = document.createDocumentFragment();
    const ruby = (base, kana) => {
        const element = document.createElement("ruby");
        const guide = document.createElement("rt");
        guide.textContent = kana;
        element.append(base, guide);
        return element;
    };
    if (!reading) {
        fragment.append(word);
        return fragment;
    }
    const parts = [...word.matchAll(/([\p{Script=Han}々]+)([ぁ-ゖ]*)/gu)];
    let remaining = reading;
    if (parts.map(part => part[0]).join("") === word && /^[ぁ-ゖ]+$/.test(reading)) {
        for (const [index, [, base, separator]] of parts.entries()) {
            const last = index === parts.length - 1;
            if (last && !remaining.endsWith(separator)) break;
            const length = last ? remaining.length - separator.length : remaining.indexOf(separator);
            if (length <= 0 || (!last && (!separator || remaining.indexOf(separator, length + 1) !== -1))) break;
            fragment.append(ruby(base, remaining.slice(0, length)), separator);
            remaining = remaining.slice(length + separator.length);
            if (last) return fragment;
        }
    }
    fragment.replaceChildren(ruby(word, reading));
    return fragment;
}

function showKanji(heading, character, page = current, opener = null) {
    if (page.preview) page.sample ? popupPreview.mode(true) : togglePin();
    const article = page.article;
    if (!page.kanjiPanel) {
        const selection = getSelection();
        page.previousSelection = article.contains(selection.anchorNode) && article.contains(selection.focusNode)
            ? [selection.anchorNode, selection.anchorOffset, selection.focusNode, selection.focusOffset] : null;
        page.previousScroll = article.scrollTop;
        page.kanjiOpener = opener;
        page.kanjiPanel = document.createElement("section");
        page.kanjiPanel.lang = "en";
        page.kanjiPanel.setAttribute("aria-label", "Kanji details");
        article.firstElementChild.hidden = true;
        article.append(page.kanjiPanel);
    }
    const panel = page.kanjiPanel;
    const source = heading.cloneNode(true);
    const reading = [...source.querySelectorAll("rt")].map(rt => rt.textContent).join("")
        || heading.parentElement?.querySelector(":scope > .metadata > :is(.reading,.pitch-reading)")
            ?.textContent.replace(/^\[|\]$/g, "");
    source.querySelectorAll("rt").forEach(rt => rt.remove());
    const word = source.textContent.trim();
    const title = document.createElement("h2"), glyph = document.createElement("span");
    const goBack = document.createElement("button"), header = document.createElement("header");
    header.className = "kanji-panel-header";
    glyph.lang = "ja";
    glyph.textContent = character;
    title.append("Kanji: ", glyph);
    title.tabIndex = -1;
    goBack.className = "kanji-back";
    goBack.textContent = "← Back";
    goBack.setAttribute("aria-label", "Back to word");
    goBack.onclick = () => closeKanji(page);
    header.append(goBack, title);
    panel.replaceChildren(header);
    if (word && word !== character) {
        const context = document.createElement("p"), term = document.createElement("span");
        context.className = "kanji-word";
        term.lang = "ja";
        term.append(wordReading(word, reading));
        context.append("In ", term);
        panel.append(context);
    }
    const known = new Set(page.data.kanji.map(row => row.character));
    const choices = [...new Set([...word, character])].filter(char => known.has(char));
    let selected;
    if (choices.length > 1) {
        const group = document.createElement("div");
        group.className = "kanji-choices";
        group.setAttribute("role", "group");
        group.setAttribute("aria-label", "Kanji in this word");
        for (const char of choices) {
            const button = document.createElement("button");
            button.lang = "ja";
            button.textContent = char;
            button.setAttribute("aria-pressed", String(char === character));
            button.onclick = () => showKanji(heading, char, page, button);
            if (char === character) selected = button;
            group.append(button);
        }
        panel.append(group);
    }
    const rows = page.data.kanji.filter(row => row.character === character);
    const body = document.createElement("div");
    body.className = "kanji-detail";
    panel.append(body);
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
            ["onyomi", "On (音)"], ["kunyomi", "Kun (訓)"], ["meanings", "", value => japanese.test(value)],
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
    if (rows.some(row => row.kunyomi?.some(reading => /[.-]/.test(reading)))) {
        const note = document.createElement("details"), summary = document.createElement("summary");
        note.className = "kanji-notation";
        summary.textContent = "Reading notation";
        note.append(summary, "A dot marks the kana written after the kanji. A trailing hyphen marks a prefix; a leading hyphen marks a suffix.");
        panel.append(note);
    }
    (selected || title).focus({preventScroll:true});
    article.scrollTop = 0;
    if (!page.sample) {
        controls();
        if (page.fromHover) fit();
    }
}

pages.addEventListener("click", event => {
    if (!beforeScan || !current?.preview || event.button !== 0) return;
    if (event.target.closest(".form-link")) return;
    if (event.target.closest(".turkish-matches") && followReference(event)) {
        event.preventDefault();
        event.stopImmediatePropagation();
        return;
    }
    event.preventDefault();
    event.stopImmediatePropagation();
    togglePin();
}, true);

function followReference(event) {
    const reference = event.target.closest("[data-lookup-term]");
    if (reference && (current?.article.contains(reference) || current?.suggestions?.contains(reference))
        && event.button === 0 && getSelection().isCollapsed) {
        lookup(reference.dataset.lookupTerm, {nested:true, preferred:current.profile});
        return true;
    }
    return false;
}

let suggestionDrag;
searchSuggestions.addEventListener("wheel", event => {
    const row = searchSuggestions.firstElementChild;
    if (!row || event.ctrlKey || event.shiftKey || Math.abs(event.deltaX) >= Math.abs(event.deltaY)) return;
    const left = row.scrollLeft;
    const unit = event.deltaMode === 1 ? parseFloat(getComputedStyle(row).fontSize)
        : event.deltaMode === 2 ? row.clientWidth : 1;
    row.scrollLeft += event.deltaY * unit;
    if (row.scrollLeft !== left) event.preventDefault();
}, {passive:false});
searchSuggestions.addEventListener("pointerdown", event => {
    suggestionDrag = null;
    const row = searchSuggestions.firstElementChild;
    if (!row || event.pointerType !== "mouse" || event.button !== 0 || row.scrollWidth <= row.clientWidth) return;
    event.target.setPointerCapture(event.pointerId);
    suggestionDrag = {row, pointer:event.pointerId, x:event.clientX, left:row.scrollLeft, moved:false};
});
searchSuggestions.addEventListener("pointermove", event => {
    if (!suggestionDrag || suggestionDrag.pointer !== event.pointerId || !(event.buttons & 1)) return;
    const distance = suggestionDrag.x - event.clientX;
    if (!suggestionDrag.moved && Math.abs(distance) < 5) return;
    suggestionDrag.moved = true;
    suggestionDrag.row.scrollLeft = suggestionDrag.left + distance;
});
searchSuggestions.addEventListener("pointercancel", () => suggestionDrag = null);
searchSuggestions.addEventListener("click", event => {
    if (event.detail && suggestionDrag?.moved) {
        suggestionDrag = null;
        event.preventDefault();
        return;
    }
    followReference(event);
});
pages.addEventListener("click", event => {
    if (followReference(event)) return;
    const button = event.target.closest("button.kanji");
    if (button && current?.article.contains(button)) showKanji(button.closest("h2"), button.textContent, current, button);
});

function markPreviewMeanings(block) {
    let index = 0;
    for (const item of block.querySelectorAll("li,.sense")) {
        if (item.closest(".related,.example,.example-item,.grammar,details:not(.dictionary > details)")) continue;
        if (item.parentElement.closest("li,.sense") || item.matches(":has(> details:only-child, > .meaning > details:only-child)")) continue;
        const group = item.closest(".entry-senses");
        const order = String(++index);
        if (group && !group.dataset.previewGroup) group.dataset.previewGroup = order;
        item.dataset.previewMeaning = order;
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

function enhancedEntries(block) {
    block.classList.add("turkdict");
    const numbered = Boolean(block.querySelector(".sense-number"));
    block.classList.toggle("numbered", numbered);
    for (const gloss of block.querySelectorAll(".gloss")) {
        for (const node of gloss.childNodes) {
            if (node.nodeType === Node.TEXT_NODE && node.data.includes(" · "))
                node.data = node.data.replaceAll(" · ", ", ");
        }
    }
    for (const row of block.querySelectorAll(".entry-senses")) {
        const sense = row.querySelector(":scope > .sense");
        if (!sense) continue;
        if (sense.querySelector(".overview")) sense.classList.remove("sense");
        if (sense.querySelector(".inline-pos")) row.querySelector(":scope > .part-of-speech")?.remove();
        if (sense.querySelector(".usage")) sense.querySelector(":scope > .grammar-label")?.remove();
        if (sense.querySelector(":scope > .sense.continued")) {
            const previous = row.previousElementSibling;
            if (previous?.matches(".entry-senses")) {
                previous.querySelector(":scope > .sense > .sense:has(> .sense-number)")?.append(row);
            }
        }
    }
    for (const parent of new Set([...block.querySelectorAll(".entry-senses")].map(row => row.parentElement))) {
        let card = null;
        for (const chunk of [...parent.children]) {
            if (!chunk.classList.contains("entry-senses")) { card = null; continue; }
            if (!card || chunk.querySelector(":scope > .sense > .sense-number")) {
                card = document.createElement("div");
                card.className = "sense-card";
                chunk.before(card);
            }
            card.append(chunk);
        }
    }
    if (!numbered) {
        for (const card of block.querySelectorAll(":scope > details > .sense-card")) {
            const senses = card.querySelectorAll(":scope > .entry-senses > .sense:not(.continued):has(.gloss)");
            if (senses.length < 2) continue;
            block.classList.add("numbered");
            senses.forEach((sense, index) => {
                const number = document.createElement("span");
                number.className = "sense-number";
                number.textContent = (index + 1) + ".";
                sense.prepend(number);
            });
        }
    }
}

function turkishMatches(body, reverse = false) {
    const groups = [...body.querySelectorAll(":scope > .word-group")];
    const suggestions = body.querySelector(":scope > .suggestions");
    const list = suggestions || document.createElement("div");
    list.classList.add("turkish-matches");
    const seen = new Map([...list.querySelectorAll("[data-lookup-term]")].map(row => [row.dataset.lookupTerm, row]));
    const rows = [];
    for (const group of groups.slice(reverse ? 0 : 1)) {
        const term = group.querySelector(".headword h2")?.textContent.trim();
        if (!term) continue;
        let row = seen.get(term);
        if (!row) {
            row = document.createElement("button");
            row.className = "suggestion";
            row.dataset.lookupTerm = term;
            const title = document.createElement("strong");
            title.textContent = term;
            row.append(title);
            const glosses = [...group.querySelectorAll(".reading-heading .gloss:lang(en)")]
                .map(gloss => gloss.textContent.trim().replace(/^[,;·]\s*/, "")).filter(Boolean);
            if (glosses.length) {
                const gloss = document.createElement("span");
                gloss.className = "match-gloss";
                gloss.textContent = [...new Set(glosses)].slice(0, 4).join("; ");
                row.append(gloss);
            }
            rows.push(row);
            seen.set(term, row);
        }
        const bars = group.querySelector(".headword .freq-dots");
        const title = row.querySelector(":scope > strong");
        if (bars && title) {
            const heading = document.createElement("span");
            heading.className = "match-heading";
            title.before(heading);
            heading.append(title, bars);
        }
        group.remove();
    }
    list.prepend(...rows);
    if (!suggestions && rows.length) body.append(list);
    if (groups.length && !reverse && list.childElementCount) {
        const heading = document.createElement("h3");
        heading.className = "matches-heading";
        heading.textContent = "Related entries";
        list.before(heading);
    }
}

function turkdictPreview(block) {
    const senses = block.querySelectorAll(".entry-senses [data-preview-meaning]");
    const meanings = document.createElement("ol");
    meanings.className = "turkdict-preview-glosses";
    meanings.lang = "en";
    for (const sense of senses) {
        const entry = document.createElement("li");
        entry.dataset.previewMeaning = String(meanings.childElementCount + 1);
        for (const heading of sense.querySelectorAll(".reading-heading:not(.continued .reading-heading)")) {
            const glosses = [...heading.querySelectorAll(".gloss:lang(en)")]
                .filter(gloss => gloss.textContent.trim());
            if (!glosses.length) continue;
            const line = heading.cloneNode(false);
            for (const gloss of glosses) {
                if (line.hasChildNodes() && !gloss.textContent.trimStart().startsWith(",")) line.append(", ");
                line.append(gloss.cloneNode(true));
            }
            if (entry.hasChildNodes()) entry.append(", ");
            entry.append(line);
        }
        if (!entry.hasChildNodes()) continue;
        meanings.append(entry);
    }
    if (!meanings.childElementCount) return;
    const first = block.querySelector(".entry-senses");
    (first.closest(".sense-card") || first).before(meanings);
}

function groupExamples(block) {
    if (block.dataset.dictionary?.startsWith("wty-tr-")) {
        for (const section of block.querySelectorAll(".entry-senses details.examples-section")) {
            if (!section.firstElementChild?.matches("summary")) continue;
            const pairs = [...section.children].slice(1).map(item => {
                if (item.matches(".example-pair")) return item;
                const pair = item.firstElementChild;
                return item.childNodes.length === 1 && pair?.matches(".example-pair") ? pair : null;
            });
            if (!pairs.length || pairs.some(pair => !pair)) continue;
            for (const pair of pairs) {
                pair.classList.add("example", "example-card");
                pair.querySelector(":scope > .example-original")?.style.removeProperty("font-style");
            }
            section.replaceWith(...pairs);
        }
    }
    for (const examples of block.querySelectorAll(".entry-senses details.example")) {
        examples.classList.add("examples-section");
    }
    for (const section of block.querySelectorAll("details.examples-section")) {
        const summary = section.querySelector(":scope > summary");
        const items = [...section.children].filter(item => item !== summary);
        if (items.length && (items.length === 1 || /^\d+ examples?$/i.test(summary?.textContent.trim()))) {
            for (const item of items) item.classList.add("example-item");
            summary?.remove();
            section.replaceWith(...section.childNodes);
        } else {
            section.open = true;
            for (const item of items) item.classList.add("example-item");
        }
    }
    for (const item of block.querySelectorAll(".example-card,.example-pair"))
        if (!item.closest(".example-item")) item.classList.add("example-item");
}

function inlineJMdictGlosses(block) {
    for (const list of block.querySelectorAll(".entry-senses ul.glossary")) {
        const items = [...list.children];
        if (!items.length || items.some(item =>
            !item.matches("li") || item.querySelector("ul,ol,div,p,details,table,br"))) continue;
        const line = document.createElement("div");
        line.className = list.className;
        line.lang = list.lang;
        items.forEach((item, index) => {
            if (index) line.append(", ");
            line.append(...item.childNodes);
        });
        if (list.parentElement.matches(".entry-senses > div")) {
            list.parentElement.classList.add("sense");
        }
        list.replaceWith(line);
    }
}

function inlineRelatedWords(block) {
    for (const list of block.querySelectorAll(".related > ul")) {
        const items = [...list.children];
        if (!items.length || items.some(item =>
            !item.matches("li") || item.querySelector("ul,ol,div,p,details,table,br"))) continue;
        const heading = list.previousElementSibling;
        const line = document.createElement("span");
        line.className = "inline-related";
        if (heading?.matches(".source")) {
            const label = document.createElement("span");
            label.className = heading.className;
            label.append(...heading.childNodes);
            if (!label.textContent.trimEnd().endsWith(":")) label.append(":");
            line.append(label, " ");
            heading.remove();
        }
        items.forEach((item,index) => {
            if (index) line.append(", ");
            line.append(...item.childNodes);
        });
        list.replaceWith(line);
    }
}

function dictionaryName(title) {
    if (/^wty-[a-z0-9-]+$/i.test(title)) return "Wiktionary";
    if (/^turkdict(?:$| (?:Modern|Enhanced) - )/i.test(title)) return "Turkdict";
    return title;
}

function prepareDictionaries(frame, body, page) {
    const blocks = [...body.querySelectorAll(".dictionary[data-dictionary]")];
    const titles = [...new Set(blocks.map(block=>block.dataset.dictionary))];
    const names = titles.map(dictionaryName);
    const name = title => {
        const label = names[titles.indexOf(title)];
        return names.indexOf(label) === names.lastIndexOf(label) ? label : title;
    };
    if (page.data.source === "tr") {
        frame.classList.toggle("single-dictionary", titles.length === 1);
        for (const block of blocks) {
            const label = block.querySelector(":scope > details > summary.source > small");
            if (label) {
                label.textContent = name(block.dataset.dictionary);
                label.title = block.dataset.dictionary;
            }
        }
    }
    if (titles.length < 2) return;
    const nav = document.createElement("nav");
    nav.className = "dictionary-tabs";
    nav.setAttribute("aria-label", "Dictionaries");
    nav.hidden = true;
    const groups = [...body.querySelectorAll(".word-group")];
    const state = {
        frame, nav, blocks, groups, offsets:new Map(), buttons:new Map(),
        selected:titles.includes(page.dictionaries?.selected) ? page.dictionaries.selected : titles[0],
        visible:null
    };
    for (const title of titles) {
        const button = document.createElement("button");
        button.type = "button";
        button.dataset.dictionary = title;
        button.textContent = name(title);
        button.title = title;
        button.onclick = () => {
            state.selected = title;
            applyDisplay(page.article, page);
            if (page === current) recordings.display();
        };
        state.buttons.set(title, button);
        nav.append(button);
    }
    return state;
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
        const state = page.dictionaries;
        if (state?.visible && groups[index].hidden) {
            const dictionary = groups[index].querySelector(".dictionary[data-dictionary]");
            if (dictionary) {
                state.selected = dictionary.dataset.dictionary;
                applyDisplay(box, page);
            }
        }
        box.scrollTop += groups[index].getBoundingClientRect().top - box.getBoundingClientRect().top;
    };
    groups[0].querySelector(".headword h2").after(link);
}

function updatePopup(id, prefs) {
    for (const page of [current, ...history, beforeScan?.current, ...(beforeScan?.history || [])]) {
        if (page?.profile !== id || page.data.display === prefs) continue;
        page.data.display = prefs;
        applyDisplay(page.article, page);
    }
    if (!current || current.profile === id) {
        appearance.apply(profiles[id]?.styles);
        controls();
        if (current?.fromHover) fit();
    }
}

function applyDisplay(article, page) {
    article.classList.toggle("snap", page.data.display?.snapScrolling === true);
    const limit = Math.max(1, Math.min(99, page.data.display?.previewSenses ?? 3));
    for (const meaning of article.querySelectorAll("[data-preview-meaning],[data-preview-group]")) {
        const index = meaning.dataset.previewMeaning ?? meaning.dataset.previewGroup;
        meaning.toggleAttribute("data-preview-overflow", Number(index) > limit);
    }
    const state = page.dictionaries;
    if (!state) return;
    const visible = !page.preview && page.data.display?.dictionaryTabs ? state.selected : null;
    state.frame.classList.toggle("with-dictionary-tabs", Boolean(page.data.display?.dictionaryTabs));
    if (state.visible === visible) return;
    const previousOffset = article.hidden ? page.scroll : article.scrollTop;
    state.offsets.set(state.visible, previousOffset);
    state.visible = visible;
    state.nav.hidden = !visible;
    for (const block of state.blocks) block.hidden = Boolean(visible && block.dataset.dictionary !== visible);
    for (const group of state.groups) group.hidden = Boolean(visible && !group.querySelector(".dictionary:not([hidden])"));
    for (const [title, button] of state.buttons) button.setAttribute("aria-pressed", String(title === visible));
    const first = state.buttons.keys().next().value;
    const offset = state.offsets.get(visible) ?? (visible === first ? previousOffset : 0);
    if (article.hidden) page.scroll = offset;
    else article.scrollTop = offset;
}

function display(article, html, page = current) {
    const body = document.createElement("section");
    body.className = "lookup-entries";
    body.append(content(html, page.data.images));
    for (const block of body.querySelectorAll("[data-dictionary]")) {
        const name = block.dataset.dictionary;
        const enhanced = /^turkdict(?:$| (?:Modern|Enhanced) - )/i.test(name) &&
            block.querySelector(".reading-heading, .overview, .gloss, .example-card");
        if (enhanced) enhancedEntries(block);
        if (page.data.source === "ja" && /^JMdict(?:\s|$)/i.test(name)) inlineJMdictGlosses(block);
        groupExamples(block);
        markPreviewMeanings(block);
        if (enhanced && page.data.source === "tr") turkdictPreview(block);
        if (page.data.source === "tr") {
            inlineRelatedWords(block);
        }
        if (!["ja","tr"].includes(page.data.source) && !enhanced) {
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
    if (!page.sample && (page.data.source === "tr" || !page.fromHover && page.data.target === "tr")) {
        turkishMatches(body, page.data.source === "en");
    }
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
            if (heading.closest(".headword") && page.data.recordings?.length && !page.sample) continue;
            kanjiButtons(heading, characters);
        }
        kanjiCards(body, page.data.kanji, characters, page);
    }
    if (!page.sample && !page.fromHover) {
        if (page.data.noResults || page.data.otherProfilesEmpty) {
            const passage = body.querySelector(":scope > .lookup-text");
            if (passage && !/\s/.test(passage.textContent.trim())) passage.remove();
            const message = document.createElement("p");
            message.className = "lookup-empty";
            message.setAttribute("role", "status");
            message.textContent = page.data.otherProfilesEmpty ? "No results in other profiles." : "No results.";
            body.append(message);
        }
        if (page.data.offerOtherProfiles) {
            const button = document.createElement("button");
            button.className = "search-other-profiles";
            button.textContent = "Search other profiles";
            button.onclick = () => {
                if (page === current && !pending && !composing)
                    lookup(page.data.context, {otherProfiles:true, nested:true});
            };
            body.append(button);
        }
    }
    page.passage = body.querySelector(".lookup-text");
    if (!page.passage && page.fromHover && page.data.context) {
        const sentence = document.createElement("p");
        sentence.className = "context";
        sentence.dir = "auto";
        sentence.textContent = page.data.context;
        body.prepend(sentence);
        page.sentence = sentence;
    }
    const frame = document.createElement("section");
    frame.className = "lookup-frame";
    frame.append(body);
    page.dictionaries = prepareDictionaries(frame, body, page);
    article.replaceChildren(frame);
    applyDisplay(article, page);
}

function lookup(text, {preview = false, offset = 0, profile = language.value, nested = false, selection = false, vertical = false, preferred = null, otherProfiles = false} = {}) {
    if (preview && pinned) return;
    if (pending && pending.text === text && pending.preview === preview && pending.offset === offset
        && pending.profile === profile && pending.nested === nested && pending.vertical === vertical && pending.preferred === preferred
        && pending.otherProfiles === otherProfiles) return;
    pending = {id: ++revision, text, preview, offset, profile, nested, selection, vertical, preferred, otherProfiles, start: performance.now()};
    statusText.textContent = "";
    dispatch();
}

function dispatch() {
    if (inFlight !== null || !pending) return;
    const {id, text, profile, preview, offset, nested, vertical, preferred, otherProfiles} = pending;
    inFlight = id;
    send("lookup", {id, text, language: profile, preview, offset, nested, vertical, preferred, other_profiles:otherProfiles});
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
    const {text, preview, profile, start, nested, otherProfiles, preferred} = pending;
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
    else if (otherProfiles && preferred) current?.article.remove();
    else {
        history.length = 0;
        pages.replaceChildren();
    }
    const article = document.createElement("article");
    article.lang = data.source;
    article.tabIndex = 0;
    const searchText = preview ? data.text : text;
    current = {article, data, searchText, preview, profile:data.owner || profile,
        fromHover:preview || Boolean(nested && beforeScan)};
    display(article, data.full);
    pages.append(article);

    appearance.apply(profiles?.[current.profile]?.styles);
    if (query.value !== searchText) query.value = searchText;
    language.value = profile;
    controls();
    if (trace) send("trace", {phase:preview ? "preview" : "result",text:data.text});
    if (!nested) fit(preview);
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
    popupPreview.invalidate();
    for (const code of data.languages) {
        if (![...language.options].some(o => o.value === code)) {
            language.add(new Option(code.toUpperCase(), code));
        }
    }
    if (!pinned && !composing && query.value.trim()) lookup(query.value);
}
let startupImport = false, packBusy = false, bundleBusy = false, setupBusy = false;
element("stop-download").onclick = () => send("canceljob");
function packControls() {
    const rows = [...packList.children];
    const busy = packBusy || bundleBusy || setupBusy;
    element("import").disabled = busy;
    element("open-setup").disabled = busy;
    element("bundle-import").disabled = element("bundle-export").disabled = busy;
    element("stop-download").hidden = !packBusy && (!setupBusy || setup.open);
    rows.forEach((row, i) => {
        row.querySelector("input").disabled = busy;
        row.children[3].disabled = busy;
        row.children[1].disabled = busy || i === 0;
        row.children[2].disabled = busy || i === rows.length - 1;
    });
}
dictionaries.onclick = () => {
    const owner = activeProfile;
    packList.replaceChildren();
    for (const pack of profilePacks()) {
        const row = document.createElement("div"), label = document.createElement("label");
        const check = document.createElement("input");
        check.type = "checkbox";
        check.checked = pack.enabled;
        check.value = pack.id;
        check.onchange = savePacks;
        label.append(check, " " + pack.title);
        if (pack.bytes) {
            const [unit, scale] = pack.bytes >= 1e9 ? ["GB",1e9] : pack.bytes >= 1e6 ? ["MB",1e6] : ["KB",1e3];
            const size = document.createElement("small");
            size.textContent = (pack.bytes / scale).toLocaleString(undefined,{maximumFractionDigits:2}) + " " + unit;
            label.append(size);
        }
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
            element("remove-title").textContent = "Remove " + pack.title + "?";
            element("keep-pack").onclick = () => confirm.close();
            element("remove-pack").onclick = () => {
                confirm.close();
                send("remove", {owner,id: pack.id});
            };
            confirm.showModal();
        };
        row.append(remove);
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
const setup = element("quick-setup"), setupLanguage = element("setup-language");
function openSetup() {
    fillLanguages(setupLanguage, languageChoices(), profiles[activeProfile]?.language);
    element("setup-status").textContent = "";
    element("setup-progress").hidden = true;
    element("setup-submit").disabled = setupLanguage.disabled = false;
    setup.showModal();
}
element("open-setup").onclick = openSetup;
element("setup-close").onclick = () => {
    if (setupLanguage.disabled) send("canceljob");
    else setup.close();
};
setup.oncancel = event => {
    if (!setupLanguage.disabled) return;
    event.preventDefault();
    send("canceljob");
};
element("setup-form").onsubmit = event => {
    event.preventDefault();
    if (!setupLanguage.value || setupLanguage.disabled) return;
    setupLanguage.disabled = element("setup-submit").disabled = true;
    send("quicksetup", {language:setupLanguage.value,name:languageName(setupLanguage.value)});
};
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
const displayOptions = [...element("display-options").querySelectorAll("input[type=checkbox]")];
let editingCss;
element("open-popup-css").onclick = () => {
    editingCss = activeProfile;
    send("popupcss", {profile:activeProfile,open:true});
};
window.addEventListener("focus", () => {
    if (editingCss === activeProfile && tools.open)
        send("popupcss", {profile:activeProfile,open:false});
});
function changeProfile(operation) {
    if (!["lookup","popup","save"].includes(operation)) { ++revision; pending = null; }
    send("profile", {id:language.value, operation, name:profileName.value, source:profiles?.[language.value]?.language || language.value, target:target.value,
        lookup:{refresh:!element("lookup-freeze").checked, selection:element("selection-lookup").checked,
            paddle:element("ocr-model").value==="paddle", suggestion_limit:element("suggestion-limit").valueAsNumber},
        display:{
            previewSenses:element("previewSenses").valueAsNumber || 3,
            cursorCloseMargin:Math.min(300,Math.max(0,Math.round(Number(element("cursorCloseMargin").value)))),appearance:appearance.read(),
            dictionaryTabs:element("dictionary-layout").value === "tabs", ...Object.fromEntries(displayOptions.map(field => [field.id, field.checked]))}});
}
profileEditor.onchange = event => {
    const field = event.target;
    if (!field.reportValidity()) return;
    if (field.matches("#lookup-freeze,#ocr-model,#suggestion-limit")) changeProfile("lookup");
    else if (field.matches("#tray-scan,#auto-copy-hover,#hover-startup")) saveScanSettings(scanKeys[activeProfile] || standardKeys);
    else if (field.closest("#appearance,#display-options")) {
        element("cursor-grace").hidden = !element("closeOnCursorLeave").checked;
        changeProfile("popup");
    }
    else if (field === profileName || field === target) changeProfile("save");
};
function populate(data) {
    profiles = data.profiles;
    if (data.catalogLanguages) catalogLanguages = data.catalogLanguages;
    activeProfile = data.language;
    appearance.apply(profiles?.[activeProfile]?.styles);
    const login = element("login");
    if (typeof data.login === "boolean") {
        login.parentElement.hidden = false;
        login.checked = data.login;
        if (data.scrollKeys) element("login-label").textContent = "Start with Windows";
        login.onchange = () => send("login", {enabled:login.checked});
    }
    showCaptureOptions(activeProfile);
    const profileLabel = id => profiles?.[id]?.name || (profiles?.[id]?.language
        ? languageName(profiles[id].language) : data.profileNames?.[id] || id.toUpperCase());
    const preload = element("preload");
    preload.checked = data.preload !== false;
    preload.onchange = () => send("startup", {preload:preload.checked});
    language.replaceChildren();
    for (const code of data.languages) {
        language.add(new Option(profileLabel(code), code));
    }
    language.value = activeProfile;
}
function showProfileSettings() {
    const id = language.value;
    const source = profiles[id]?.language || id;
    const partner = profiles[id]?.target || (source === "en" ? "ja" : "en");
    appearance.load(profiles[id]?.display?.appearance);
    element("cursorCloseMargin").value = profiles[id]?.display?.cursorCloseMargin ?? 60;
    element("previewSenses").value = profiles[id]?.display?.previewSenses ?? 3;
    element("dictionary-layout").value = profiles[id]?.display?.dictionaryTabs ? "tabs" : "list";


    profileName.value = language.selectedOptions[0].text;
    for (const field of displayOptions) field.checked = Boolean(profiles[id]?.display?.[field.id]);
    element("cursor-grace").hidden = !element("closeOnCursorLeave").checked;
    showCaptureOptions(id);
    loadLookupOptions(id);
    fillLanguages(target, languageChoices().filter(code => code !== source), partner);
    element("profile-error").textContent = "";
    element("delete-profile").textContent = "Delete";
    element("delete-profile").disabled = language.length < 2;
    navigation.present(profileEditor);
    if (!tools.open || tools.dataset.page === "switching") profileName.select();
}
function loadLookupOptions(id) {
    const source = profiles[id]?.language || id;
    element("suggestion-limit-row").hidden = source !== "tr";
    element("suggestion-limit").value = profiles[id]?.suggestionLimit ?? 15;
    element("lookup-freeze").checked = scanKeys[id]?.refresh === false;
    element("selection-lookup").checked = Boolean(profiles[id]?.selection);
    element("selection-lookup-row").hidden = source !== "ja";
    const model = element("ocr-model");
    model.value = profiles[id]?.paddle ? "paddle" : "system";
    const paddle = model.options[1];
    paddle.disabled = !profiles[id]?.paddleInstalled;
    paddle.text = paddle.disabled ? "PaddleOCR (not installed)" : "PaddleOCR (local)";
    element("ocr-choice").hidden = source !== "tr";
}
function showCaptureOptions(profile) {
    element("tray-scan").checked = !scanKeys[profile]?.manual_only;
    element("hover-startup").checked = hoverStartup;
    element("auto-copy-hover").checked = Boolean(scanKeys[profile]?.auto_copy);
}
for (const button of document.querySelectorAll("[data-reset]")) {
    const initial = button.textContent;
    button.onblur = () => button.textContent = initial;
    button.onclick = () => {
        if (button.textContent === initial) button.textContent = "Confirm reset";
        else {
            button.textContent = initial;
            changeProfile("reset-" + button.dataset.reset);
        }
    };
}
element("cancel-profile").onclick = () => profileEditor.close();
element("delete-profile").onclick = event => {
    if (event.target.textContent === "Delete") event.target.textContent = "Confirm delete";
    else changeProfile("delete");
};
element("duplicate-profile").onclick = () => changeProfile("duplicate");
const keyEditor = element("key-editor");
const standardKeys = {hold:"Shift,Middle", pin:window.wordcelMacOS ? "Click,KeyC" : "Click", dismiss:"Escape"};
let scanKeys = {}, draftKeys, recording, hoverStartup = false;
const keyNames = {Control:"Ctrl", Meta:"Cmd", Middle:"Middle click"};
const keyLabel = code => code.split(",").map(group => group.split("+").map(key =>
    keyNames[key] || key.replace(/^Key/, "").replace(/(Left|Right)$/, " $1")).join("+")).join(" / ");
let shortcuts = {}, draftShortcuts = {}, shortcutKey = null;
const shortcutLabels = {search:"Search", grab:"Grab text", hover:"Hover scan", copyHover:"Copy hover area", scan:"Toggle scan", next:"Next profile", previous:"Previous profile"};
const popupLabels = {back:"Back", replay:"Replay"};
const shortcutButtons = new Map();
function shortcutSettings(data) {
    element("shortcut-options").hidden = !Object.hasOwn(data,"shortcuts");
    shortcuts = {...data.shortcuts};
    if (data.shortcutError) statusText.textContent = data.shortcutError;
}
for (const [id, caption, labels] of [["shortcut-list","Global",shortcutLabels],["popup-keys","Popup",popupLabels]]) {
    const list = element(id);
    const heading = document.createElement("h3");
    heading.textContent = caption;
    list.append(heading);
    for (const [name, label] of Object.entries(labels)) {
        const row = document.createElement("div"), title = document.createElement("span");
        row.className = "shortcut-row";
        title.textContent = label;
        const record = document.createElement("button"), clear = document.createElement("button");
        record.dataset.shortcut = name;
        record.onclick = () => {
            if (recording) showKeys(draftKeys);
            element("key-error").textContent = "";
            shortcutRows(shortcutKey === name ? null : name);
            record.focus();
        };
        clear.textContent = "×";
        clear.title = "Disable " + label;
        clear.setAttribute("aria-label", "Disable " + label + " shortcut");
        clear.onclick = () => {
            draftShortcuts[name] = "";
            record.focus();
            saveShortcuts();
        };
        shortcutButtons.set(name, {record,clear,label});
        row.append(title, record, clear);
        list.append(row);
    }
}
function shortcutRows(active = null) {
    shortcutKey = active;
    for (const [name, {record,clear,label}] of shortcutButtons) {
        record.textContent = active === name ? "Press keys" : keyLabel(draftShortcuts[name] || "Off");
        record.toggleAttribute("data-unbound", active !== name && !draftShortcuts[name]);
        record.setAttribute("aria-label", label + " shortcut, " + record.textContent);
        record.setAttribute("aria-pressed", String(active === name));
        clear.hidden = !draftShortcuts[name];
    }
}
function saveShortcuts() {
    shortcutRows();
    send("shortcuts",{owner:activeProfile,bindings:draftShortcuts});
}
let modifiers = [], alternative = false;
function showKeys(keys, active = null) {
    draftKeys = {...keys};
    if (shortcutKey) shortcutRows();
    recording = active;
    modifiers = []; alternative = false;
    element("reserve-keys").checked = Boolean(keys.reserve);
    element("scroll-keys").checked = Boolean(keys.scroll);
    element("key-error").textContent = "";
    for (const name of Object.keys(standardKeys)) {
        const button = element(name + "-key");
        button.textContent = name === active ? "Press a key" : keyLabel(keys[name]);
        button.setAttribute("aria-pressed", String(name === active));
        button.onclick = () => {
            showKeys(draftKeys, name === recording ? null : name);
            button.focus();
        };
    }
}
element("keys").onclick = () => {
    draftShortcuts = {...shortcuts};
    loadLookupOptions(language.value);
    showCaptureOptions(language.value);
    shortcutRows();
    showKeys(scanKeys[language.value] || standardKeys);
    navigation.present(keyEditor);
};
for (const name of ["hold", "pin"]) {
    element("add-" + name).onclick = () => {
        showKeys(draftKeys, name);
        alternative = true;
        element(name + "-key").focus();
    };
}
function captureKey(code) {
    const value = alternative ? [...new Set([...draftKeys[recording].split(","), code])].join(",") : code;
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
function captureShortcut(mods, code) {
    if ((!Object.hasOwn(popupLabels,shortcutKey) && !mods.length && !/^F\d+$/.test(code)) ||
        !/^(Key[A-Z]|Digit\d|Arrow(Left|Right|Up|Down)|PageUp|PageDown|Space|F([1-9]|1[0-2]))$/.test(code)) {
        element("key-error").textContent = "Use a modifier or a function key.";
        return;
    }
    draftShortcuts[shortcutKey] = [...mods,code].join("+");
    element("key-error").textContent = "";
    saveShortcuts();
}
const modifierNames = ["Control","Shift","Alt","Meta"];
function shortcutCode({code, key}) {
    if (code && code !== "Unidentified") return code;
    if (/^[a-z]$/i.test(key)) return "Key" + key.toUpperCase();
    if (/^\d$/.test(key)) return "Digit" + key;
    return key === " " ? "Space" : key;
}
window.recordRegisteredShortcut = chord => {
    if (!keyEditor.open || !shortcutKey) return;
    const parts = chord.split("+");
    const code = parts.pop();
    captureShortcut(modifierNames.filter(key=>parts.includes(key.toLowerCase())),code);
};
keyEditor.onkeydown = event => {
    if (shortcutKey) {
        if (event.key === "Tab") { shortcutRows(); return; }
        event.preventDefault();
        event.stopPropagation();
        if (event.key === "Escape") { shortcutRows(); return; }
        const code = shortcutCode(event);
        if (event.repeat || /^(Control|Shift|Meta|Alt)/.test(code)) return;
        captureShortcut(chordModifiers(event),code);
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
element("reserve-keys").onchange = event => draftKeys.reserve = event.target.checked;
element("scroll-keys").onchange = event => draftKeys.scroll = event.target.checked;
function saveKeys(keys) {
    if (keys) showKeys(keys);
    saveScanSettings(draftKeys);
}
function saveScanSettings(keys) {
    const capture = {...keys, refresh:!element("lookup-freeze").checked,
        manual_only:!element("tray-scan").checked, auto_copy:element("auto-copy-hover").checked};
    send("scankeys", {language:activeProfile, keys:capture, startup:element("hover-startup").checked});
}
keyEditor.onchange = event => {
    const field = event.target;
    if (field.matches("#selection-lookup")) changeProfile("lookup");
    else if (field.matches("#reserve-keys,#scroll-keys")) saveKeys();
};
element("cancel-keys").onclick = () => keyEditor.close();
let beforeScan = null, resumeScan = false;
window.switchProfile = id => {
    resumeScan = Boolean(beforeScan);
    if (resumeScan) window.endScan();
    profileEditor.close();
    keyEditor.close();
    packDialog.close();
    setup.close();
    if (pinned) togglePin();
    language.value = id;
    changeProfile("select");
};
window.beginHover = () => {
    if (pinned) togglePin();
    startScan(false);
};
window.beginHold = () => {
    if (!document.querySelector("dialog[open]")) startScan(true);
};
function startScan(automatic) {
    navigation.close();
    if (pinned || composing || beforeScan || packBusy) return;
    ++revision; pending = null;
    beforeScan = {current, history: history.slice(), text: query.value, scroll: current?.article.scrollTop};
    send("scan", {language: language.value, automatic});
}
window.endScan = (error, restoreFocus = false) => {
    if (!beforeScan) return;
    ++revision; pending = null;
    pinned = false;
    current = beforeScan.current;
    history.splice(0, history.length, ...beforeScan.history);
    pages.replaceChildren(...history.map(p => p.article));
    if (current) {
        pages.append(current.article);
        current.article.scrollTop = beforeScan.scroll;
        appearance.apply(profiles?.[current.profile]?.styles);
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
    return box === current?.article && box?.classList.contains("snap") && !current.preview && !current.kanjiPanel;
}

pages.addEventListener("wheel", event => {
    const box = event.target.closest("article");
    if (!event.cancelable || !snapping(box) || !event.deltaY || event.buttons ||
        Math.abs(event.deltaX) > Math.abs(event.deltaY) || chordModifiers(event).length) return;
    const height = box.clientHeight;
    if (box.scrollHeight <= height) return;

    const y = box.scrollTop;
    const origin = box.getBoundingClientRect().top - y;
    const css = getComputedStyle(box);
    const line = parseFloat(css.lineHeight) || parseFloat(css.fontSize);
    const unit = event.deltaMode === 2 ? height : event.deltaMode === 1 ? line : 1;
    const target = y + event.deltaY * unit;
    const groups = [...box.querySelectorAll(".word-group")];
    if (groups.length < 2) return;
    if (event.deltaY < 0) groups.reverse();
    let landing = target;
    for (const group of groups) {
        if (!group.offsetHeight) continue;
        const start = group.getBoundingClientRect().top - origin;
        const crossed = event.deltaY > 0 ? start > y + .5 && start <= target : start < y - .5 && start >= target;
        if (!crossed) continue;
        landing = start;
        break;
    }
    event.preventDefault();
    box.scrollTop = landing;
}, {passive:false});

function scrollEntry(box, code) {
    if (code === 35 || code === 36) {
        box.scrollTop = code === 35 ? box.scrollHeight : 0;
        return;
    }
    const css = getComputedStyle(box);
    const line = parseFloat(css.lineHeight) || parseFloat(css.fontSize);
    const height = box.clientHeight;
    const max = Math.max(0, box.scrollHeight - height);
    if (!max) return;
    const page = Math.max(line, height - line);
    if (code === 38 || code === 40 || !snapping(box)) {
        box.scrollTop += {33:-page,34:page,38:-line,40:line}[code] || 0;
        return;
    }
    const y = box.scrollTop;
    const origin = box.getBoundingClientRect().top - y;
    const stop = value => Math.max(0, Math.min(max, Math.round(value)));
    const stops = new Set([0,max]);
    for (const group of box.querySelectorAll(".word-group")) {
        if (!group.offsetHeight) continue;
        const bounds = group.getBoundingClientRect();
        const header = group.querySelector(":scope > .headword")?.offsetHeight || 0;
        const usable = Math.max(line, height - header);
        const stride = usable - Math.min(usable / 3, 2 * line);
        const sources = [...group.querySelectorAll(".dictionary")].filter(node => node.offsetHeight);
        const starts = [bounds.top - origin, ...sources.slice(1).map(node => node.getBoundingClientRect().top - origin - header)];
        starts.forEach((start, i) => {
            stops.add(stop(start));
            const next = starts[i+1];
            const end = next === undefined ? bounds.bottom - origin : next + header;
            const last = Math.min(max, end - height);
            if (last <= start) return;
            for (let position = start + stride; position < last; position += stride)
                stops.add(stop(position));
            stops.add(stop(last));
        });
    }
    const sorted = [...stops].sort((a,b) => a - b);
    box.scrollTop = code === 34
        ? sorted.find(position => position > y + .5) ?? max
        : sorted.reverse().find(position => position < y - .5) ?? 0;
}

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
        recordings.configure(data.audio);
        shortcutSettings(data);
        hoverStartup = Boolean(data.hoverStartup);
        element("scan-key-options").hidden = !data.scrollKeys;
        element("keys").hidden = !data.scan;
        element("ocr-settings").hidden = !data.scan;
        element("hover-startup").parentElement.hidden = !data.scan;
        scanKeys = data.scanKeys || {};
        element("bundle-controls").hidden = dictionaries.hidden = !data.writable;
        startupImport = Boolean(data.importing);
        packs = data.packs || [];


        populate(data);
        if (data.settingsOnly) { navigation.open(); return; }
        timing = data.timing;
        probe = data.probe;
        trace = Boolean(data.trace);
        smokeSetup = data.smokeSetup && data.initial;
        smokeVoice = data.smokeVoice;
        query.disabled = false;
        if (!data.hover && !data.startScan) query.focus();
        painted(0, performance.now());
        if (data.startScan) startScan(false);
        else if (data.importing) query.value = data.initial;
        else if (smokeSetup) {
            openSetup();
            setupLanguage.value = data.smokeSetup;
            element("setup-form").requestSubmit();
        }
        else if (data.initial) lookup(data.initial, {preview:data.hover, offset:data.offset, vertical:data.vertical});
        else if (data.quickSetup) openSetup();
    } else if (data.type === "setup" && (data.busy || data.error)) {
        setupBusy = Boolean(data.busy);
        packControls();
        if (smokeSetup && data.error)
            send("painted", {id:1,elapsed:0,probe:{error:data.error}});
        if (setup.open) {
            element("setup-progress").hidden = !setupBusy;
            element("setup-status").textContent = data.error || "Setting up…";
            element("setup-submit").disabled = Boolean(data.busy);
            element("setup-language").disabled = Boolean(data.busy);
        } else if (!packBusy) {
            element("pack-progress").removeAttribute("value");
            element("pack-progress").hidden = !setupBusy;
            element("pack-error").textContent = setupBusy ? "Setting up…" : data.error || "";
        }
    } else if (data.type === "bundle") {
        bundleBusy = Boolean(data.busy);
        if (bundleBusy) element("storage").open = true;
        element("bundle-stop").hidden = element("bundle-progress").hidden = !bundleBusy;
        packControls();
        element("bundle-status").textContent = data.error || (data.busy ?
            (data.export ? "Exporting…" : "Importing…") : data.export ? "Exported" : "Imported");
        if (!data.busy && !data.error && !data.export) {
            refreshPacks(data);
            if (packDialog.open) dictionaries.onclick();
        }
    } else if (["audio","clip","audioChoices"].includes(data.type)) recordings.receive(data);
    else if (data.type === "login") {
        element("login").checked = data.login;
        element("login-error").textContent = data.error || "";
    } else if (data.type === "startup") {
        element("preload").checked = data.preload !== false;
        element("profile-error").textContent = data.error || "";
    } else if (data.type === "popupCss") {
        if (data.profile !== activeProfile) return;
        element("profile-error").textContent = data.error || "";
        if (!data.error) {
            profiles[data.profile].styles = data.styles;
            updatePopup(data.profile, profiles[data.profile].display);
            popupPreview.update();
        }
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
            const option = language.selectedOptions[0];
            if (option?.value === activeProfile) option.text = profile.name;
            if (previous.target !== profile.target && !pinned && !beforeScan && !current?.fromHover) edited();
        }
    } else if (data.type === "lookupSettings") {
        if (data.language !== activeProfile) return;
        profiles = data.profiles;
        scanKeys = data.scanKeys || {};
        if (data.error) loadLookupOptions(activeProfile);
        element(keyEditor.open ? "key-error" : "profile-error").textContent = data.error || data.shortcutError || "";
        if (current?.data?.owner === activeProfile) current.data.selectionLookup = profiles[activeProfile].selection;
    } else if (data.type === "profile" || data.type === "setup") {
        if (data.type === "setup") {
            setupBusy = false;
            element("pack-progress").hidden = true;
            element("pack-error").textContent = "";
            packControls();
            if (setup.open) setup.close();
        }
        const created = data.operation === "new" && createProfile.open;
        if (created) {
            submitProfile.disabled = false;
            if (data.error) { element("create-error").textContent = data.error; return; }
            createProfile.close();
        }
        if (data.error) {
            (profileEditor.open ? element("profile-error") : statusText).textContent = data.error;
            language.value = activeProfile;
            if (resumeScan) {
                resumeScan = false;
                startScan(false);
            }
            return;
        }
        recordings.configure(data.audio);
        shortcutSettings(data);
        element("confirm-remove").close();
        profileEditor.close();
        scanKeys = data.scanKeys || {};

        packs = data.packs;
        populate(data);
        popupPreview.invalidate();
        navigation.refresh(created && !dictionaries.hidden ? "dictionaries" : undefined);
        if (data.type === "setup" && smokeSetup) {
            query.value = smokeSetup;
            smokeSetup = null;
        }
        if (resumeScan) {
            resumeScan = false;
            current = null;
            history.length = 0;
            pages.replaceChildren();
            controls();
            startScan(false);
            if (beforeScan) beforeScan.refresh = true;
        } else edited();
    } else if (data.type === "shortcuts") {
        element("key-error").textContent = data.error || data.shortcutError || "";
        if (!data.error) shortcutSettings(data);
        draftShortcuts = {...shortcuts};
        shortcutRows(shortcutKey);
    } else if (data.type === "keys") {
        element(keyEditor.open ? "key-error" : "profile-error").textContent = data.error || "";
        if (data.error) showCaptureOptions(activeProfile);
        else {
            scanKeys[data.profile] = data.keys;
            hoverStartup = Boolean(data.hoverStartup);
            if (data.profile === activeProfile) showCaptureOptions(data.profile);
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
            prior.full === data.full && JSON.stringify(prior.display) === JSON.stringify(data.display) &&
            JSON.stringify(prior.kanji) === JSON.stringify(data.kanji)) {
            // A new native generation still needs a fit acknowledgement. Keep the
            // existing nodes, selection, scroll and audio state.
            current.data = data;
            if (current.sentence && prior.context !== data.context) current.sentence.textContent = data.context;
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
        packBusy = Boolean(data.busy);
        if (!data.busy) refreshPacks(data);
        if (packDialog.open && !packBusy) dictionaries.onclick();
        packControls();
        const progress = element("pack-progress");
        progress.hidden = !packBusy;
        const multiple = data.total > 1;
        if (multiple) {
            progress.max = data.total;
            progress.value = data.completed;
        } else {
            progress.removeAttribute("value");
        }
        const status = data.removing ? "Removing…" :
            multiple ? `Installing ${data.completed + 1} of ${data.total}…` : "Installing…";
        element("pack-error").textContent = packBusy ? status : data.error || "";
        if (!startupImport) return;
        if (!data.busy) startupImport = false;
        importStatus.textContent = packBusy ? status : data.error || "Dictionaries updated.";
        importStatus.hidden = false;

    } else if (data.type === "result" && data.id === inFlight) {
        inFlight = null;
        show(data);
        dispatch();
    }
};
window.activateSearch = (text, passive = false, notice = null) => {
    if (document.querySelector("dialog[open]")) return;
    if (pinned) togglePin();
    if (current?.fromHover) openSearch();
    query.value = text;
    edited();
    if (notice) statusText.textContent = notice;
    if (pending && text) pending.selection = true;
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
    ++revision; pending = null; statusText.textContent = "";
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
    send("pin", {pinned, focus});
    if (pinned && focus && current.fromHover) article.focus({preventScroll:true});
    if (trace && pinned) send("trace", {phase:"pinned",text:current.data.text});
    controls();
    if (top !== null && anchor.isConnected && anchor.getClientRects().length)
        article.scrollTop += anchor.getBoundingClientRect().top - top;
    if (pinned || !beforeScan) fit();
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
    appearance.apply(profiles?.[current.profile]?.styles);

    current.article.scrollTop = current.scroll;
    query.value = current.searchText;
    language.value = activeProfile || current.profile;
    statusText.textContent = "";
    controls();
    if (current.selection && current.selection[0].isConnected && current.selection[2].isConnected)
        getSelection().setBaseAndExtent(...current.selection);
};
function lookupSelection(text, preferred = null) {
    const selection = getSelection();
    if (text === undefined && (!current?.article.contains(selection.anchorNode) ||
        !current.article.contains(selection.focusNode))) return false;
    const word = (text ?? selection.toString()).trim();
    if (!word || Array.from(word).length > 2000) return false;
    if (beforeScan && current.fromHover && !pinned) togglePin();
    lookup(word, {nested:true, selection:true, preferred});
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
    if (!lookupSelection()) send("close");
};
pages.onmouseup = event => {
    if (event.button === 0 && current?.data.source === "ja" && current.data.selectionLookup && !event.target.closest("button,summary,a[data-lookup-term]"))
        lookupSelection();
};
pages.onkeydown = event => {
    const code = {PageUp:33, PageDown:34, ArrowUp:38, ArrowDown:40}[event.key];
    const box = event.target.closest("article");
    if ((code === 33 || code === 34) && snapping(box) && !chordModifiers(event).length && !event.target.closest("input,textarea,select,[contenteditable]")) {
        event.preventDefault();
        scrollEntry(box, code);
    }
    if (event.key === "Enter" && !event.repeat && !event.isComposing) {
        if (event.target.matches("a[data-lookup-term]")) {
            event.preventDefault();
            event.target.click();
        } else if (current?.data.source === "ja" && event.target.tagName === "ARTICLE") lookupSelection();
    }
};
window.addEventListener("blur", () => {
    if (!beforeScan && !current?.fromHover && !document.querySelector("dialog[open]")) send("blur");
});
window.dismissInactive = () => {
    if (!document.hasFocus() && !beforeScan && !current?.fromHover && !document.querySelector("dialog[open]")) send("close");
};
window.stopPlayback = () => recordings.stop();
function chordModifiers(event) {
    return modifierNames.filter(key => event.getModifierState(key));
}
document.addEventListener("keydown", event => {
    if (event.key !== "Escape" || event.isComposing || document.querySelector("dialog[open]")) return;
    if (!beforeScan) {
        event.preventDefault();
        if (event.repeat) return;
        if (current?.kanjiPanel) {
            closeKanji();
        } else if (query.value) {
            query.value = "";
            edited();
            query.focus();
        } else {
            send("close");
        }
    } else if (scanKeys[activeProfile]?.dismiss && scanKeys[activeProfile].dismiss !== "Escape") {
        event.preventDefault();
        if (event.repeat) return;
        if (pinned) togglePin();
        else send("close");
    }
}, true);
document.onkeydown = event => {
    if (event.isComposing || event.defaultPrevented || document.querySelector("dialog[open]")) return;
    if (event.code === "Comma" && (event.metaKey || event.ctrlKey) && !event.altKey && !event.shiftKey) {
        event.preventDefault();
        navigation.open();
        return;
    }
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
    else if (chord === shortcuts.replay && recordings.replay(current)) event.preventDefault();
    if (button && !button.disabled) {
        event.preventDefault();
        button.click();
    }
};
send("ready");
