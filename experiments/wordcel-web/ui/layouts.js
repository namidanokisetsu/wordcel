"use strict";
const defaultLayout = {html:'<slot name="headword"></slot>\n<slot name="dictionaries"></slot>', css:""};

function scopedCSS(css, root) {
    const sheet = new CSSStyleSheet();
    sheet.replaceSync(css);
    if (css.trim() && !sheet.cssRules.length) throw Error("Check the CSS rules.");
    function scope(rule) {
        if (rule instanceof CSSMediaRule || rule instanceof CSSSupportsRule) {
            const type = rule instanceof CSSMediaRule ? "media" : "supports";
            return "@" + type + " " + rule.conditionText + " {" + Array.from(rule.cssRules, scope).join("\n") + "}";
        }
        if (!(rule instanceof CSSStyleRule)) throw Error("Use CSS selector rules.");
        const selector = rule.selectorText === ":scope" ? root : root + " :is(" + rule.selectorText + ")";
        const nested = Array.from(rule.cssRules || [], child => child.cssText).join("\n");
        return selector + " {" + rule.style.cssText + nested + "}";
    }
    return Array.from(sheet.cssRules, scope).join("\n");
}

function compileLayout(layout) {
    const template = document.createElement("template");
    template.innerHTML = layout.html;
    const slots = new Set(["headword", "dictionaries"]);
    const elements = new Set(("div section header footer aside article hr main span p br h1 h2 h3 h4 h5 h6 " +
        "strong b i em u small sup sub mark code pre blockquote figure figcaption details summary " +
        "ul ol li dl dt dd table thead tbody tr th td ruby rt bdi").split(" "));
    for (const node of template.content.querySelectorAll("*")) {
        if (node.localName === "slot") {
            if (!slots.delete(node.name) || node.attributes.length !== 1 || node.childNodes.length)
                throw Error("Use one empty slot for headword and one for dictionaries.");
        } else if (!elements.has(node.localName)
                   || Array.from(node.attributes).some(a => !["class","dir","lang","title","open","style"].includes(a.name)))
            throw Error("Use static HTML without scripts or event handlers.");
    }
    if (slots.size) throw Error("Both headword and dictionaries slots are required.");
    function scoped(root) {
        const rules = [scopedCSS(layout.css, root)];
        const dictionaries = layout.dictionaries || {};
        const visibility = (selector, labels, examples) => {
            if (labels) rules.push(selector + " :is(.part-of-speech,.grammar-label,.grammar) {display:none!important}");
            if (examples) rules.push(selector + " .example {display:none!important}");
        };
        let other = root + " .dictionary";
        for (const [source, style] of Object.entries(dictionaries)) {
            const attr = "[data-dictionary=" + CSS.escape(source) + "]";
            const selector = root + " .dictionary" + attr;
            rules.push(scopedCSS(style.css, selector));
            visibility(selector, style.hide_labels ?? layout.hide_labels, style.hide_examples ?? layout.hide_examples);
            other += ":not(" + attr + ")";
        }
        visibility(other, layout.hide_labels, layout.hide_examples);
        return rules.join("\n");
    }
    return {template, scoped};
}

function arrange(article, template) {
    for (const group of article.querySelectorAll("[data-group]")) {
        const fragment = template.content.cloneNode(true);
        for (const slot of fragment.querySelectorAll("slot")) {
            const block = group.querySelector('[data-slot="' + slot.name + '"]');
            if (block) slot.replaceWith(block);
        }
        group.replaceChildren(fragment);
    }
}

function layoutEditor(getPage, getProfile, save) {
    const byId = id => document.getElementById(id);
    const editor = byId("editor"), select = byId("preset"), name = byId("preset-name");
    const html = byId("html-code"), css = byId("css-code"), error = byId("layout-error");
    const source = byId("style-source"), labels = byId("labels-rule"), examples = byId("examples-rule");
    const liveStyle = document.createElement("style");
    document.head.append(liveStyle);
    let profiles = {}, profile, copying = false, rules, scope;
    const state = id => Object.hasOwn(profiles, id) ? profiles[id] : {selected:"", presets:{}};
    const preset = (id, key) => key && Object.hasOwn(state(id).presets, key) ? state(id).presets[key] : defaultLayout;
    function saveScope() {
        const hide = control => control.value === "inherit" ? null : control.value === "hide";
        const value = {css:css.value, hide_labels:hide(labels), hide_examples:hide(examples)};
        if (!scope) Object.assign(rules, value);
        else if (value.css || value.hide_labels !== null || value.hide_examples !== null)
            rules.dictionaries[scope] = value;
        else delete rules.dictionaries[scope];
    }
    function loadScope() {
        scope = source.value;
        const value = scope ? rules.dictionaries[scope] || {} : rules;
        css.value = value.css || "";
        for (const [control, key] of [[labels, "hide_labels"], [examples, "hide_examples"]]) {
            control.replaceChildren(new Option("As supplied", "show"), new Option("Hide", "hide"));
            if (scope) control.add(new Option("Use layout default", "inherit"), 0);
            control.value = value[key] == null && scope ? "inherit" : value[key] ? "hide" : "show";
        }
    }
    source.onchange = () => { saveScope(); loadScope(); };
    const draft = () => { saveScope(); return {...rules, html:html.value}; };

    function render(page, draftLayout) {
        const style = page.sample || liveStyle;
        const saved = state(page.profile);
        // Default markup already has this order, including the sources and native disclosures.
        if (!saved.selected && !page.layout && !draftLayout) { style.textContent = ""; return; }
        let selected = saved.selected, compiled;
        let styles;
        try {
            compiled = draftLayout || compileLayout(preset(page.profile, saved.selected));
            styles = compiled.scoped("#pages article");
        } catch (error) {
            if (draftLayout) throw error;
            compiled = compileLayout(defaultLayout); styles = ""; selected = "";
        }
        const article = page.article, scroll = article.scrollTop;
        const box = article.getBoundingClientRect();
        const anchor = article.getRootNode().elementFromPoint(box.left + box.width / 2, box.top + 1);
        const top = anchor && article.contains(anchor) ? anchor.getBoundingClientRect().top : null;
        const selection = getSelection();
        const range = article.contains(selection.anchorNode) && article.contains(selection.focusNode)
            ? [selection.anchorNode, selection.anchorOffset, selection.focusNode, selection.focusOffset] : null;
        if (page.layoutHTML !== compiled.template.innerHTML) {
            arrange(article, compiled.template);
            page.layoutHTML = compiled.template.innerHTML;
        }
        style.textContent = styles;
        article.scrollTop = top !== null && anchor.isConnected ? scroll + anchor.getBoundingClientRect().top - top : scroll;
        if (range && range[0].isConnected && range[2].isConnected) selection.setBaseAndExtent(...range);
        page.layout = draftLayout ? "draft" : selected;
    }

    function fields(value) {
        html.value = value.html;
        rules = {...value, dictionaries:Object.assign(Object.create(null), structuredClone(value.dictionaries || {}))};
        const sources = new Set([...profilePacks().map(pack => pack.title), ...Object.keys(rules.dictionaries), ...(getPage()?.data.entries || []).map(e => e.source)]);
        source.replaceChildren(new Option("All dictionaries", ""));
        for (const title of sources) source.add(new Option(title, title));
        byId("name-row").hidden = !copying;
        byId("apply-layout").hidden = !copying;
        loadScope();
        byId("reset-layout").disabled = !copying && !select.value;
        error.textContent = "";
    }

    byId("layouts").onclick = () => {
        profile = getProfile(); copying = false;
        const saved = state(profile);
        select.replaceChildren(new Option("Wordcel", ""));
        for (const key of Object.keys(saved.presets)) select.add(new Option(key, key));
        select.value = saved.selected;
        fields(preset(profile, select.value));
        navigation.present(editor);
    };
    select.onchange = () => {
        copying = false;
        fields(preset(profile, select.value));
        save(profile, select.value, null);
    };
    byId("duplicate").onclick = () => {
        copying = true;
        const base = (select.value || "Wordcel") + " copy";
        let unique = base;
        for (let n = 2; Object.hasOwn(state(profile).presets, unique); ++n) unique = base + " " + n;
        name.value = unique; fields(draft()); name.select();
    };
    byId("reset-layout").onclick = () => {
        fields(defaultLayout);
        if (!copying) apply(false);
        else preview();
    };
    byId("cancel-layout").onclick = () => editor.close();
    function preview() {
        try {
            const compiled = compileLayout(draft());
            const page = popupPreview.page();
            if (page) render(page, compiled);
            error.textContent = "";
        } catch (e) { error.textContent = e.message; }
    }
    function apply(close) {
        try {
            let key = copying ? name.value.trim() : select.value;
            if (!copying && !key) {
                key = "Custom";
                for (let n = 2; Object.hasOwn(state(profile).presets, key); ++n) key = "Custom " + n;
            }
            if (copying && (!key || Object.hasOwn(state(profile).presets, key) || key === "Wordcel"))
                throw Error("Choose a new layout name.");
            const value = draft();
            compileLayout(value).scoped("#pages article");
            if (!copying && !select.value) {
                select.add(new Option(key, key));
                select.value = key;
                byId("reset-layout").disabled = false;
            }
            save(profile, key, value);
            byId("apply-layout").disabled = close;
        } catch (e) { error.textContent = e.message; }
    }
    byId("apply-layout").onclick = () => apply(true);
    html.oninput = css.oninput = preview;
    html.onchange = css.onchange = labels.onchange = examples.onchange = () => {
        if (!copying) apply(false);
        else preview();
    };
    return {
        init(data) { profiles = data || {}; },
        saved(data) {
            const close = byId("apply-layout").disabled;
            byId("apply-layout").disabled = false;
            if (data.error) { error.textContent = data.error; return; }
            profiles[data.profile] = data.saved;
            if (close && profile === data.profile && editor.open) byId("layouts").onclick();
            const page = getPage();
            if (page && page.profile === data.profile) {
                if (editor.open && page.sample && !close) preview();
                else render(page);
            }
        },
        render, preview
    };
}
