"use strict";

// The marked word is the lookup key. Keep the subtitle visible even without a pack.
const subtitles = {
    en:"When does the last train *depart*?",
    tr:"Son tren saat kaçta *kalkıyor*?",
    ja:"終電は何時に*出発*しますか？",
    zh:"末班车几点*出发*？", cmn:"末班车几点*出发*？", yue:"尾班車幾點*出發*？",
    ko:"막차는 몇 시에 *출발*하나요?",
    ru:"Во сколько *отправляется* последний поезд?",
    uk:"О котрій годині *відправляється* останній поїзд?",
    de:"Wann fährt der letzte *Zug*?",
    fr:"À quelle heure *part* le dernier train ?",
    es:"¿A qué hora *sale* el último tren?",
    it:"A che ora *parte* l’ultimo treno?",
    pt:"A que horas *parte* o último trem?",
    nl:"Hoe laat *vertrekt* de laatste trein?",
    pl:"O której *odjeżdża* ostatni pociąg?",
    cs:"V kolik *odjíždí* poslední vlak?",
    sk:"Kedy *odchádza* posledný vlak?",
    sv:"När *går* sista tåget?", da:"Hvornår *kører* det sidste tog?",
    no:"Når *går* det siste toget?", fi:"Milloin viimeinen juna *lähtee*?",
    el:"Τι ώρα *φεύγει* το τελευταίο τρένο;",
    hu:"Mikor *indul* az utolsó vonat?",
    ro:"La ce oră *pleacă* ultimul tren?",
    bg:"В колко часа *тръгва* последният влак?",
    he:"מתי הרכבת האחרונה *יוצאת*?",
    ar:"متى *يغادر* آخر قطار؟", fa:"آخرین قطار چه ساعتی *حرکت* می‌کند؟",
    hi:"आखिरी *ट्रेन* कब निकलती है?", bn:"শেষ *ট্রেন* কখন ছাড়ে?",
    vi:"Chuyến tàu cuối cùng *khởi hành* lúc mấy giờ?",
    id:"Jam berapa kereta terakhir *berangkat*?",
    ms:"Pukul berapa kereta api terakhir *bertolak*?",
    th:"รถไฟขบวนสุดท้าย*ออก*กี่โมง",
    ca:"A quina hora *surt* l’últim tren?",
    az:"Son qatar saat neçədə *yola düşür*?",
    be:"А якой гадзіне *адпраўляецца* апошні цягнік?",
    sr:"Када *полази* последњи воз?", hr:"Kada *polazi* posljednji vlak?",
    sl:"Kdaj *odpelje* zadnji vlak?", mk:"Кога *тргнува* последниот воз?",
    et:"Millal *väljub* viimane rong?", lv:"Cikos *atiet* pēdējais vilciens?",
    lt:"Kada *išvyksta* paskutinis traukinys?",
    is:"Hvenær *fer* síðasta lestin?", ga:"Cathain a *imíonn* an traein dheireanach?",
    eo:"Kiam *foriras* la lasta trajno?", sw:"Treni ya mwisho *inaondoka* saa ngapi?",
    tl:"Anong oras *aalis* ang huling tren?",
    ur:"آخری ٹرین کب *روانہ* ہوگی؟", ka:"ბოლო მატარებელი როდის *გადის*?",
    hy:"Ե՞րբ է *մեկնում* վերջին գնացքը։"
};

function settingsPreview(element, send) {
    const panel = element("preview-panel"), host = element("sample");
    let page, frame, style, pages, actions, example, request = 0, key, pinned = false;
    function setup() {
        const shadow = host.attachShadow({mode:"open"});
        const sheet = document.createElement("link");
        sheet.rel = "stylesheet";
        sheet.href = document.querySelector('link[rel="stylesheet"]').href;
        style = document.createElement("style");
        frame = document.createElement("div");
        frame.className = "sample-body";
        pages = document.createElement("main");
        pages.id = "pages";
        actions = element("actions").cloneNode(true);
        actions.querySelector("#more").remove();
        actions.querySelector("#dismiss").onclick = () => mode(false);
        actions.querySelector("#sentence-audio").append(element("audio-mark").content.cloneNode(true));
        actions.querySelector("#sentence-audio").disabled = true;
        frame.append(pages, actions);
        shadow.append(sheet,style,frame);
        frame.onclick = event => {
            const kanji = event.target.closest("button.kanji");
            if (kanji) return showKanji(kanji.closest("h2"), kanji.textContent, page);
            if (!pinned && !event.target.closest("summary,button") && getSelection().isCollapsed) mode(true);
        };
        drawStation(element("town"));
    }
    function mode(value) {
        if (!value && page) closeKanji(page);
        pinned = value;
        element("tools").classList.toggle("show-pinned", pinned);
        element("hover-mode").setAttribute("aria-pressed", String(!pinned));
        element("pin-mode").setAttribute("aria-pressed", String(pinned));
        element("display-options").querySelector("summary").textContent = pinned ? "Pinned content" : "Hover content";
        update();
    }
    element("hover-mode").onclick = () => mode(false);
    element("pin-mode").onclick = () => mode(true);

    function update() {
        if (panel.hidden || !profiles?.[activeProfile]) return;
        const profile = profiles[activeProfile], prefs = profile.display || {};
        const source = profile.language || activeProfile;
        const next = JSON.stringify([activeProfile, source, !!prefs.headwordFurigana]);
        if (key !== next) {
            key = next;
            const localized = ({nb:"no",nn:"no",arz:"ar",afb:"ar"})[source] || source;
            const lang = Object.hasOwn(subtitles, localized) ? localized : "en";
            const [before, word, after] = subtitles[lang].split("*");
            example = {source:lang, text:word, context:before + word + after};
            const mark = document.createElement("mark");
            mark.textContent = word;
            element("caption").lang = lang;
            element("caption").replaceChildren(before, mark, after);
            page = null;
            host.hidden = true;
            const id = ++request;
            if (window.wordcelSettings && localized === lang) send("sample", {id,profile:activeProfile,word});
            else receive({id,owner:activeProfile});
            return;
        }
        if (!page) return;
        const old = page.data.display;
        page.preview = !pinned;
        page.data.display = prefs;
        applyDisplay(page.article, page.article, page, old);
        displayMode(frame, page);
        actions.querySelector("#dismiss").hidden = prefs.closeButton === false;
        actions.querySelector("#sentence-audio").hidden = !prefs.sentenceAudioButton;
        actions.querySelector("#translate").hidden = prefs.translateButton === false;
        actions.querySelector("#copy").hidden = !prefs.copyButton;
        if (page.sentence) page.sentence.hidden = !pinned || !prefs.pinnedSentence;
    }
    function receive(data) {
        if (data.id !== request || data.owner !== activeProfile || !example) return;
        const prefs = profiles[activeProfile].display || {};
        if (!data.full) {
            const train = ["de","hi","bn"].includes(example.source);
            const gloss = train ? "A train." : "To leave.";
            const second = train ? "A series of connected railway cars." : "To set out on a journey.";
            data.entries = [];
            data.full = '<section class="word-group" data-group><header class="headword" data-slot="headword"><h2>' +
                example.text + '</h2></header><div data-slot="dictionaries"><section class="dictionary" data-dictionary="Sample">' +
                '<details open><summary class="source">Sample</summary><div class="entry-senses"><div class="part-of-speech">' +
                (train ? "Noun" : "Verb") + '</div>' +
                '<div><ol><li><div>' + gloss + '<details class="examples-section example"><summary>1 example</summary><div><i>' +
                example.context + '</i></div></details></div></li><li><div>' + second + '</div></li></ol></div></div></details></section></div></section>';
        }
        const article = document.createElement("article");
        article.tabIndex = 0;
        article.lang = example.source;
        page = {article, profile:activeProfile, data:{...data,...example,display:prefs}, fromHover:true, preview:!pinned, sample:style};
        display(article, data.full, page);
        pages.replaceChildren(article);
        host.hidden = false;
        editor.render(page);
        if (element("editor").open) editor.preview();
        update();
    }
    return {
        page:() => panel.hidden ? null : page, receive, update, mode,
        invalidate() { key = null; update(); },
        present(visible) {
            panel.hidden = !visible;
            if (!visible) return;
            if (page?.layout === "draft" && element("tools").dataset.page !== "layout") editor.render(page);
            if (!frame) setup();
            update();
        }
    };
}

function drawStation(group) {
    let seed = 47;
    const random = () => (seed = seed * 16807 % 2147483647) / 2147483647;
    const pick = max => Math.floor(random() * max);
    const paths = [];
    function rect(x, y, w, h, color) {
        paths.push(`<path fill="${color}" d="M${x} ${y}h${w}v${h}h-${w}Z"/>`);
    }
    for (let i = 0; i < 54; i++) rect(pick(430), pick(143), i % 4 ? 1 : 2, 1, "#c7c7df");
    for (let i = 0; i < 22; i++) rect(pick(430), 135 + pick(60), pick(83), 1 + pick(3), "#ab8396");
    for (const [layer, color] of ["#5e526e","#36334f","#1a2036"].entries()) {
        for (let x = -7; x < 430;) {
            const y = 186 + pick(76) + layer * 28, width = 14 + pick(34);
            rect(x, y, width, 320-y, color);
            rect(x+5, y-6, 9, 7, color);
            if (random() > .6) {
                rect(x+10, y-23, 1, 18, color);
                rect(x+10, y-24, 2, 2, "#fe735e");
            }
            for (let col = x+4; col < x+width-4; col += 7)
                for (let row = y+5; row < 310; row += 9)
                    if (random() > .64) rect(col, row, 4, 4, random() > .5 ? "#ffc18a" : "#979ac1");
            x += width + 2;
        }
    }
    group.innerHTML = paths.join("");
}
