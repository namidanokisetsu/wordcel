"use strict";
const element = id => document.getElementById(id);
const query = element("query"), language = element("language"), pin = element("pin");
const pages = element("pages"), back = element("back"), statusText = element("status");
const send = (action, fields = {}) => window.ipc.postMessage(JSON.stringify({action, ...fields}));
const tags = new Set("div p h2 h3 ol ul li span small b strong i em u s br hr blockquote table tbody tr td th sup sub ruby rt details summary".split(" "));
const styles = "color background-color font-size font-weight font-style text-decoration border border-radius margin margin-left padding-left text-align".split(" ");
let revision = 0, pinned = false, current = null, pending = null;
let timing = false;
const history = [];

function painted(id, start) {
    if (timing) requestAnimationFrame(() => document.fonts.ready.then(() => requestAnimationFrame(() => {
        send("painted", {id, elapsed: performance.now() - start});
    })));
}

// Parse in an inert template. Only copy display elements into the live document.
function content(html) {
    const template = document.createElement("template");
    template.innerHTML = html;
    function copy(node) {
        if (node.nodeType === Node.TEXT_NODE) return document.createTextNode(node.data);
        const tag = node.localName;
        if (!tag || ["style", "script", "iframe", "object", "img", "svg", "math"].includes(tag))
            return document.createDocumentFragment();
        const href = tag === "a" ? node.getAttribute("href") || "" : "";
        const result = document.createElement(tags.has(tag) ? tag : "span");
        if (["rtl", "ltr"].includes(node.dir)) result.dir = node.dir;
        if (node.className && typeof node.className === "string") result.className = node.className;
        if (tag === "details") result.open = node.open;
        if (tag === "ol" && node.hasAttribute("start")) result.start = node.start;
        for (const key of styles) {
            const value = node.style?.getPropertyValue(key);
            if (value && !/[()\\]/.test(value)) result.style.setProperty(key, value);
        }
        for (const child of node.childNodes) result.append(copy(child));
        if (/^suggest:\d+$/.test(href)) {
            const button = document.createElement("button");
            button.textContent = result.textContent;
            button.addEventListener("click", () => lookup(button.textContent, false, 0, language.value, true));
            return button;
        }
        return result;
    }
    const output = document.createDocumentFragment();
    for (const child of template.content.childNodes) output.append(copy(child));
    return output;
}

function controls() {
    pin.disabled = !current;
    pin.setAttribute("aria-pressed", String(pinned));
    pin.textContent = pinned ? "Unpin" : "Pin";
    back.hidden = !history.length;
    element("open").hidden = !current?.fromHover;
    document.body.classList.toggle("from-hover", Boolean(current?.fromHover));
}

async function fit() {
    const page = current;
    if (!page?.fromHover) { send("fit", {height:null}); return; }
    await document.fonts.ready;
    if (page !== current || !page.fromHover) return;
    const chrome = document.body.offsetHeight - pages.clientHeight;
    const height = Math.ceil(page.article.firstElementChild.offsetHeight + chrome);
    // Use the same compact and pinned bounds as QuickLookupWindow.
    send("fit", {height: Math.min(screen.availHeight, 340, Math.max(page.preview ? 72 : 190, height))});
}

function display(article, html) {
    const body = document.createElement("section");
    body.append(content(html));
    article.replaceChildren(body);
}

function lookup(text, preview = false, offset = 0, profile = language.value, nested = false) {
    if (preview && pinned) return;
    pending = {id: ++revision, preview, profile, nested, start: performance.now()};
    statusText.textContent = "";
    send("lookup", {id: revision, text, language: profile, preview, offset});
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
    const {preview, profile, start, nested} = pending;
    pending = null;
    if (data.error) { statusText.textContent = data.error; return; }
    if (nested) remember();
    else {
        history.length = 0;
        pages.replaceChildren();
    }
    const article = document.createElement("article");
    article.lang = data.source;
    article.tabIndex = 0;
    current = {article, data, preview, profile, fromHover:preview};
    display(article, preview ? data.preview : data.full);
    pages.append(article);
    query.value = data.text;
    language.value = profile;
    controls();
    fit();
    painted(data.id, start);
}

window.receive = data => {
    if (data.version !== 1) return;
    if (data.type === "init") {
        if (data.css) {
            const style = document.createElement("style");
            style.textContent = data.css;
            document.head.append(style);
        }
        for (const code of data.languages) language.add(new Option(code.toUpperCase(), code));
        language.value = data.language;
        timing = data.timing;
        query.disabled = false;
        if (!data.hover) query.focus();
        painted(0, performance.now());
        if (data.initial) lookup(data.initial, data.hover, data.offset);
    } else if (data.type === "result") show(data);
};
// Controlled OCR replay uses code-point offsets, as does Wordcel's capture pipeline.
window.hover = (context, offset, profile) => lookup(context, true, offset, profile);

element("search").onsubmit = event => {
    event.preventDefault();
    if (query.value.trim()) lookup(query.value);
};
query.oninput = () => { ++revision; pending = null; statusText.textContent = ""; };
language.onchange = () => {
    ++revision; pending = null;
    if (query.value.trim()) lookup(query.value);
};
pin.onclick = () => {
    if (!current) return;
    ++revision; pending = null;
    pinned = !pinned;
    if (current.fromHover) {
        current.preview = !pinned;
        display(current.article, pinned ? current.data.full : current.data.preview);
    }
    send("pin", {pinned});
    controls();
    fit();
};
element("open").onclick = () => {
    current.fromHover = false;
    if (current.preview) { display(current.article, current.data.full); current.preview = false; }
    controls(); fit(); query.focus(); query.select();
};
back.onclick = () => {
    if (!history.length) return;
    ++revision; pending = null;
    current.article.remove();
    current = history.pop();
    current.article.hidden = false;
    current.article.scrollTop = current.scroll;
    if (current.selection) getSelection().setBaseAndExtent(...current.selection);
    query.value = current.data.text;
    language.value = current.profile;
    statusText.textContent = "";
    controls();
    fit();
};
function lookupSelection() {
    const word = getSelection().toString().trim();
    if (word) lookup(word, false, 0, language.value, true);
}
pages.ondblclick = lookupSelection;
pages.onkeydown = event => {
    if (event.key === "Enter" && event.target.tagName === "ARTICLE") lookupSelection();
};
element("dismiss").onclick = () => send("close");
document.onkeydown = event => {
    if (event.isComposing) return;
    if (event.key === "Escape") send("close");
    if (event.altKey && event.key === "ArrowLeft") { event.preventDefault(); back.click(); }
};
send("ready");
