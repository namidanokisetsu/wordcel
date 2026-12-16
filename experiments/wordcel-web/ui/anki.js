"use strict";
function ankiCards(element, send, status, recordings) {
    const panel = element("anki-panel"), rows = element("anki-fields");
    const sources = {"":"Skip", expression:"Word", reading:"Reading", word_audio:"Word audio", picture:"Screenshot", glossary:"Definitions", "glossary-first":"First definition group",
        encountered_form:"Encountered form", dictionary_term:"Dictionary form", sentence:"Sentence", sentence_furigana:"Sentence furigana", sentence_translation:"Translation",
        "popup-selection-text":"Selection", source:"Dictionary", language:"Language", frequency:"Frequency",
        "kanji-details":"Kanji details", pitch:"Pitch accent", pitch_positions:"Pitch positions", pitch_categories:"Pitch categories"};
    let settings, request = 0, checking;
    const pending = new Map();
    const address = element("anki-endpoint"), key = element("anki-key"), clear = element("anki-clear-key");
    const refresh = element("anki-refresh"), deck = element("anki-deck"), model = element("anki-model");
    const names = element("anki-names"), decks = element("anki-decks"), models = element("anki-models");
    let removeKey = false, loading;
    function resetCatalog() {
        loading = null;
        refresh.disabled = false;
        for (const list of [names,decks,models]) list.replaceChildren();
        element("anki-error").textContent = "";
    }
    function browse(type) {
        loading = ++request;
        refresh.disabled = true;
        element("anki-error").textContent = "";
        send("ankibrowse", {...connection(),request:loading,model:type});
    }
    refresh.onclick = () => { resetCatalog(); browse(); };
    function checkDestination() {
        const missing = [];
        for (const [field, list, label] of [[deck,decks,"deck"],[model,models,"note type"]]) {
            if (list.options.length && !Array.from(list.options).some(option => option.value === field.value.trim()))
                missing.push(label);
        }
        element("anki-error").textContent = missing.length ? "Choose a " + missing.join(" and ") + " from Anki." : "";
        return !missing.length;
    }
    deck.oninput = checkDestination;
    model.oninput = () => { names.replaceChildren(); checkDestination(); };
    model.onchange = () => {
        if (Array.from(models.options).some(option => option.value === model.value)) browse(model.value);
    };
    function fill(list, values) {
        list.replaceChildren(...values.map(name => new Option(name, name)));
    }
    const scope = element("anki-scope"), allow = element("anki-allow"), other = element("anki-other");
    const allModels = element("anki-all-models");
    scope.onchange = allow.onchange = () => {
        element("anki-prevent").hidden = allow.checked;
        element("anki-extra").hidden = scope.value !== "decks";
    };
    function connection() {
        return {endpoint:address.value.trim(), key:key.value || (removeKey ? "" : undefined)};
    }
    function keyHint() {
        const saved = settings.hasKey && !removeKey && address.value.trim() === settings.endpoint;
        key.placeholder = saved ? "Saved" : "Optional";
        clear.hidden = !saved && !key.value;
    }
    clear.onclick = () => {
        resetCatalog();
        removeKey = true;
        key.value = "";
        keyHint();
        save();
    };
    address.oninput = () => { key.value = ""; resetCatalog(); keyHint(); };
    key.oninput = () => { resetCatalog(); keyHint(); };
    panel.onclose = () => { if (!panel.open) { key.value = ""; resetCatalog(); } };
    function row(name, source) {
        const line = document.createElement("div"), input = document.createElement("input");
        const select = document.createElement("select"), remove = document.createElement("button");
        input.setAttribute("list", names.id);
        input.value = name;
        input.placeholder = "Anki field";
        for (const [value, label] of Object.entries(sources)) select.add(new Option(label, value));
        select.value = Object.hasOwn(sources, source) ? source : "";
        remove.textContent = "×";
        remove.title = "Remove field";
        remove.onclick = () => { line.remove(); save(); };
        line.append(input, select, remove);
        rows.append(line);
    }
    element("anki-options").onclick = () => {
        for (const key of ["enabled","allow"]) element("anki-" + key).checked = settings[key];
        scope.value = settings.duplicates?.scope || "deck";
        other.value = (settings.duplicates?.decks || []).join("\n");
        allModels.checked = !!settings.duplicates?.all_models;
        scope.onchange();
        element("anki-tags").value = settings.tags.join(" ") || (!settings.model ? "wordcel" : "");
        resetCatalog();
        address.value = settings.endpoint || "";
        key.value = "";
        removeKey = false;
        keyHint();
        element("anki-deck").value = settings.deck;
        element("anki-model").value = settings.model || "Basic";
        rows.replaceChildren();
        for (const [name, source] of Object.entries(settings.fields)) row(name, source);
        if (!rows.childElementCount) { row("Front","expression"); row("Back","glossary"); }
        element("anki-error").textContent = "";
        navigation.present(panel);
    };
    element("anki-add").onclick = () => row("", "reading");
    element("anki-close").onclick = () => panel.close();
    panel.onchange = event => {
        if (event.target !== model || !loading) save();
    };
    function save() {
        if (element("anki-enabled").checked && !checkDestination()) return;
        const fields = Object.create(null);
        for (const line of rows.children) {
            const name = line.firstChild.value.trim();
            if (!name || Object.hasOwn(fields,name)) {
                element("anki-error").textContent = "Use distinct field names.";
                return;
            }
            fields[name] = line.children[1].value;
        }
        send("ankisettings", {owner:activeProfile,settings:{...connection(), fields, enabled:element("anki-enabled").checked, allow:allow.checked,
            duplicates:{scope:scope.value, all_models:allModels.checked,
                decks:[...new Set(other.value.split("\n").map(d => d.trim()).filter(Boolean))]},
            deck:element("anki-deck").value.trim(), model:element("anki-model").value.trim(),
            tags:element("anki-tags").value.split(/\s+/).filter(Boolean)}});
    }
    return {
        discovered({request, catalog, error}) {
            if (!panel.open || loading !== request) return;
            loading = null;
            refresh.disabled = false;
            if (error) element("anki-error").textContent = error;
            else if (catalog.fields) {
                if (model.value !== catalog.model) return;
                fill(names, catalog.fields);
                const previous = new Map(Array.from(rows.children, line => [line.firstChild.value, line.children[1].value]));
                rows.replaceChildren();
                catalog.fields.forEach((name, i) => row(name, previous.get(name) ?? catalog.suggestions[i]));
                if (checkDestination() && element("anki-enabled").checked) save();
            } else {
                fill(decks, catalog.decks);
                fill(models, catalog.models);
                if (!deck.value) deck.value = catalog.decks[0] || "";
                if (!model.value) model.value = catalog.models[0] || "";
                checkDestination();
                model.onchange();
            }
        },
        configure(value, switched = false) {
            if (switched) {
                panel.close();
                pending.clear();
            }
            settings = value;
            element("anki-options").hidden = !value;
        },
        attach(body, token, page) {
            if (!token) return;
            body.querySelectorAll("[data-group] > .headword").forEach((header, group) => {
                const button = document.createElement("button");
                button.className = "save-note";
                button.hidden = page.data.display?.ankiButton === false;
                button.title = "Save to Anki";
                button.append(element("anki-mark").content.cloneNode(true));
                button.onmousedown = e => e.preventDefault();
                button.onclick = e => {
                    e.stopPropagation();
                    button.disabled = true;
                    pending.set(++request, button);
                    const token = page.data.ankiToken;
                    if (button.noteIds) {
                        send("ankisave", {token,group,selection:"",translation:"",request,open:button.noteIds});
                        return;
                    }
                    const range = window.getSelection();
                    const selection = body.contains(range.anchorNode) && body.contains(range.focusNode) ? range.toString() : "";
                    send("ankisave", {token,group,selection,clip:recordings.clip(),translation:page.translation || "",request});
                };
                header.append(button);
            });
        },
        check(page) {
            const token = page?.data.ankiToken;
            if (!token || page.preview || page.data.display?.ankiButton === false || checking === token) return;
            const buttons = page.article.querySelectorAll(".save-note");
            if (!buttons.length) return;
            checking = token;
            for (const button of buttons) {
                if (button.noteIds || button.disabled) continue;
                button.replaceChildren(element("anki-checking").content.cloneNode(true));
                button.title = "Checking Anki…";
            }
            send("ankicheck", {token});
        },
        checked(page, {token,groups,allow}) {
            if (page?.data.ankiToken !== token || checking !== token) return;
            page.article.querySelectorAll(".save-note").forEach((button,index) => {
                if (button.disabled || button.noteIds) return;
                const ids = groups?.[index];
                if (ids?.length && !allow) {
                    button.noteIds = ids;
                    button.textContent = "✓";
                    button.title = "Open in Anki";
                } else {
                    button.replaceChildren(element("anki-mark").content.cloneNode(true));
                    button.title = !ids ? "Add to Anki (status unavailable)" : ids.length ? "Add another note" : "Save to Anki";
                }
            });
        },
        saved({request,error,ids,existing}) {
            const button = pending.get(request);
            if (!button) return;
            pending.delete(request);
            button.disabled = false;
            if (!button.noteIds) button.replaceChildren(element("anki-mark").content.cloneNode(true));
            if (ids) {
                button.noteIds = ids;
                button.textContent = existing ? "↗" : "✓";
            }
            button.title = button.noteIds ? "Open in Anki" : "Save to Anki";
            if (button.isConnected) status.textContent = error || (existing ? "Already in Anki." : "");
        }
    };
}
