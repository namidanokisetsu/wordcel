"use strict";

function settingsNavigation(tools, element, send) {
    const host = element("settings-page"), filter = element("settings-filter");
    const links = [...tools.querySelectorAll("nav button[data-page]")];
    let section, panel;
    const searchTerms = {
        startup:"login windows preload ocr start with profile", lookup:"selection ocr language scan freeze search all profiles", switching:"target add name duplicate delete rename",
        shortcuts:"keys hotkeys pin dismiss hover grab text", popup:"snap scrolling close cursor exit grace preview limit meanings compact appearance font theme wiktionary pitch frequency furigana grammar inflection conjugation",
        dictionaries:"import zip remove order", anki:"anki connect deck note fields"
    };
    function leave() {
        if (!panel) return;
        panel.close();
        document.body.append(panel);
        panel = null;
    }
    function present(dialog) {
        if (!tools.open) return dialog.showModal();
        if (dialog !== panel) {
            leave();
            host.append(dialog);
            panel = dialog;
            dialog.show();
        }
    }
    let updates = {};
    function storage(rows) {
        if (rows) updates = rows;
        const revisions = Object.create(null);
        element("storage-list").replaceChildren(...profilePacks().map(pack => {
            const row = document.createElement("p");
            const size = pack.bytes ? " · " + (pack.bytes / 1e6).toLocaleString(undefined,{maximumFractionDigits:1}) + " MB" : "";
            const update = updates[pack.id];
            row.textContent = pack.title + " · " + pack.language.toUpperCase() + size + (update ? " · " + update.status : "");
            if (update?.revision) revisions[pack.id] = update.revision;
            return row;
        }));
        element("update-all").disabled = element("check-updates").disabled || !Object.keys(revisions).length;
        element("update-all").onclick = () => send("dictionaryupdates",{owner:activeProfile,requested:revisions});
    }
    element("check-updates").onclick = () => send("dictionaryupdates",{owner:activeProfile});
    function select(link) {
        section = link.dataset.page;
        tools.dataset.page = section;
        const title = element("settings-title");
        title.textContent = link.textContent;
        if (link.closest("details") === element("profile-settings") || section === "switching" || section === "storage") {
            const source = document.createElement("span");
            source.textContent = languageName(profiles?.[activeProfile]?.language || activeProfile);
            title.append(source);
        }
        links.forEach(item => item.setAttribute("aria-current",String(item === link)));
        if (["lookup","startup","switching","popup"].includes(section)) {
            if (panel !== element("profile-editor")) element("profile").onclick();
            if (section === "popup") element("display-options").open = true;
        } else if (section === "storage" || section === "about") {
            if (section === "storage") storage();
            present(element(section));
        } else {
            link.onclick();
            if (section === "shortcuts") element("shortcut-options").open = true;
        }
        if (panel) panel.scrollTop = 0;
    }
    for (const link of links) link.addEventListener("click", event => {
        if (!tools.open) return;
        event.stopImmediatePropagation();
        select(link);
    },true);
    function open() {
        if (tools.open) return;
        if (window.wordcelSettings === false) return send("settings",{open:true});
        tools.showModal();
        if (!window.wordcelSettings) send("settings",{open:true});
        select(links.find(link => !link.hidden && link.dataset.page === (section || "lookup")) || links[0]);
        tools.focus();
    }
    function close() {
        if (!tools.open) return;
        document.activeElement?.blur();
        leave();
        filter.value = "";
        filter.oninput();
        tools.close();
        send("settings",{open:false});
    }
    function refresh(destination = section) {
        if (!tools.open) return;
        leave();
        if (destination !== section) {
            filter.value = "";
            filter.oninput();
        }
        select(links.find(link => link.dataset.page === destination && !link.hidden) || element("profile"));
    }
    filter.oninput = () => {
        const word = filter.value.trim().toLowerCase();
        for (const link of links) {
            const terms = link.textContent.toLowerCase() + " " + (searchTerms[link.dataset.page] || "");
            link.classList.toggle("filtered", !terms.includes(word));
            const group = link.closest("details");
            if (word && group && !link.classList.contains("filtered")) group.open = true;
        }
    };
    host.addEventListener("close", event => {
        if (panel === event.target && !panel.open) close();
    }, true);
    tools.oncancel = event => { event.preventDefault(); close(); };
    element("tools-close").onclick = close;
    element("more").onclick = open;
    window.closeSettings = close;
    return {present,close,refresh,storage};
}
