"use strict";
function localTranslation(element, send, page) {
    const panel = element("translation-panel"), button = element("translate");
    const box = element("translated"), output = box.querySelector("span");
    let settings, active, importingFor, id = 0;
    const enabled = () => page()?.data.otherTranslation ?? settings?.enabled;
    function cancel() {
        if (active) send("canceltranslation");
        active = null;
        button.title = "Translate";
    }
    function display() {
        if (active && page() !== active) cancel();
        // Keep a passage and its output together in one scrollable article.
        const anchor = page()?.passage || element("pages");
        if (anchor.nextElementSibling !== box) anchor.after(box);
        const unavailable = !settings || !!page()?.preview || page()?.data.otherTranslation === false || !!page()?.kanjiPanel;
        button.hidden = unavailable || page()?.data.display?.translateButton === false;
        button.disabled = unavailable || !page();
        if (!active) button.title = enabled() ? "Translate" : "Translation settings";
        if (page()?.sentence) {
            page().sentence.disabled = unavailable || !enabled();
            page().sentence.title = page().sentence.disabled ? "" : active ? "Stop translation" : "Translate sentence";
        }
        if (!active) {
            output.textContent = page()?.translation || "";
            box.hidden = !output.textContent || unavailable;
        }
    }
    const provider = element("translation-provider"), models = element("translation-profile");
    const pick = element("model-pick"), progress = element("model-progress"), stop = element("model-stop");
    const download = element("model-download"), backend = element("translation-backend");
    if (navigator.platform.startsWith("Mac")) {
        for (const option of [...backend.options]) if (["cuda","vulkan"].includes(option.value)) option.remove();
    }
    const remove = element("model-remove"), file = element("model-file");
    file.onchange = () => remove.textContent = "Remove";
    models.onchange = () => {
        const custom = models.value.startsWith("gguf:");
        download.textContent = custom ? "Get runtime" : "Download";
        remove.textContent = "Remove";
    };
    remove.onclick = () => {
        if (remove.textContent === "Remove") remove.textContent = "Confirm removal";
        else send("modelremove",{profile:file.value});
    };
    download.onclick = () => send("modeldownload",{profile:models.value,backend:backend.value});
    pick.onclick = () => { importingFor = activeProfile; send("modelpick"); };
    stop.onclick = () => send("canceljob");
    function choices(items) {
        const previous = models.value;
        for (const option of [...models.options]) if (option.value.startsWith("gguf:")) option.remove();
        file.replaceChildren();
        for (const [id,label] of Object.entries(items)) {
            models.add(new Option(label,id));
            file.add(new Option(label,id));
        }
        element("model-files").hidden = pick.hidden || !file.length;
        if (previous) models.value = previous;
        if (!models.value) models.selectedIndex = 0;
        models.onchange();
    }
    provider.onchange = () => {
        element("managed-model").hidden = provider.value !== "server";
        element("custom-server").hidden = provider.value === "server";
    };
    element("translation-options").onclick = () => {
        if (settings.profile?.startsWith("gguf:") && ![...models.options].some(o => o.value === settings.profile))
            models.add(new Option("Missing model",settings.profile));
        for (const [key, value] of Object.entries(settings)) {
            const field = element("translation-" + key);
            field[field.type === "checkbox" ? "checked" : "value"] = value;
        }
        provider.onchange();
        models.onchange();
        element("translation-error").textContent = "";
        navigation.present(panel);
    };
    element("translation-cancel").onclick = () => panel.close();
    panel.onchange = event => {
        if (event?.target === file) return;
        const draft = {};
        for (const key of Object.keys(settings)) {
            const field = element("translation-" + key);
            if (!field.reportValidity()) return;
            draft[key] = field.type === "number" ? Number(field.value) :
                field.type === "checkbox" ? field.checked : field.value.trim();
        }
        send("translationsettings", {owner:activeProfile,settings:draft});
    };
    element("translation-close").onclick = () => {
        cancel();
        if (page()) delete page().translation;
        display();
    };
    button.onclick = () => {
        if (page()?.data.otherTranslation === false) return;
        if (!enabled()) { element("translation-options").click(); return; }
        if (active) { cancel(); display(); return; }
        active = page();
        if (!active) return;
        const {source,target,context,text} = active.data;
        button.title = "Stop translation";
        box.hidden = false;
        output.textContent = "…";
        send("translate", {id:++id, source,target,profile:active.profile,text:context || text});
    };
    return {
        configure(value) {
            cancel();
            settings = value;
            element("translation-options").hidden = !value;
            display();
        },
        display, cancel,
        models(items, writable) {
            download.hidden = pick.hidden = !writable;
            choices(items || {});
        },
        receive(data) {
            if (data.type === "translationModels") {
                const busy = data.progress !== undefined;
                file.disabled = remove.disabled = models.disabled = backend.disabled = download.disabled = pick.disabled = busy;
                stop.hidden = progress.hidden = !busy;
                progress.value = data.progress || 0;
                if (data.items) choices(data.items);
                if (data.selected && panel.open && models.value !== data.selected && importingFor === activeProfile) {
                    models.value = data.selected;
                    models.onchange();
                    if (models.value) panel.onchange();
                }
                if (!busy) importingFor = null;
                element("translation-error").textContent = data.error || "";
                return;
            }
            if (data.type === "translationSettings") {
                element("translation-error").textContent = data.error || "";
                if (!data.error) this.configure(data.translation);
                return;
            }
            if (!active || active !== page() || data.id !== id) return;
            output.textContent = data.error || data.value;
            if (data.done) {
                if (!data.error) active.translation = data.value;
                active = null;
                button.title = "Translate";
            }
        }
    };
}
