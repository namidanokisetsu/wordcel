"use strict";

// The marked word is the lookup key.
const subtitles = {
    en:"When does the last train *depart*?",
    tr:"Rüzgâr bir *yaprak* savurdu.",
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
        frame.classList.add("from-hover");
        frame.append(pages, actions);
        shadow.append(sheet,style,frame);
        frame.onclick = event => {
            const kanji = event.target.closest("button.kanji");
            if (kanji) return showKanji(kanji.closest("h2"), kanji.textContent, page, kanji);
            if (!pinned && !event.target.closest("summary,button") && getSelection().isCollapsed) mode(true);
        };
    }
    function mode(value) {
        if (!value && page) closeKanji(page);
        pinned = value;
        element("hover-mode").setAttribute("aria-pressed", String(!pinned));
        element("pin-mode").setAttribute("aria-pressed", String(pinned));
        update();
    }
    element("hover-mode").onclick = () => mode(false);
    element("pin-mode").onclick = () => mode(true);

    function update() {
        if (panel.hidden || !profiles?.[activeProfile]) return;
        const profile = profiles[activeProfile], prefs = profile.display || {};
        const css = (profile.styles || []).join("\n");
        if (style.textContent !== css) style.textContent = css;
        const source = profile.language || activeProfile;
        const next = JSON.stringify([activeProfile, source]);
        if (key !== next) {
            key = next;
            const localized = ({nb:"no",nn:"no",arz:"ar",afb:"ar"})[source] || source;
            const lang = Object.hasOwn(subtitles, localized) ? localized : "en";
            const [before, word, after] = subtitles[lang].split("*");
            example = {source:lang, text:word, context:before + word + after};
            page = null;
            host.hidden = true;
            const id = ++request;
            if (window.wordcelSettings && localized === lang) send("sample", {id,profile:activeProfile,word});
            else receive({id,owner:activeProfile});
            return;
        }
        if (!page) return;
        page.preview = !pinned;
        page.data.display = prefs;
        applyDisplay(page.article, page);
        displayMode(frame, page);
        syncFooter(actions, page);
        if (page.sentence) page.sentence.hidden = !pinned;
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
        update();
    }
    return {
        page:() => panel.hidden ? null : page, receive, update, mode,
        invalidate() { key = null; update(); },
        present(visible) {
            panel.hidden = !visible;
            if (!visible) return;
            if (!frame) setup();
            update();
        }
    };
}
