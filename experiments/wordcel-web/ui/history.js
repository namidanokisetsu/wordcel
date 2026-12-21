"use strict";

function historyBrowser(element, send, open) {
    const panel = element("history-panel"), list = element("history-list");
    const search = element("history-query"), filter = element("history-language");
    const more = element("history-more"), count = element("history-count");
    let settings, identity, claimed, token, timer = null, revision = 0, offset = 0;

    function reset() {
        clearTimeout(timer);
        timer = null;
        identity = null;
        claimed = false;
    }
    function display(page, mode, restored = false) {
        const data = page.data;
        if (!data.token) return;
        const key = JSON.stringify([data.source, data.text, data.context, data.span]);
        if (identity !== key) {
            reset();
            identity = key;
            claimed = !settings?.enabled || restored;
        }
        token = data.token;
        if (claimed || !settings?.[mode]) return;
        const record = () => {
            timer = null;
            claimed = true;
            send("record", {token, mode});
        };
        if (mode === "hover") {
            if (timer === null) timer = setTimeout(record, settings.delay * 1000);
        } else {
            clearTimeout(timer);
            record();
        }
    }
    function browse(append = false) {
        offset = append ? list.childElementCount : 0;
        more.disabled = true;
        send("browse", {revision:++revision, text:search.value, language:filter.value, offset});
    }
    function preferences(value) {
        settings = value;
        element("visits").hidden = !value;
        if (!value) return;
        for (const [key, state] of Object.entries(value)) {
            const field = element("record-" + key);
            if (field.type === "checkbox") field.checked = state;
            else field.value = state;
            field.onchange = () => {
                if (!field.checkValidity()) { field.reportValidity(); return; }
                clearTimeout(timer);
                timer = null;
                claimed = true;
                settings = {...settings, [key]:field.type === "checkbox" ? field.checked : Number(field.value)};
                send("historysettings", {settings});
            };
        }
    }
    function row(item) {
        const card = document.createElement("section");
        const button = document.createElement("button"), remove = document.createElement("button");
        button.textContent = item.words.map(([, term, reading]) => reading && term !== reading ?
            term + " [" + reading + "]" : term).join(" · ") || item.form;
        button.title = new Date(item.timestamp * 1000).toLocaleString();
        button.onclick = () => { panel.close(); open(item); };
        remove.textContent = "×";
        remove.title = "Delete encounter";
        remove.onclick = () => send("forget", {id:item.id});
        card.append(button, remove);
        const context = document.createElement("div");
        context.dir = "auto";
        const chars = Array.from(item.context);
        const marked = document.createElement("mark");
        marked.textContent = chars.slice(item.start, item.end).join("");
        context.append(chars.slice(0, item.start).join(""), marked, chars.slice(item.end).join(""));
        card.append(context);
        if (item.excerpt) {
            const note = document.createElement("small");
            note.textContent = item.excerpt;
            card.append(note);
        }
        return card;
    }
    function receive(data) {
        if (data.type === "historySettings") return preferences(data.settings);
        if (!panel.open) return;
        if (data.type === "historyChanged") return browse();
        if (data.error) { count.textContent = data.error; return; }
        if (data.revision !== revision) return;
        const result = data.result;
        if (!offset) {
            list.replaceChildren();
            const previous = filter.value;
            filter.replaceChildren(new Option("All", ""));
            for (const code of result.languages) filter.add(new Option(code.toUpperCase(), code));
            if (result.languages.includes(previous)) filter.value = previous;
            else if (previous) return browse();
        }
        list.append(...result.rows.map(row));
        count.textContent = String(result.total);
        more.hidden = list.childElementCount >= result.total;
        more.disabled = false;
    }
    element("visits").onclick = () => { navigation.present(panel); search.focus(); browse(); };
    element("history-close").onclick = () => panel.close();
    const confirm = element("confirm-clear");
    element("history-clear").onclick = () => confirm.showModal();
    element("keep-history").onclick = () => confirm.close();
    element("delete-history").onclick = () => { confirm.close(); send("clearhistory"); };
    search.oninput = filter.onchange = () => browse();
    more.onclick = () => browse(true);
    return {display, reset, preferences, receive};
}
