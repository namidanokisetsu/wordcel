"use strict";
function localAudio(element, send, page, status, lookupSelection, {embedded = false} = {}) {
    const panel = element("audio-panel"), volume = element("audio-volume");
    const preferred = element("preferred-source"), voice = element("voice");
    const synth = window.speechSynthesis;
    const menu = element("read-menu"), recordingChoices = element("read-recordings");
    const copy = element("read-copy"), lookup = element("read-lookup"), read = element("read-play");
    const targets = new WeakMap();
    const examples = ".example-original,.example-translation,.example-sentence,.example";
    const excluded = "rt,summary,button,a,.source,.part-of-speech,.grammar-label,.sense-tags,.usage,.sense-number,.related,.example-credit";
    let settings, sequence = 0, active, last, popup;
    let voices = [];
    const base = code => code?.toLowerCase().split(/[-_]/)[0];
    const visible = node => node.getClientRects().length && getComputedStyle(node).visibility === "visible" &&
        (!node.checkVisibility || node.checkVisibility({checkOpacity:true,checkVisibilityCSS:true}));
    const ready = (block, item) => item === page() && !item.preview && visible(block);
    const playing = (block, selection) => active?.block === block && active.selection === selection?.text;
    const config = item => item?.data.otherAudio || settings;
    function available(language, options) {
        const list = voices.filter(v => !language || base(v.lang) === base(language));
        if (options?.ema && (!language || base(language) === "tr"))
            list.push({name:"EMA Lightning",voiceURI:"wordcel:ema",lang:"tr"});
        return list;
    }
    function renderVoices(saved) {
        const lang = typeof profiles === "undefined" ? null : profiles?.[activeProfile]?.language;
        voice.replaceChildren(new Option("System default", ""));
        for (const v of available(lang, settings)) voice.add(new Option(v.name, v.voiceURI));
        if (saved && ![...voice.options].some(option => option.value === saved))
            voice.add(new Option(saved, saved));
        voice.value = saved || "";
    }
    function loadVoices() {
        voices = synth?.getVoices().filter(v => v.localService) || [];
        if (panel?.open) renderVoices(settings?.playback?.voice);
    }
    synth?.addEventListener("voiceschanged", loadVoices);
    loadVoices();

    function renderSettings() {
        element("audio-name").textContent = settings.file || "";
        element("audio-remove").disabled = !settings.file;
        volume.value = settings.playback?.volume ?? 80;
        preferred.replaceChildren(new Option("Any source", ""));
        for (const name of settings.names || []) preferred.add(new Option(name, name));
        preferred.value = settings.preferred || "";
        if (preferred.selectedIndex < 0) preferred.selectedIndex = 0;
        element("preferred-source-row").hidden = (settings.names?.length || 0) < 2;
        renderVoices(settings.playback?.voice);
    }
    if (panel) {
        element("audio-options").onclick = () => {
            renderSettings();
            element("audio-error").textContent = "";
            navigation.present(panel);
        };
        element("audio-pick").onclick = () => send("audiopick");
        element("audio-remove").onclick = () => send("audiosources", {owner:activeProfile,remove:true});
        element("audio-close").onclick = () => panel.close();
        panel.onchange = () => {
            if (!volume.reportValidity() || volume.value === "") return;
            send("audiosources", {owner:activeProfile,preferred:preferred.value,
                playback:{volume:Number(volume.value),voice:voice.value}});
        };
    }

    function spokenText(block, painted = true, textNodes) {
        const pieces = [];
        function visit(node) {
            if (node.nodeType === Node.TEXT_NODE) {
                pieces.push(node.data);
                if (node.data.trim()) textNodes?.push(node);
            } else if (node.nodeType === Node.ELEMENT_NODE) {
                if (node !== block && (node.matches("[data-speak]:not([data-read-reference]),[hidden]") ||
                    (node.matches(excluded) && !node.matches("a[data-lookup-term]")) ||
                    (painted && (node.closest("details:not([open])") ||
                        getComputedStyle(node).display === "none" ||
                        getComputedStyle(node).visibility !== "visible")))) return;
                if (node.matches("div,p,li,br")) pieces.push(" ");
                for (const child of node.childNodes) visit(child);
                if (node.matches("div,p,li")) pieces.push(" ");
            }
        }
        visit(block);
        return pieces.join("").replace(/\s+/g, " ").trim();
    }
    function highlightSpeech(textNodes, selection) {
        const ranges = [];
        if (selection) {
            // Derive every range before wrapping starts and changes DOM offsets.
            const root = selection.commonAncestorContainer;
            if (root.nodeType === Node.TEXT_NODE) textNodes = [root];
            else {
                const walker = document.createTreeWalker(root, NodeFilter.SHOW_TEXT);
                while (walker.nextNode()) {
                    if (selection.intersectsNode(walker.currentNode)) textNodes.push(walker.currentNode);
                }
            }
        }
        for (const node of textNodes) {
            const start = node === selection?.startContainer ? selection.startOffset : 0;
            const end = node === selection?.endContainer ? selection.endOffset : node.length;
            if (!node.data.slice(start, end).trim()) continue;
            ranges.push([node, start, end]);
        }
        return ranges.map(([node, start, end]) => {
            const range = new Range();
            range.setStart(node, start);
            range.setEnd(node, end);
            const span = document.createElement("span");
            span.className = "spoken-text";
            range.surroundContents(span);
            return span;
        });
    }
    function mark(block, item, pair) {
        const tagged = block.closest("[lang]");
        const explicit = tagged && item.article.contains(tagged) && tagged !== item.article ? tagged.lang : "";
        const dictionary = block.closest("[data-dictionary]")?.dataset.dictionary;
        const definitionLanguage = item.data.definitionLanguages?.[dictionary] || item.data.target;
        const language = pair || block.matches(".context,.lookup-text,.example-original") ? explicit || item.data.source :
            explicit || (block.matches(".example-translation") ? item.data.target :
                block.matches(".example,.example-item") ? item.data.source :
                definitionLanguage || item.data.source);
        block.dataset.speak = pair ? "headword" : "text";
        targets.set(block, {item, pair, language});
    }
    function attach(body, item) {
        body.querySelectorAll("[data-group] > .headword h2").forEach((heading, index) => {
            const pair = item.data.recordings?.[index];
            if (pair || item.data.source !== "ja") mark(heading, item, pair);
        });
        const blocks = body.querySelectorAll(".context,.lookup-text,.entry-senses,.entry-senses :is(li,.sense,.meaning,.reading-heading,.gloss,.explanation,[lang],.example-item,.example,.example-original,.example-translation)");
        for (const block of [...blocks].reverse()) {
            if (block.closest(excluded) || block.matches("ol,ul,details") ||
                (block.closest(".example") && !block.matches(examples))) continue;
            if (block.matches(".example,.example-item") && block.querySelector(".example-original,.example-translation,.example-card")) continue;
            if (block.matches(".sense,.meaning,.explanation") && block.querySelector(":scope > :is(ol,ul)")) continue;
            if (block.matches(".reading-heading,.entry-senses") && block.querySelector("[data-speak]")) continue;
            if (!spokenText(block, false)) continue;
            mark(block, item);
        }
        for (const reference of body.querySelectorAll("[data-read-reference]")) {
            if (spokenText(reference, false)) mark(reference, item);
        }
    }
    function finish(job, result) {
        if (active !== job) return;
        active = null;
        const parents = new Set();
        for (const span of job.highlights) {
            parents.add(span.parentNode);
            span.replaceWith(...span.childNodes);
        }
        for (const parent of parents) parent?.normalize();
        job.report?.(result);
    }
    function stop() {
        const job = active;
        if (!job) return;
        finish(job, {error:"stopped"});
        if (job.native) send("stopaudio");
        if (job.utterance) synth.cancel();
        if (job.player) {
            job.player.pause();
            job.player.removeAttribute("src");
        }
    }
    function fail(job, error) {
        if (active !== job) return;
        status.textContent = error;
        finish(job, {error});
    }
    function request(job, audio) {
        job.native = true;
        send("play", {request:job.id,profile:job.target.item.profile,audio});
    }
    function speak(job, chosen) {
        const {language, item} = job.target;
        const options = config(item);
        const list = available(language, options);
        const voiceId = chosen || options?.playback?.voice;
        const selected = list.find(v => v.voiceURI === voiceId) ||
            list.find(v => v.default) || list.find(v => v.voiceURI !== "wordcel:ema");
        if (!selected) return fail(job, "No local voice for this language.");
        if (selected.voiceURI === "wordcel:ema") {
            job.fallback = false;
            request(job, {kind:"ema",text:job.text});
            return;
        }
        const utterance = new SpeechSynthesisUtterance(job.text);
        utterance.lang = selected.lang;
        utterance.voice = selected;
        utterance.volume = job.volume;
        utterance.onend = () => finish(job);
        utterance.onerror = () => fail(job, "Speech unavailable.");
        job.utterance = utterance;
        synth.speak(utterance);
    }
    function play(block, {source, voice:chosen, report, replay = false, selection} = {}) {
        const target = selection ? {item:page(), language:selection.language} : targets.get(block);
        if (!target || !ready(block, target.item)) return false;
        if (playing(block, selection) && !replay && !source && !chosen) {
            stop();
            return true;
        }
        const [term, reading] = target.pair || [];
        stop();
        const textNodes = [];
        const visibleText = selection?.text ?? spokenText(block, true, textNodes);
        const text = reading || term || visibleText;
        if (!text) return false;
        status.textContent = "";
        last = block;
        const options = config(target.item);
        const highlights = highlightSpeech(textNodes, selection?.range);
        const job = {id:++sequence, block, target, text, report, highlights,
            selection:selection?.text, volume:(options?.playback?.volume ?? 80)/100};
        active = job;
        if (term && options?.file && !chosen) {
            job.fallback = !source && !report;
            request(job, {kind:"recording",term,reading,source});
        } else speak(job, chosen);
        return true;
    }

    function closeMenu(restoreFocus = false) {
        if (!popup) return;
        const block = popup.block;
        popup = null;
        menu.hidden = true;
        if (restoreFocus && block.isConnected) (block.matches("button,a[tabindex],[tabindex]") ? block : block.closest("article"))?.focus({preventScroll:true});
    }
    function placeMenu() {
        menu.style.left = Math.max(0, Math.min(popup.x, innerWidth - menu.offsetWidth)) + "px";
        menu.style.top = Math.max(0, Math.min(popup.y, innerHeight - menu.offsetHeight)) + "px";
    }
    function sources(values) {
        recordingChoices.replaceChildren(...values.map(source => {
            const button = document.createElement("button");
            button.textContent = source;
            button.onclick = () => {
                const {block} = popup;
                closeMenu(true);
                play(block, {source});
            };
            return button;
        }));
        recordingChoices.hidden = !values.length;
    }
    function selectedText(item) {
        const selected = getSelection();
        if (selected.isCollapsed || !item.article.contains(selected.anchorNode) ||
            !item.article.contains(selected.focusNode)) return null;
        const text = selected.toString().trim();
        if (!text) return null;
        const node = selected.anchorNode.nodeType === Node.ELEMENT_NODE
            ? selected.anchorNode : selected.anchorNode.parentElement;
        const tagged = node.closest("[lang]");
        const language = (tagged && tagged !== item.article && tagged.lang) ||
            targets.get(blockAt(node))?.language || item.data.source;
        return {text, language, range:selected.getRangeAt(0).cloneRange()};
    }
    function context(item, node, x, y, selection = selectedText(item)) {
        if (!item.article.contains(node)) return false;
        const link = node.closest("[data-lookup-term]");
        const block = blockAt(link?.parentElement || node);
        const leaf = node.closest("h2,summary,.tr-grammar-tag,.grammar-label,.part-of-speech,.usage,.related,.example-credit") ||
            (node.closest(".entry-senses") && node.firstChild && !node.children.length ? node : null);
        const anchor = block || link || leaf || item.article;
        const copyText = selection?.text || (block || link || leaf)?.innerText.trim();
        const term = selection?.text;
        const target = block && targets.get(block);
        const readable = !item.preview && (selection || target && ready(block, item));
        if (!copyText && !term && !readable) return false;
        const options = config(item);
        popup = {id:++sequence,block:anchor,x,y};
        copy.hidden = !copyText;
        copy.onclick = () => {
            send("copy", {text:copyText});
            closeMenu(true);
        };
        lookup.hidden = !lookupSelection || !term || Array.from(term).length > 2000;
        lookup.onclick = () => { closeMenu(true); lookupSelection(term, item.profile); };
        read.hidden = !readable;
        read.textContent = playing(anchor, selection) ? "Stop reading" : "Read aloud";
        read.onclick = () => { closeMenu(true); play(anchor, {selection}); };
        sources([]);
        const pair = readable && !selection && target?.pair;
        menu.hidden = false;
        placeMenu();
        menu.querySelector("button:not([hidden])").focus({preventScroll:true});
        if (pair && options?.file) {
            const [term,reading] = pair;
            send("play", {request:popup.id,profile:item.profile,audio:{kind:"sources",term,reading}});
        }
        return true;
    }
    const host = element("pages");
    function blockAt(node) {
        return node.closest("[data-read-reference][data-speak]") ||
            (!node.closest(excluded) && node.closest("[data-speak]"));
    }
    function readClick(event) {
        if (event.defaultPrevented || event.button !== 0 || event.ctrlKey || event.metaKey ||
            event.shiftKey || event.altKey || !getSelection().isCollapsed) return;
        let block = blockAt(event.target);
        const previewGloss = event.target.closest(".turkdict-preview-glosses .gloss");
        if (previewGloss) {
            const dictionary = previewGloss.closest("[data-dictionary]");
            block = [...dictionary.querySelectorAll(".entry-senses .gloss[data-speak]")]
                .find(gloss => gloss.textContent === previewGloss.textContent && visible(gloss));
        }
        if (block) play(block);
    }
    host.addEventListener("click", event => {
        if (!embedded || page()?.data.source === "ja") readClick(event);
    });
    let pointerSelection;
    host.addEventListener("pointerdown", event => {
        const item = page();
        // WebKit can select the clicked word before it dispatches contextmenu.
        pointerSelection = item && (event.button === 2 || (event.button === 0 && event.ctrlKey))
            ? {item, selection:selectedText(item)} : undefined;
    }, true);
    host.addEventListener("contextmenu", event => {
        const item = page();
        const selection = pointerSelection?.item === item ? pointerSelection.selection : undefined;
        pointerSelection = undefined;
        if (embedded && !event.isTrusted) return;
        const handled = item && context(item, event.target, event.clientX, event.clientY, selection);
        if (handled || !embedded) event.preventDefault();
        if (handled && embedded) event.stopPropagation();
    });
    if (!embedded) document.addEventListener("contextmenu", event => {
        if (!event.target.closest("input,textarea,[contenteditable=true]")) event.preventDefault();
    });
    host.addEventListener("keydown", event => {
        const item = page(), block = event.target.closest("[data-speak]");
        if (!item || event.repeat || event.isComposing || (embedded && !event.isTrusted)) return;
        if (event.key === "ContextMenu" || event.shiftKey && event.key === "F10") {
            const rect = event.target.getBoundingClientRect();
            event.preventDefault();
            context(item, event.target, rect.left, rect.bottom);
        } else if (event.target === block && getSelection().isCollapsed &&
            [" ","Enter"].includes(event.key) && play(block)) event.preventDefault();
        if (embedded && event.defaultPrevented) event.stopPropagation();
    });
    document.addEventListener("pointerdown", event => {
        if (popup && !menu.contains(event.target)) closeMenu();
    });
    document.addEventListener("keydown", event => {
        if (popup && event.key === "Escape") {
            closeMenu(true);
            event.preventDefault();
            event.stopImmediatePropagation();
        }
    }, true);
    host.addEventListener("scroll", () => closeMenu(), true);
    host.addEventListener("toggle", () => { if (active && !ready(active.block,active.target.item)) stop(); }, true);
    window.addEventListener("blur", () => closeMenu());

    return {
        readClick,
        stop,
        closeMenu,
        hasDatabase(item) { return Boolean(config(item)?.file); },
        replay(item) {
            const block = targets.get(last)?.item === item && visible(last) ? last : item?.article.querySelector("[data-speak]");
            return Boolean(block && play(block, {replay:true}));
        },
        exercise(block, voice) {
            return new Promise(resolve => {
                let highlighted = "";
                if (!play(block, {voice, report:result => resolve({...result, highlighted,
                    highlightCleared:!block.querySelector(".spoken-text")})})) {
                    resolve({error:"unavailable"});
                    return;
                }
                highlighted = [...block.querySelectorAll(".spoken-text")].map(node => node.textContent)
                    .join("").replace(/\s+/g, " ").trim();
            });
        },
        configure(value) {
            stop();
            settings = value;
            if (panel) element("audio-options").hidden = !value;
        },
        display() {
            const item = page();
            if (active && !ready(active.block, active.target.item)) stop();
            if (popup && (!item || !item.article.contains(popup.block) || !ready(popup.block, item))) closeMenu();
            if (item && item.speechPreview !== item.preview) {
                item.speechPreview = item.preview;
                if (!item.preview && !item.speechAttached) {
                    attach(item.article, item);
                    item.speechAttached = true;
                }
                for (const block of item.article.querySelectorAll("[data-speak]"))
                    block.tabIndex = item.preview ? -1 : 0;
            }
        },
        receive(data) {
            if (data.type === "audio") {
                element("audio-error").textContent = data.error || "";
                if (!data.error) {
                    this.configure(data.audio);
                    if (panel?.open) renderSettings();
                }
                return;
            }
            if (data.type === "audioChoices") {
                if (popup?.id === data.request) {
                    sources(data.data.sources || []);
                    placeMenu();
                }
                return;
            }
            const job = active;
            if (!job || job.id !== data.request || !ready(job.block,job.target.item)) return;
            job.native = false;
            const failed = error => {
                if (active !== job) return;
                if (job.fallback) {
                    job.fallback = false;
                    return speak(job);
                }
                fail(job, error);
            };
            if (data.data.error) return failed(data.data.error);
            const uri = data.data.uri;
            if (!uri?.startsWith("data:audio/")) return failed("Audio unavailable.");
            const player = job.player = new Audio(uri);
            player.volume = job.volume;
            player.muted = Boolean(job.report);
            player.onended = () => finish(job, {source:data.data.source,duration:player.duration,ended:player.ended});
            player.onerror = () => failed("Cannot play this recording.");
            player.play().catch(() => { if (!job.utterance && !job.native) failed("Cannot play this recording."); });
        }
    };
}
