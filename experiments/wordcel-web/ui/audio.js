"use strict";
function localAudio(element, send, page, status) {
    const panel = element("audio-panel"), list = element("audio-list");
    let settings, request = 0, player, entry, probe;
    function stop() {
        request++;
        entry = null;
        if (player) {
            player.pause();
            player.removeAttribute("src");
            player = null;
        }
    }
    function render() {
        element("audio-name").textContent = settings.file || "";
        element("audio-remove").disabled = element("audio-apply").disabled = !settings.file;
        list.replaceChildren();
        const order = new Set([...settings.enabled, ...settings.names]);
        for (const name of order) {
            const row = document.createElement("div"), label = document.createElement("label");
            const enabled = document.createElement("input"), up = document.createElement("button");
            up.textContent = "↑";
            up.title = "Move up";
            up.onclick = () => {
                if (row.previousElementSibling) list.insertBefore(row,row.previousElementSibling);
            };
            enabled.type = "checkbox";
            enabled.value = name;
            enabled.checked = settings.enabled.includes(name);
            label.append(enabled, name);
            row.append(up,label);
            list.append(row);
        }
    }
    element("audio-options").onclick = () => {
        render();
        element("audio-error").textContent = "";
        navigation.present(panel);
    };
    element("audio-pick").onclick = () => send("audiopick");
    element("audio-remove").onclick = () => send("audiosources",{enabled:null});
    element("audio-close").onclick = () => panel.close();
    element("audio-apply").onclick = () => send("audiosources", {
        enabled:[...list.querySelectorAll("input:checked")].map(v => v.value)
    });
    function attach(body, item) {
        body.querySelectorAll(".play-clip").forEach(button => button.remove());
        const sources = item.data.otherAudio || settings;
        if (!sources?.enabled.length) return;
        body.querySelectorAll("[data-group] > .headword").forEach((header, i) => {
            const pair = item.data.recordings?.[i];
            if (!pair) return;
            const [term,reading] = pair;
            const button = document.createElement("button");
            button.className = "play-clip";
            button.append(element("audio-mark").content.cloneNode(true));
            button.title = "Play recording";
            const play = source => {
                stop();
                entry = item;
                status.textContent = "";
                send("play", {request,term,reading,source,profile:item.profile});
            };
            button.onmousedown = e => e.preventDefault();
            button.onclick = e => { e.stopPropagation(); play(null); };
            button.oncontextmenu = e => {
                e.preventDefault();
                const select = document.createElement("select");
                select.add(new Option("Source",""));
                for (const name of sources.enabled) select.add(new Option(name,name));
                select.onchange = () => { if (select.selectedIndex) play(select.value); select.remove(); };
                select.onblur = () => select.remove();
                button.after(select);
                select.focus();
            };
            header.append(button);
        });
    }
    return {
        stop, attach,
        clip() { return player && entry === page() ? request : undefined; },
        exercise(button) {
            return new Promise(resolve => {
                probe = resolve;
                button.click();
            });
        },
        configure(value) {
            stop();
            settings = value;
            element("audio-options").hidden = !value;
        },
        display() { if (entry && page() !== entry) stop(); },
        receive(data) {
            if (data.type === "audio") {
                element("audio-error").textContent = data.error || "";
                if (!data.error) {
                    this.configure(data.audio);
                    render();
                    if (page()) attach(page().article,page());
                }
                return;
            }
            if (data.request !== request || !entry || entry !== page()) return;
            const report = probe;
            probe = null;
            if (data.data.error) {
                status.textContent = data.data.error;
                report?.({error:data.data.error});
                return;
            }
            const uri = data.data.uri;
            if (!uri?.startsWith("data:audio/")) return;
            player = new Audio(uri);
            if (report) {
                const clip = player;
                clip.muted = true;
                clip.onended = () => report({source:data.data.source, duration:clip.duration, ended:clip.ended});
                clip.onerror = () => report({error:"decode"});
            }
            player.play().catch(error => {
                report?.({error:error.name});
                if (request === data.request) status.textContent = "Cannot play this recording.";
            });
        }
    };
}
