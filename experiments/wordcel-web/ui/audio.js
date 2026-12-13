"use strict";
function localAudio(element, send, page, status) {
    const panel = element("audio-panel"), list = element("audio-list");
    const volume = element("audio-volume"), mode = element("speech"), voice = element("voice");
    const synth = window.speechSynthesis;
    let settings, request = 0, player, entry, probe, fallback, utterance;
    let voices = [];
    function loadVoices() {
        voices = synth?.getVoices().filter(v => v.localService) || [];
        if (panel.open) showVoices(voice.value);
    }
    function showVoices(saved) {
        voice.replaceChildren(new Option("System default", ""));
        for (const v of voices) voice.add(new Option(v.name, v.voiceURI));
        if (saved && !voices.some(v => v.voiceURI === saved)) voice.add(new Option(saved, saved));
        voice.value = saved || "";
        voice.disabled = mode.value === "off";
    }
    synth?.addEventListener("voiceschanged", loadVoices);
    loadVoices();
    mode.onchange = () => voice.disabled = mode.value === "off";
    function speak(text, language, playback) {
        const lang = language.toLowerCase().split("-")[0];
        const selected = voices.find(v => playback.voice ? v.voiceURI === playback.voice :
            v.lang.toLowerCase().split(/[-_]/)[0] === lang);
        if (!selected) {
            status.textContent = "No local voice for this language.";
            return;
        }
        const speech = new SpeechSynthesisUtterance(text);
        speech.lang = selected.lang;
        speech.voice = selected;
        speech.volume = playback.volume / 100;
        speech.onerror = () => {
            if (utterance === speech) status.textContent = "Speech unavailable.";
        };
        speech.onend = () => { if (utterance === speech) utterance = null; };
        utterance = speech;
        synth.speak(speech);
    }
    function stop() {
        request++;
        entry = fallback = null;
        if (utterance) {
            utterance = null;
            synth.cancel();
        }
        if (player) {
            player.pause();
            player.removeAttribute("src");
            player = null;
        }
    }
    const sentence = element("sentence-audio");
    sentence.append(element("audio-mark").content.cloneNode(true));
    sentence.onclick = () => {
        const item = page();
        const text = item?.data.context || item?.data.text;
        if (!text?.trim()) return;
        stop();
        entry = item;
        status.textContent = "";
        const playback = (item.data.otherAudio || settings).playback;
        speak(text, item.data.source, {volume:playback.volume});
    };
    function render() {
        element("audio-name").textContent = settings.file || "";
        element("audio-remove").disabled = !settings.file;
        element("autoplay").value = settings.playback?.autoplay ?? "pin";
        volume.value = settings.playback?.volume ?? 80;
        mode.value = settings.playback?.speech || "auto";
        showVoices(settings.playback?.voice);
        list.replaceChildren();
        const order = new Set([...settings.enabled, ...settings.names]);
        for (const name of order) {
            const row = document.createElement("div"), label = document.createElement("label");
            const enabled = document.createElement("input"), up = document.createElement("button");
            up.textContent = "↑";
            up.title = "Move up";
            up.onclick = () => {
                if (!row.previousElementSibling) return;
                list.insertBefore(row,row.previousElementSibling);
                save();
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
    element("audio-remove").onclick = () => send("audiosources",{owner:activeProfile,enabled:null});
    element("audio-close").onclick = () => panel.close();
    panel.onchange = save;
    function save() {
        if (!volume.reportValidity() || !volume.value) return;
        send("audiosources", {
            owner:activeProfile,
            playback:{autoplay:element("autoplay").value, volume:Number(volume.value), speech:mode.value, voice:voice.value},
            enabled:[...list.querySelectorAll("input:checked")].map(v => v.value)
        });
    }
    function attach(body, item) {
        body.querySelectorAll(".play-clip,.audio-settings").forEach(button => button.remove());
        const sources = item.data.otherAudio || settings;
        if (!sources) return;
        const playback = sources.playback;
        const recordings = sources.enabled.length > 0;
        body.querySelectorAll("[data-group] > .headword").forEach((header, i) => {
            const pair = item.data.recordings?.[i];
            if (!pair) return;
            const [term,reading] = pair;
            const button = document.createElement("button");
            button.hidden = item.data.display?.wordAudioButton === false;
            const text = !playback || playback.speech === "off" ? "" :
                playback.speech === "term" ? term : playback.speech === "reading" ? reading : reading || term;
            const icons = header.querySelector(".entry-actions") || header;
            if (!recordings && !text) {
                if (!item.data.otherAudio) {
                    button.className = "audio-settings";
                    button.title = "Audio settings";
                    button.append(element("audio-mark").content.cloneNode(true));
                    button.onclick = () => element("audio-options").click();
                    icons.append(button);
                }
                return;
            }
            button.className = "play-clip";
            if (recordings) button.dataset.recording = "true";
            button.append(element("audio-mark").content.cloneNode(true));
            button.title = recordings ? "Play recording" : "Speak";
            const play = (source, speechOnly = false) => {
                stop();
                entry = item;
                status.textContent = "";
                const speech = () => speak(text, item.data.source, playback);
                if (speechOnly || !recordings) return speech();
                if (text && !source && !probe) fallback = speech;
                send("play", {request,term,reading,source,language:item.data.source,profile:item.profile});
            };
            button.onmousedown = e => e.preventDefault();
            button.onclick = e => { e.stopPropagation(); play(null); };
            button.oncontextmenu = e => {
                e.preventDefault();
                if (!recordings) return;
                const select = document.createElement("select");
                select.add(new Option("Source",""));
                for (const name of sources.enabled) select.add(new Option(name,name));
                if (text) select.add(new Option("System voice", ""));
                select.onchange = () => { if (select.selectedIndex) play(select.value, !select.value); select.remove(); };
                select.onblur = () => select.remove();
                button.after(select);
                select.focus();
            };
            icons.append(button);
        });
    }
    return {
        stop, attach,
        autoplay(item, event, played) {
            const source = item.data.otherAudio || settings;
            const pair = item.data.recordings?.[0];
            if (source?.playback?.autoplay !== event || !pair) return;
            const button = item.article.querySelector("[data-group] .play-clip");
            const key = JSON.stringify([item.data.source, ...pair]);
            if (!button || played?.has(key)) return;
            played?.add(key);
            button.click();
        },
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
        display() {
            const item = page();
            if (entry && item !== entry) stop();
            sentence.hidden = !item?.data.display?.sentenceAudioButton || !!item.kanjiPanel ||
                !(item.data.otherAudio || settings)?.playback;
            sentence.disabled = !(item?.data.context || item?.data.text)?.trim();
            const icons = !sentence.hidden && item.fromHover && item.article.querySelector(".entry-actions");
            const container = icons || element("actions");
            if (sentence.parentNode !== container) {
                const before = icons ? icons.querySelector(".play-clip,.audio-settings") : element("translate");
                container.insertBefore(sentence, before);
            }
        },
        receive(data) {
            if (data.type === "audio") {
                element("audio-error").textContent = data.error || "";
                if (!data.error) {
                    const changed = settings?.file !== data.audio.file || JSON.stringify(settings?.names) !== JSON.stringify(data.audio.names);
                    this.configure(data.audio);
                    if (changed && panel.open) render();
                    if (page()) attach(page().article,page());
                }
                return;
            }
            if (data.request !== request || !entry || entry !== page()) return;
            const report = probe;
            probe = null;
            if (data.data.error) {
                if (fallback) return fallback();
                status.textContent = data.data.error;
                report?.({error:data.data.error});
                return;
            }
            const uri = data.data.uri;
            if (!uri?.startsWith("data:audio/")) return;
            if (data.data.source?.includes(" · ")) status.textContent = data.data.source;
            player = new Audio(uri);
            player.volume = ((entry.data.otherAudio || settings).playback?.volume ?? 80) / 100;
            if (report) {
                const clip = player;
                clip.muted = true;
                clip.onended = () => report({source:data.data.source, duration:clip.duration, ended:clip.ended});
                clip.onerror = () => report({error:"decode"});
            }
            player.play().catch(error => {
                report?.({error:error.name});
                if (request !== data.request) return;
                player = null;
                if (fallback) return fallback();
                status.textContent = "Cannot play this recording.";
            });
        }
    };
}
