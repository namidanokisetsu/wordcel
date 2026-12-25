"use strict";

function settingsNavigation(tools, element, send) {
    const host = element("settings-page");
    const links = [...tools.querySelectorAll("nav button[data-page]")];
    let section, panel;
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
    function sizeLabel(bytes) {
        const [unit, scale] = bytes >= 1e9 ? ["GB",1e9] : bytes >= 1e6 ? ["MB",1e6] : ["KB",1e3];
        return (bytes / scale).toLocaleString(undefined,{maximumFractionDigits:2}) + " " + unit;
    }
    function storage() {
        const rowsForProfile = profilePacks();
        const total = rowsForProfile.reduce((sum, pack) => sum + (pack.bytes || 0), 0);
        element("storage-total").textContent = rowsForProfile.length
            ? sizeLabel(total) + " in " + rowsForProfile.length +
                (rowsForProfile.length === 1 ? " dictionary" : " dictionaries")
            : "No dictionaries installed";
        element("storage-list").replaceChildren(...rowsForProfile.map(pack => {
            const row = document.createElement("p");
            const size = pack.bytes ? sizeLabel(pack.bytes) : "";
            const usage = document.createElement("span");
            usage.textContent = size;
            row.append(pack.title, usage);
            return row;
        }));
    }
    function select(link) {
        section = link.dataset.page;
        tools.dataset.page = section;
        const title = element("settings-title");
        title.textContent = section === "switching" ? "Edit profile" : link.textContent;
        popupPreview.present(section === "popup");
        links.forEach(item => item.setAttribute("aria-current",String(item === link)));
        if (["lookup","ocr","startup","switching","popup"].includes(section)) {
            if (panel !== element("profile-editor")) element("profile").onclick();
        } else {
            link.onclick();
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
        select(links.find(link => !link.hidden && link.dataset.page === (section || "popup")) || links[0]);
        tools.focus();
    }
    function close() {
        if (!tools.open) return;
        document.activeElement?.blur();
        leave();
        popupPreview.present(false);
        tools.close();
        send("settings",{open:false});
    }
    function refresh(destination = section) {
        if (!tools.open) return;
        leave();
        select(links.find(link => link.dataset.page === destination && !link.hidden) || element("profile"));
    }
    host.addEventListener("close", event => {
        if (panel === event.target && !panel.open) close();
    }, true);
    tools.oncancel = event => { event.preventDefault(); close(); };
    element("tools-close").onclick = close;
    window.closeSettings = close;
    return {open,present,close,refresh,storage};
}
