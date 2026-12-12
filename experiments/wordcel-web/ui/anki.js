"use strict";
function ankiCards(element, send, status) {
    const panel = element("anki-panel"), rows = element("anki-fields");
    const sources = {expression:"Word", reading:"Reading", glossary:"Definitions", "glossary-first":"First definition group",
        encountered_form:"Encountered form", dictionary_term:"Dictionary form", sentence:"Sentence", sentence_translation:"Translation",
        "popup-selection-text":"Selection", source:"Dictionary", language:"Language", frequency:"Frequency",
        pitch_positions:"Pitch positions", pitch_categories:"Pitch categories"};
    let settings, request = 0;
    const pending = new Map();
    const address = element("anki-endpoint"), key = element("anki-key"), clear = element("anki-clear-key");
    let removeKey = false;
    function connection() {
        return {endpoint:address.value.trim(), key:key.value || (removeKey ? "" : undefined)};
    }
    function keyHint() {
        const saved = settings.hasKey && !removeKey && address.value.trim() === settings.endpoint;
        key.placeholder = saved ? "Saved" : "Optional";
        clear.hidden = !saved && !key.value;
    }
    clear.onclick = () => {
        removeKey = true;
        key.value = "";
        keyHint();
    };
    address.oninput = key.oninput = keyHint;
    panel.onclose = () => { key.value = ""; };
    function row(name, source) {
        const line = document.createElement("div"), input = document.createElement("input");
        const select = document.createElement("select"), remove = document.createElement("button");
        input.value = name;
        input.placeholder = "Anki field";
        for (const [value, label] of Object.entries(sources)) select.add(new Option(label, value));
        select.value = source;
        remove.textContent = "×";
        remove.title = "Remove field";
        remove.onclick = () => line.remove();
        line.append(input, select, remove);
        rows.append(line);
    }
    element("anki-options").onclick = () => {
        for (const key of ["enabled","allow"]) element("anki-" + key).checked = settings[key];
        element("anki-tags").value = settings.tags.join(" ") || (!settings.model ? "wordcel" : "");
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
        panel.showModal();
    };
    element("anki-add").onclick = () => row("", "reading");
    element("anki-close").onclick = () => panel.close();
    element("anki-apply").onclick = () => {
        const fields = Object.create(null);
        for (const line of rows.children) {
            const name = line.firstChild.value.trim();
            if (!name || Object.hasOwn(fields,name)) {
                element("anki-error").textContent = "Use distinct field names.";
                return;
            }
            fields[name] = line.children[1].value;
        }
        send("ankisettings", {settings:{...connection(), fields, enabled:element("anki-enabled").checked, allow:element("anki-allow").checked,
            deck:element("anki-deck").value.trim(), model:element("anki-model").value.trim(),
            tags:element("anki-tags").value.split(/\s+/).filter(Boolean)}});
    };
    return {
        configure(value) {
            settings = value;
            element("anki-options").hidden = !value;
        },
        attach(body, token, page) {
            if (!token) return;
            body.querySelectorAll("[data-group] > .headword").forEach((header, group) => {
                const button = document.createElement("button");
                button.className = "save-note";
                button.title = "Save to Anki";
                button.textContent = "+";
                button.onmousedown = e => e.preventDefault();
                button.onclick = e => {
                    e.stopPropagation();
                    const range = window.getSelection();
                    const selection = body.contains(range.anchorNode) && body.contains(range.focusNode) ? range.toString() : "";
                    button.disabled = true;
                    pending.set(++request, button);
                    send("ankisave", {token,group,selection,translation:page.translation || "",request});
                };
                header.append(button);
            });
        },
        saved({request,error}) {
            const button = pending.get(request);
            if (!button) return;
            pending.delete(request);
            button.disabled = !error;
            button.textContent = error ? "+" : "✓";
            button.title = error || "Saved";
            status.textContent = error || "";
        }
    };
}
