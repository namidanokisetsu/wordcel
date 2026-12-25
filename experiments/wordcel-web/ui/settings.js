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
    function select(link) {
        section = link.dataset.page;
        tools.dataset.page = section;
        const title = element("settings-title");
        title.textContent = section === "switching" ? "Edit profile" : link.textContent;
        popupPreview.present(section === "popup");
        links.forEach(item => item.setAttribute("aria-current",String(item === link)));
        if (["ocr","switching","popup"].includes(section)) {
            if (panel !== element("profile-editor")) showProfileSettings();
        } else if (section === "startup") {
            present(element("general"));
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
        select(links.find(link => link.dataset.page === destination && !link.hidden) || links[0]);
    }
    host.addEventListener("close", event => {
        if (panel === event.target && !panel.open) close();
    }, true);
    tools.oncancel = event => { event.preventDefault(); close(); };
    element("tools-close").onclick = close;
    window.closeSettings = close;
    return {open,present,close,refresh};
}
