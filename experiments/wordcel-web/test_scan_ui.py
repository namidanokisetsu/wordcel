"""Exercise popup controls in an isolated browser profile without sending system input."""
from pathlib import Path
import shutil
import subprocess
import tempfile
import unittest


EDGE = Path(r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe")
UI = Path(__file__).parent / "ui"


@unittest.skipUnless(EDGE.exists(), "Windows Edge")
class ScanControls(unittest.TestCase):
    def test_scan_controls(self):
        with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as directory:
            root = Path(directory)
            shutil.copytree(UI, root / "ui")
            page = root / "ui/index.html"
            html = page.read_text(encoding="utf-8").replace('src="/', 'src="').replace('href="/', 'href="')
            script = """
<script>
const sent = [];
window.ipc = {postMessage: value => sent.push(JSON.parse(value))};
window.onload = () => {
    const check = (condition, name) => {if (!condition) throw Error(name)};
    const change = field => field.dispatchEvent(new Event("change",{bubbles:true}));
    try {
        receive({version:1,type:"init",tray:true,scan:true,login:false,catalogLanguages:["ru","tr","ja","ady","en","es"],shortcutPreset:{anki:"Shift+KeyA",back:"Alt+ArrowLeft",next:"Control+PageDown"},scrollKeys:true,language:"ja",languages:["ja","en"],
            profiles:{ja:{language:"ja",target:"en",recommendations:[{id:"jmdict",title:"JMdict"}]},en:{language:"en",target:"ja"}}});
        translations.configure({enabled:true,profile:"compact",provider:"server"});
        translations.models({},true);
        element("translation-options").click();
        element("translation-enabled").click();
        check(sent.at(-1).action === "translationsettings" && sent.at(-1).owner === "ja" && !sent.at(-1).settings.enabled, "save translation");
        receive({version:1,type:"translationModels",progress:40});
        check(element("model-pick").disabled && element("model-progress").value === 40, "model progress");
        element("model-stop").click();
        check(sent.at(-1).action === "canceljob","model cancellation");
        receive({version:1,type:"translationModels",items:{}});
        element("model-pick").click();
        receive({version:1,type:"translationModels",items:{"gguf:test":"Test"},selected:"gguf:test"});
        check(!element("model-pick").disabled && element("model-progress").hidden &&
            element("translation-profile").selectedOptions[0].text === "Test","model installed");
        element("model-download").click();
        check(sent.at(-1).action === "modeldownload" && sent.at(-1).profile === "gguf:test", "model runtime");
        element("translation-profile").value = "compact";
        change(element("translation-profile"));
        element("model-remove").click();
        check(sent.at(-1).settings.profile === "compact","confirm before removal");
        element("model-remove").click();
        check(sent.at(-1).action === "modelremove" && sent.at(-1).profile === "gguf:test","model removal");
        receive({version:1,type:"translationModels",items:{}});
        check(element("model-files").hidden && element("translation-profile").value === "compact","removed model");
        element("translation-cancel").click();
        translations.configure(null);
        visits.preferences({enabled:true,manual:true,pinned:true,hover:false,delay:0.5,retention:0});
        cards.configure({hasKey:true,endpoint:"http://127.0.0.1:8765/",fields:{},tags:[],enabled:true,deck:"Japanese",model:"Basic"});
        element("anki-options").click();
        const key = element("anki-key");
        check(!key.value && key.placeholder === "Saved" && key.type === "password", "hidden API key");
        const refresh = element("anki-refresh");
        refresh.click();
        const reply = catalog => receive({version:1,type:"ankiBrowse",request:sent.at(-1).request,catalog});
        check(sent.at(-1).action === "ankibrowse" && !("key" in sent.at(-1)), "refresh");
        reply({decks:["Default","Japanese"],models:["Basic","Custom"]});
        check(element("anki-deck").value === "Japanese" && sent.at(-1).model === "Basic", "preserve deck");
        reply({model:"Basic",fields:["Front","Back","Word Reading","Unknown"],suggestions:["reading","glossary","reading",""]});
        const fields = element("anki-fields").querySelectorAll("select");
        check(fields[0].value === "expression" && fields[2].value === "reading" && !fields[3].value, "field suggestions");
        check(element("anki-fields").querySelector("input").list.options.length === 4, "field list");
        refresh.click();
        key.dispatchEvent(new Event("input"));
        reply({decks:["Stale"],models:["Basic"]});
        check(!element("anki-decks").options.length && !refresh.disabled, "ignore stale catalog");
        const scope = element("anki-scope");
        scope.value = "decks";
        scope.dispatchEvent(new Event("change"));
        check(!element("anki-extra").hidden, "additional decks");
        element("anki-other").value = "A\\nB::Sub\\n A ";
        element("anki-all-models").click();
        check(sent.at(-1).action === "ankisettings" && sent.at(-1).owner === "ja", "save Anki");
        check(sent.at(-1).settings.fields.Unknown === "", "remember skipped fields");
        const duplicates = sent.at(-1).settings.duplicates;
        check(duplicates.all_models && duplicates.scope === "decks" && duplicates.decks.join() === "A,B::Sub", "duplicates");
        check(!("key" in sent.at(-1).settings), "preserve API key");
        element("anki-clear-key").click();
        check(sent.at(-1).settings.key === "", "clear API key");
        key.value = "fixture";
        change(key);
        check(sent.at(-1).settings.key === "fixture", "replace API key");
        element("anki-close").click();
        check(!sectionVisible({},"shownGrammar","wty-tr-en","id") && sectionVisible({},"hiddenExamples","wty-tr-en","id"), "Wiktionary defaults");
        check(sectionVisible({shownGrammar:["id"]},"shownGrammar","wty-tr-en","id"), "Saved grammar choice");
        check(element("more").hidden, "settings in tray");
        window.openPanel("more");
        check(tools.open && tools.dataset.page === "popup" && element("profile-editor").open, "open popup settings");
        check(element("caption").querySelector("mark").textContent === "出発", "Japanese preview");
        check(popupPreview.page().preview && !current, "preview independent of lookup");
        element("pin-mode").click();
        check(!popupPreview.page().preview && element("examplesPerMeaning").offsetWidth &&
            !element("previewDefinitions").offsetWidth, "pinned controls");
        element("hover-mode").click();
        tools.querySelector('[data-page="ocr"]').click();
        check(element("lookup-freeze").offsetWidth && !element("search-all").offsetWidth, "separate OCR controls");
        check(!element("lookup-freeze").checked, "live scan by default");
        element("lookup-freeze").click();
        check(sent.at(-1).operation === "lookup" && sent.at(-1).lookup.refresh === false, "save freeze immediately");
        element("reset-lookup").click();
        check(sent.at(-1).lookup.refresh, "reset to live scan");
        tools.querySelector('[data-page="startup"]').click();
        element("login").click();
        check(sent.at(-1).action === "login" && sent.at(-1).enabled, "start at login");
        element("preload").click();
        check(sent.at(-1).action === "startup" && !sent.at(-1).preload, "preload preference");
        element("new-profile").click();
        check(createProfile.open && submitProfile.disabled && sourceSelect.length === 7, "new profile language choices");
        sourceSelect.value = "ady";
        sourceSelect.onchange();
        check(createName.placeholder === "West Circassian" && createTarget.value === "en", "language defaults");
        submitProfile.click();
        check(sent.at(-1).operation === "new" && sent.at(-1).source === "ady" && !sent.at(-1).lookup.all, "independent profile");
        receive({version:1,type:"profile",operation:"new",error:"Could not save."});
        check(createProfile.open && !submitProfile.disabled, "retry new profile");
        element("cancel-create").click();
        element("manage-profile").click();
        check(tools.dataset.page === "switching", "profile manager");
        const meanings = document.createElement("section");
        meanings.className = "dictionary";
        meanings.innerHTML = "<details open><summary>Test</summary><ol><li><details><summary>Usage</summary>More</details></li><li>one<ul><li>nested</li></ul></li><li>two</li></ol><div class='related'><ul><li>other</li></ul></div></details>";
        previewMeanings(meanings, 1);
        check(meanings.querySelectorAll(".extra-meaning").length === 1 && meanings.querySelector(".extra-meaning").textContent === "two", "meaning limit");
        meanings.innerHTML = '<details open><summary>Test</summary><div class="entry-senses">Verb<div><ol><li>one</li><li>two</li></ol></div></div><div class="entry-senses">Noun<div><ol><li>three</li></ol></div></div></details>';
        previewMeanings(meanings, 2);
        check(meanings.querySelector(".entry-senses:last-child").classList.contains("extra-meaning"), "hide heading when all nested senses are cut");
        const sample = document.createElement("article");
        sample.lang = "en";
        sample.innerHTML = '<div class="entry-senses"><div class="part-of-speech">noun</div><div dir="auto"><span class="grammar-label">[uncountable]</span><ol><li>Food and lodging.</li></ol></div></div>';
        groupEntryLabels(sample);
        document.body.append(sample);
        const part = sample.querySelector(".part-of-speech"), grammar = sample.querySelector(".grammar-label");
        const single = sample.querySelector("li");
        check(part.offsetTop === grammar.offsetTop && part.offsetLeft < grammar.offsetLeft, "inline entry labels");
        check(getComputedStyle(single).listStyleType === "none", "unnumbered single sense");
        single.after(single.cloneNode(true));
        check(getComputedStyle(single).listStyleType === "decimal", "number multiple senses");
        sample.classList.add("hidePartsOfSpeech");
        check(!part.offsetWidth && grammar.offsetWidth, "independent grammar visibility");
        sample.innerHTML = '<div class="entry-senses"><ol><li><div><div class="sense-tags"><span class="grammar-label">[count]</span></div><span>House</span></div><ul><li>Home</li></ul></li><li>Other</li></ol></div>';
        groupEntryLabels(sample);
        const label = sample.querySelector(".grammar-label"), gloss = label.parentElement.previousElementSibling;
        check(gloss.textContent === "House" && gloss.offsetLeft < label.offsetLeft &&
            gloss.offsetTop + gloss.offsetHeight > label.offsetTop, "sense labels follow the definition inline");
        check(sample.querySelector("ul li").offsetLeft > sample.querySelector("ol li").offsetLeft, "nested sense indentation");
        document.body.classList.add("preview");
        check(!sample.querySelector("ul").offsetHeight && sample.querySelector("ol > li:last-child").offsetHeight,
            "hover shows only top-level meanings");
        document.body.classList.remove("preview");
        check(sample.querySelector("ul li").offsetHeight, "pin restores nested meanings");
        sample.innerHTML = '<div class="entry-senses"><div><ol><li><div><div class="sense-tags"><span class="grammar-label">[intransitive]</span></div>To leave.<details><summary>3 examples</summary></details></div></li><li><div>To go.</div></li></ol></div></div>';
        groupEntryLabels(sample);
        const tags = sample.querySelector(".sense-tags");
        check(tags.previousSibling.textContent === "To leave." && tags.nextElementSibling.matches("details"),
            "labels precede examples");
        const examples = tags.nextElementSibling;
        examples.className = "example examples-section";
        examples.insertAdjacentHTML("beforeend", "<div>They depart at dawn.</div><div>We depart tonight.</div>");
        const limited = {examplesPerMeaning:1}, allExamples = {examplesPerMeaning:0};
        applyDisplay(sample, sample, {data:{display:limited}});
        check(examples.open && !examples.firstChild.offsetHeight && examples.children[1].offsetHeight &&
            !examples.lastChild.offsetHeight, "one inline example without heading or arrow");
        const line = examples.children[1], definition = examples.parentElement;
        check(line.offsetLeft === definition.offsetLeft && line.offsetLeft > definition.parentElement.offsetLeft &&
            parseFloat(getComputedStyle(line).borderInlineStartWidth) >= 2, "example rule aligns with definition");
        applyDisplay(sample, sample, {data:{display:allExamples}}, limited);
        check(examples.lastChild.offsetHeight && !examples.firstChild.offsetHeight, "show all inline examples");
        applyDisplay(sample, sample, {data:{display:{}}}, allExamples);
        check(!examples.open && examples.firstChild.offsetHeight, "restore collapsed examples");
        examples.firstChild.click();
        applyDisplay(sample, sample, {data:{display:{dictionaryLabels:false}}}, {});
        check(examples.open, "manual expansion survives unrelated preferences");
        sample.lang = "tr";
        display(sample, '<section class="dictionary" data-dictionary="turkdict"><div class="entry-senses">' +
            '<div class="sense">18. Bir durumdan başka bir duruma geçmek' +
            '<details class="example"><summary>Example</summary><div>Dörtnala kalkmak.</div></details>' +
            '<details class="example"><summary>Example</summary><div>Tırısa kalkmak.</div></details></div>' +
            '<div class="sense">19. Başka yere gitmek' +
            '<details class="example"><summary>Example</summary><div>Köye kalktılar.</div></details></div></div></section>',
            {sample:true, data:{source:"tr"}});
        const enhanced = document.createElement("article");
        pages.append(enhanced);
        const rows = ["adjective","adjective","noun","adjective","adjective","adjective"].map(part =>
            '<div class="entry-senses"><div class="part-of-speech">' + part + '</div><div class="sense">' +
            '<span class="grammar-label">[figurative · dated]</span><div class="sense"><div class="reading-heading"><span class="gloss">there is</span></div><div lang="tr">Meaning</div>' +
            '<div class="example example-card" style="border-color:#429e93"><span class="example-keyword">Bir</span><div class="example-translation">One</div></div>' +
            '<div class="example example-card">Two</div></div></div></div>').join("");
        display(enhanced, '<section class="dictionary" data-dictionary="turkdict Enhanced - Bilingual - All labels (EN)">' +
            '<div class="entry-senses"><div class="sense"><div class="overview">Overview</div></div></div>' + rows + '</section>',
            {data:{source:"tr",display:{examplesPerMeaning:1}}});
        check([...enhanced.querySelectorAll(".part-of-speech")].map(t=>t.textContent).join() === "adjective,noun,adjective", "adjacent POS");
        check([...enhanced.querySelectorAll(".sense-number")].map(t=>t.textContent).join() === "1.,2.,3.,4.,5.,6.", "overview and numbering");
        const taggedDefinition = enhanced.querySelector('div[lang="tr"]');
        check(taggedDefinition.textContent === "figurative dated Meaning" && taggedDefinition.children.length === 2, "inline sense badges");
        const meaningRange = document.createRange();
        meaningRange.selectNodeContents(taggedDefinition.lastChild);
        const firstLine = meaningRange.getBoundingClientRect();
        const badge = taggedDefinition.firstElementChild.getBoundingClientRect();
        check(badge.bottom > firstLine.top && badge.top < firstLine.bottom, "tag shares the definition line");
        check(enhanced.querySelectorAll(".usage").length === 12 && enhanced.querySelectorAll(".example-card[hidden]").length === 6, "usage and example limit");
        check(getComputedStyle(enhanced.querySelector(".gloss")).fontWeight >= 600, "gloss emphasis");
        const card = enhanced.querySelector(".example-card");
        for (const accent of ["rgb(130, 170, 255)", "rgb(255, 146, 208)"]) {
            enhanced.style.setProperty("--headword", accent);
            check(getComputedStyle(card).borderInlineStartColor === accent &&
                getComputedStyle(card.querySelector(".example-keyword")).color === accent, "live example accent");
        }
        enhanced.remove();
        const turkdictBlocks = sample.querySelectorAll("details.example"), turkdictExamples = turkdictBlocks[0];
        check(turkdictBlocks.length === 2 && turkdictExamples.firstElementChild.textContent === "Examples" &&
            turkdictExamples.children.length === 3 && !turkdictExamples.open && !turkdictBlocks[1].open,
            "one TurkDict disclosure per meaning");
        turkdictExamples.firstElementChild.click();
        check(turkdictExamples.lastElementChild.offsetHeight &&
            parseFloat(getComputedStyle(turkdictExamples.lastElementChild).borderInlineStartWidth) >= 2 &&
            !turkdictBlocks[1].open, "expanded TurkDict examples have lines");
        applyDisplay(sample, sample, {data:{display:limited}});
        check(turkdictExamples.open && !turkdictExamples.firstElementChild.offsetHeight &&
            turkdictExamples.children[1].offsetHeight && !turkdictExamples.lastElementChild.offsetHeight &&
            parseFloat(getComputedStyle(turkdictExamples.children[1]).borderInlineStartWidth) >= 2,
            "TurkDict examples use the inline rule and limit");
        sample.innerHTML = '<section data-group><header class="headword"><h2>went</h2></header></section><section data-group>GO</section><section data-group>go</section>';
        linkEnglishForm(sample,{article:sample,data:{source:"en",entries:[{route:"exact"},...["GO","go","wend"].map(term=>({term,reading:"",route:"form",inflection:["past simple"]}))],recordings:[["went",""],["GO",""],["go",""]]}});
        check(sample.querySelector(".form-link").textContent === "→ go","link the lower-case verb");
        sample.remove();
        const homonyms = document.createElement("section");
        homonyms.className = "dictionary";
        homonyms.innerHTML = '<details open><div class="entry-senses"><div class="sense"><div class="explanation"><div><div><div style="font-weight:bold">hal</div><div>1. <i>eskimiş</i> Çözme</div><div>2. çözüm</div></div><div><div style="font-weight:bold">hal</div><div>Pazar</div></div></div></div></div></div></details>';
        groupHomonyms(homonyms, "hâl");
        check(!homonyms.querySelector("ol"), "preserve distinct spelling");
        groupHomonyms(homonyms, "hal");
        previewMeanings(homonyms, 2);
        check(homonyms.querySelectorAll("li").length === 3 && homonyms.querySelector("i").textContent === "eskimiş"
            && homonyms.querySelector(".extra-meaning").textContent === "Pazar" && !homonyms.textContent.includes("hal"), "group repeated homonyms");
        const filter = element("settings-filter");
        filter.value = "font";
        filter.oninput();
        const popup = tools.querySelector('button[data-page="popup"]');
        check(!popup.classList.contains("filtered") && element("profile").classList.contains("filtered"), "search settings");
        popup.click();
        check(tools.dataset.page === "popup" && element("display-options").open, "popup settings");
        check(element("language").offsetWidth && element("manage-profile").offsetWidth, "profile switcher stays visible");
        const previewArticle = popupPreview.page().article;
        receive({version:1,type:"sample",owner:"ja",id:999,full:"stale"});
        check(popupPreview.page().article === previewArticle, "ignore stale preview");
        check(!element("previewInflections").checked && !element("pinnedInflections").checked, "chains off by default");
        element("theme").value = "Dracula";
        change(element("theme"));
        const update = sent.at(-1);
        check(update.operation === "popup" && update.display.appearance.theme === "Dracula","save selected theme");
        receive({version:1,type:"profileSettings",operation:"popup",language:"ja",profiles:{...profiles,ja:{...profiles.ja,display:update.display}}});
        check(getComputedStyle(document.body).backgroundColor === "rgb(16, 13, 23)" && profileEditor.open, "apply saved theme in place");
        check(popupPreview.page().article === previewArticle, "theme preserves preview");
        element("theme").value = "Custom";
        change(element("theme"));
        const color = element("custom-colors").querySelector("input");
        color.value = "#123456";
        change(color);
        check(sent.at(-1).display.appearance.custom[0] === "#123456", "save custom color");
        tools.querySelector('[data-page="dictionaries"]').click();
        check(recommended.querySelector("button").value === "jmdict","profile catalog");
        recommended.querySelector("button").click();
        check(sent.at(-1).action === "downloaddictionary" && sent.at(-1).id === "jmdict","catalog download");
        receive({version:1,type:"download",busy:true,bytes:2500000});
        check(element("import").disabled && element("pack-error").textContent.includes("2 MB"),"dictionary transfer");
        receive({version:1,type:"download",packs:[
            {id:"wty-en-ja",title:"wty-en-ja",language:"en",enabled:true},
            {id:"jmdict",title:"JMdict",language:"ja",enabled:true},
            {id:"wty-ja-en",title:"wty-ja-en",language:"ja",enabled:false}
        ],languages:["ja","en"]});
        check(packList.children.length === 2 && !packList.textContent.includes("wty-en-ja"),"source dictionaries only");
        check(element("storage-list").children.length === 2 && !element("storage-list").textContent.includes("wty-en-ja"),"active profile storage");
        editSections({});
        check(element("section-list").rows.length === 1 && element("section-list").textContent.includes("wty-ja-en"),"profile sections");
        check(element("recommended").hidden && !element("import").disabled,"installed recommendation");
        packList.children[1].children[1].click();
        check(sent.at(-1).order.join() === "wty-ja-en,jmdict" && sent.at(-1).disabled.join() === "wty-ja-en","save visible dictionaries");
        packList.querySelector("input").click();
        check(sent.at(-1).disabled.length === 0, "save enabled dictionary");
        tools.querySelector('[data-page="storage"]').click();
        receive({version:1,type:"bundle",busy:true,export:true});
        check(element("bundle-import").disabled && !element("bundle-stop").hidden,"bundle progress");
        element("bundle-stop").click();
        check(sent.at(-1).action === "canceljob","stop bundle");
        receive({version:1,type:"bundle",packs:[{id:"fixture",title:"Words",language:"ja",bytes:1250000}],languages:["ja","en"]});
        check(element("storage-list").textContent.includes("Words") && element("bundle-stop").hidden,"storage refresh");
        element("check-updates").click();
        check(sent.at(-1).action === "dictionaryupdates","check dictionary updates");
        receive({version:1,type:"updates",rows:{fixture:{revision:"release-b",status:"Update available"}}});
        element("update-all").click();
        check(sent.at(-1).owner === activeProfile && sent.at(-1).requested.fixture === "release-b","keep publisher revision");
        element("tools-close").click();
        check(!tools.open && !element("profile-editor").open && !sent.at(-1).open, "restore Search");
        element("profile").click();
        check(element("theme").value === "Dracula", "reload confirmed theme");
        element("reset-profile").click();
        element("reset-scope").value = "anki";
        element("reset-scope").dispatchEvent(new Event("change"));
        check(element("reset-profile").textContent === "Reset", "reset confirmation scope");
        element("reset-profile").click();
        element("reset-profile").click();
        check(sent.at(-1).operation === "reset-anki", "reset Anki page");
        element("theme").value = "Tokyo Night";
        element("font").value = "Noto Sans JP";
        element("bodySize").value = "17";
        element("scale").value = "150";
        element("profile-name").value = "Game";
        element("selection-lookup").click();
        element("duplicate-profile").click();
        check(sent.at(-1).lookup.selection && sent.at(-1).operation === "duplicate" && sent.at(-1).target === "en", "duplicate");
        const style = sent.at(-1).display.appearance;
        appearance.apply(style);
        const css = document.documentElement.style;
        check(css.getPropertyValue("--background") === "#0B0E18" && css.getPropertyValue("--font") === "Japanese", "profile theme");
        check(css.getPropertyValue("--body-size") === "26px" && css.getPropertyValue("--heading-size") === "30px", "profile zoom");
        appearance.apply({bodySize:15,scale:150});
        check(css.getPropertyValue("--body-size") === "22px" && !css.getPropertyValue("--font"), "restore defaults");
        receive({version:1,type:"profile",language:"game",shortcuts:{},translation:{enabled:true},audio:{file:"android.db",playback:{speech:"auto",volume:80,autoplay:"pin"},names:["B","A"],enabled:["B"]},languages:["game","ja"],packs:[],
            profiles:{game:{language:"ja",name:"Game",target:"en"},ja:{language:"ja"}}});
        element("audio-options").click();
        element("audio-volume").value = "35";
        change(element("audio-volume"));
        check(sent.at(-1).owner === "game" && sent.at(-1).playback.volume === 35, "save audio volume");
        element("audio-list").lastChild.querySelector("input").click();
        element("audio-list").lastChild.querySelector("button").click();
        check(sent.at(-1).enabled.join() === "A,B", "save audio source order");
        element("audio-close").click();
        editor.init({game:{selected:"",presets:{Reading:defaultLayout}}});
        element("layouts").click();
        element("css-code").value = "@media (min-width: 1px) { h2 { color: red } }";
        change(element("css-code"));
        check(sent.at(-1).name === "Custom" && sent.at(-1).layout.css.includes("red"), "customize default layout");
        element("preset").value = "Reading";
        change(element("preset"));
        check(sent.at(-1).action === "preset" && sent.at(-1).name === "Reading", "select layout");
        element("labels-rule").value = "hide";
        change(element("labels-rule"));
        check(sent.at(-1).layout.hide_labels, "save layout labels");
        element("cancel-layout").click();
        element("keys").click();
        element("shortcut-options").open = true;
        element("shortcut-preset").click();
        element("shortcut-list").querySelector("button").click();
        keyEditor.dispatchEvent(new KeyboardEvent("keydown",{code:"KeyS",ctrlKey:true,bubbles:true}));
        element("shortcut-list").querySelector("label:last-child button:last-child").click();
        const bindings = sent.at(-1).bindings;
        check(bindings.search === "Control+KeyS" && bindings.previous === "" && bindings.next === "Control+PageDown", "shortcuts");
        receive({version:1,type:"shortcuts",shortcuts:bindings});
        element("hold-key").click();
        for (const key of ["Control","Shift"])
            keyEditor.dispatchEvent(new KeyboardEvent("keydown",{key, code:key + "Left",bubbles:true}));
        keyEditor.dispatchEvent(new KeyboardEvent("keyup",{key:"Shift",bubbles:true}));
        element("add-hold").click();
        keyEditor.dispatchEvent(new MouseEvent("mousedown",{button:1,bubbles:true}));
        check(draftKeys.hold === "Control+Shift,Middle", "alternative binding");
        element("game-keys").click();
        element("tray-scan").click();
        element("freeze-scan").click();
        element("scroll-keys").click();
        element("reserve-keys").click();
        element("hold-key").click();
        keyEditor.dispatchEvent(new KeyboardEvent("keydown",{code:"F7",bubbles:true}));
        const saved = sent.at(-1);
        check(saved.language === "game" && saved.keys.hold === "F7" && saved.keys.pin === "F9"
            && saved.keys.dismiss === "F10" && saved.keys.scroll && saved.keys.reserve && saved.keys.manual_only && saved.keys.refresh === false, "keys");
        receive({version:1,type:"keys",profile:"game",keys:saved.keys});
        check(keyEditor.open, "keep shortcut controls open");
        element("cancel-keys").click();
        query.value = "original";
        element("scan").click();
        check(sent.at(-1).action === "scan" && sent.at(-1).language === "game", "start");
        receive({version:1,type:"scan",profile:"game",source:"ja",text:"test",context:"a test",target:"en",display:{pinnedSentence:true,copyButton:true,sentenceAudioButton:true},recordings:[["猫","ねこ"]],token:1,ankiToken:8,
            kanji:[{character:"猫", meanings:["cat"],onyomi:["ビョウ"],source:"A"}, {character:"猫", meanings:["cat","feline"],kunyomi:["ねこ"],source:"B",examples:[{w:"子猫",r:"こねこ",m:"kitten"}],components:[{c:"苗",m:"seedling"}]}],
             full:'<section data-group><header class="headword"><h2>猫犬</h2></header></section><p>Preview</p><div class="example">Example</div><details><summary>More</summary></details>' + "<p>Meaning</p>".repeat(100)});
        const example = current.article.querySelector(".example");
        const anchor = {point:[120,80],area:[0,0,800,600]};
        receive({...current.data,anchor,generation:121});
        receive({...current.data,anchor:{...anchor},context:"new a test",span:[6,10],generation:122});
        check(current.article.querySelector(".example") === example && current.sentence.textContent === "new a test", "same word in refreshed paragraph");
        receive({...current.data,context:"a test",span:undefined,generation:123,ankiToken:9});
        check(current.article.querySelector(".example") === example && current.data.generation === 123, "stable hover");
        const chain = document.createElement("div");
        chain.className = "metadata grammar";
        chain.textContent = "past · plural";
        current.article.querySelector(".headword").append(chain);
        check(!chain.offsetHeight, "no chain in preview");
        const disclosure = current.article.querySelector("details");
        disclosure.open = true;
        const add = current.article.querySelector(".save-note");
        check(!current.sentence.offsetHeight, "hide sentence in preview");
        check(!element("actions").offsetHeight && !element("pin") && !element("open"), "unobstructed preview");
        check(!add.offsetHeight && !sent.some(s => s.action === "ankicheck"), "compact Anki");
        check(!example.offsetHeight, "compact example");
        const text = current.article.querySelector("p").firstChild;
        getSelection().setBaseAndExtent(text, 0, text, 4);
        scrollScan(34);
        check(current.article.scrollTop === 0, "preview");
        check(!sent.some(s => s.action === "record"), "hover disabled");
        check(!sent.some(s => s.action === "play"), "no sound before pin");
        text.parentNode.click();
        check(pinned && !current.preview, "click preview to pin");
        check(sent.filter(s => s.action === "pin").at(-1).focus === true, "click pin requests focus");
        current.data.display.pinnedGrammar = true;
        controls();
        check(!chain.offsetHeight, "saved grammar labels do not enable chains");
        current.data.display.pinnedInflections = true;
        controls();
        check(chain.offsetHeight, "show inflections on request");
        current.data.display.pinnedInflections = false;
        controls();
        check(sent.filter(s => s.action === "play").length === 1, "play on pin");
        const readSentence = element("sentence-audio");
        check(readSentence.offsetHeight && readSentence.closest(".entry-actions"), "inline sentence audio");
        current.data.display.sentenceAudioButton = false;
        current.data.display.closeButton = false;
        current.data.display.translateButton = false;
        controls();
        check(readSentence.hidden && element("dismiss").hidden && element("translate").hidden, "hidden popup buttons");
        current.data.display.closeButton = current.data.display.translateButton = true;
        controls();
        const playedKeys = new Set();
        recordings.autoplay(current,"pin",playedKeys);
        recordings.autoplay(current,"pin",playedKeys);
        check(sent.filter(s => s.action === "play").length === 2, "one automatic playback per hold");
        check(sent.filter(s => s.action === "record").length === 1, "record pin");
        check(add.title === "Checking Anki…" && sent.some(s => s.action === "ankicheck" && s.token === 9), "check on pin");
        const ring = add.querySelector("circle"), viewport = ring.ownerSVGElement.viewBox.baseVal;
        const radius = ring.r.baseVal.value + parseFloat(getComputedStyle(ring).strokeWidth) / 2;
        check(ring.cx.baseVal.value + radius <= viewport.width && ring.cy.baseVal.value + radius <= viewport.height, "Anki checking ring fits");
        receive({version:1,type:"ankiStatus",token:8,groups:[[111]]});
        check(!add.noteIds, "stale duplicate");
        receive({version:1,type:"ankiStatus",token:9,groups:[[22]],allow:true});
        check(add.title === "Add another note" && !add.noteIds, "allow duplicates");
        const play = current.article.querySelector(".play-clip");
        const oldVoices = speechSynthesis.getVoices, oldSpeak = speechSynthesis.speak;
        const oldUtterance = window.SpeechSynthesisUtterance;
        const voice = {voiceURI:"test",lang:"ja-JP",localService:true};
        let spoken;
        speechSynthesis.getVoices = () => [{lang:"ja-JP",localService:false},voice];
        speechSynthesis.dispatchEvent(new Event("voiceschanged"));
        window.SpeechSynthesisUtterance = class {constructor(text) {this.text = text;}};
        speechSynthesis.speak = speech => spoken = speech;
        play.click();
        receive({version:1,type:"clip",request:sent.at(-1).request,data:{error:"No recording found."}});
        check(spoken.text === "ねこ" && spoken.voice === voice && spoken.volume === .8 && !recordings.clip(), "local Japanese voice fallback");
        speechSynthesis.getVoices = oldVoices;
        speechSynthesis.speak = oldSpeak;
        window.SpeechSynthesisUtterance = oldUtterance;
        play.click();
        const clip = sent.at(-1);
        check(clip.action === "play" && clip.term === "猫" && clip.reading === "ねこ", "audio reading");
        play.click();
        const latest = sent.at(-1);
        let played;
        window.Audio = class {
            constructor(uri) { this.uri = uri; }
            play() { played = this.uri; return Promise.resolve(); }
            pause() {}
            removeAttribute() {}
        };
        receive({version:1,type:"clip",request:clip.request,data:{uri:"data:audio/wav;base64,AA=="}});
        check(!played, "stale clip");
        receive({version:1,type:"clip",request:latest.request,data:{uri:"data:audio/wav;base64,AQ=="}});
        check(played.endsWith("AQ=="), "play current clip");
        const translate = element("translate");
        check(element("actions").getBoundingClientRect().top >= pages.getBoundingClientRect().bottom, "footer placement");
        element("copy").click();
        check(sent.at(-1).action === "copy" && sent.at(-1).text === "a test", "copy sentence");
        check(current.sentence.innerText === "a test" && current.sentence.offsetHeight, "pinned sentence");
        current.sentence.click();
        const firstJob = sent.at(-1);
        check(firstJob.action === "translate" && firstJob.text === "a test", "translation context");
        translate.click();
        check(sent.at(-1).action === "canceltranslation", "stop translation");
        translate.click();
        const secondJob = sent.at(-1);
        receive({version:1,type:"translation",id:secondJob.id,value:"good",done:false});
        receive({version:1,type:"translation",id:firstJob.id,value:"stale",done:true});
        check(element("translated").innerText.includes("good"), "ignore stale translation");
        receive({version:1,type:"translation",id:secondJob.id,value:"done",done:true});
        const addKey = (target,extra) => target.dispatchEvent(new KeyboardEvent("keydown",{code:"KeyA",shiftKey:true,bubbles:true,...extra}));
        const beforeAdd = sent.length;
        addKey(query);
        addKey(document,{repeat:true});
        addKey(document,{isComposing:true});
        check(sent.length === beforeAdd, "ignore typing and repeated saves");
        addKey(document);
        const job = sent.at(-1);
        check(job.action === "ankisave" && job.translation === "done" && job.group === 0 && job.token === 9 && job.selection === "Prev" && add.disabled, "Anki snapshot");
        receive({version:1,type:"ankiSaved",request:job.request,error:"duplicate"});
        check(!add.disabled && statusText.textContent === "duplicate", "Anki retry");
        add.click();
        receive({version:1,type:"ankiSaved",request:sent.at(-1).request,ids:[123]});
        check(!add.disabled && add.textContent === "✓" && !statusText.textContent, "Anki confirmation");
        add.click();
        check(sent.at(-1).open.join() === "123" && add.disabled, "open saved note");
        receive({version:1,type:"ankiSaved",request:sent.at(-1).request});
        check(!add.disabled && add.title === "Open in Anki", "Anki browse confirmation");
        check(example.offsetHeight && disclosure.isConnected && disclosure.open, "inline example");
        check(getSelection().toString() === "Prev", "selection");
        scrollScan(34);
        check(current.article.scrollTop > 0, "page down");
        const top = current.article.scrollTop;
        current.article.querySelector(".kanji").click();
        check(current.kanjiPanel.querySelector('[title="A · B"]').textContent === "cat", "shared meaning");
        for (const label of ["feline","音 ビョウ","訓 ねこ","子猫 こねこ kitten","苗 seedling"])
            check(current.kanjiPanel.textContent.includes(label), "kanji " + label);
        back.click();
        check(current.article.scrollTop === top && getSelection().toString() === "Prev", "kanji back");
        const count = sent.length;
        text.parentNode.dispatchEvent(new MouseEvent("mouseup", {bubbles:true}));
        check(sent.length === count, "default selection");
        current.article.dispatchEvent(new KeyboardEvent("keydown", {code:"KeyC", ctrlKey:true,bubbles:true}));
        check(sent.at(-1).action === "copy" && sent.at(-1).text === "Prev", "copy from pinned popup");
        window.toggleSearch();
        const nested = sent.at(-1);
        check(nested.action === "lookup" && nested.text === "Prev", "nested selection");
        receive({version:1,type:"result",id:nested.id,source:"en",text:"Prev",full:"Nested"});
        check(pinned && current.fromHover && current.article.innerText === "Nested", "nested page");
        back.click();
        check(current.article.scrollTop === top && getSelection().toString() === "Prev", "nested back " + [current.article.scrollTop,top,getSelection().toString(),current.selection]);
        const phrase = "Dudakları uzatıp soluğu kuvvetle çekerek emmek";
        const original = current.article;
        const phraseNode = document.createTextNode(phrase);
        original.firstElementChild.append(phraseNode);
        getSelection().setBaseAndExtent(phraseNode,0,phraseNode,phrase.length);
        for (const automatic of [false,true]) {
            window.toggleSearch();
            const request = sent.at(-1);
            check(request.action === "lookup" && request.text === phrase, "nested sentence request");
            receive({version:1,type:"result",id:request.id,source:"tr",target:"en",entries:[],
                text:phrase,context:phrase,display:{pinnedSentence:true},autoTranslate:automatic,
                full:'<p class="lookup-text" dir="auto">' + phrase + '</p>'});
            const passage = current.article.querySelector(".lookup-text");
            check(passage?.innerText === phrase && !current.sentence && pinned, "selected source once");
            if (!automatic) {
                check(element("translated").hidden, "manual translation only");
                translate.click();
            }
            const task = sent.at(-1);
            check(task.action === "translate" && task.text === phrase && task.source === "tr", "translate selection");
            receive({version:1,type:"translation",id:task.id,value:"translated passage",done:true});
            check(passage.nextElementSibling === element("translated") &&
                current.article.innerText.includes("translated passage") &&
                !current.article.innerText.includes("No entry found"), "inline translated passage");
            back.click();
            check(current.article === original && getSelection().toString() === phrase &&
                element("translated").innerText.includes("done"), "restore source and translation");
        }
        phraseNode.remove();
        getSelection().setBaseAndExtent(text, 0, text, 4);
        current.data.selectionLookup = true;
        text.parentNode.dispatchEvent(new MouseEvent("mouseup", {bubbles:true}));
        check(sent.at(-1).text === "Prev", "automatic selection");
        receive({version:1,type:"result",id:sent.at(-1).id,source:"en",text:"Prev",full:"Nested"});
        back.click();
        scrollScan(36);
        check(current.article.scrollTop === 0, "home");
        function checkSnap(scan) {
            const box = current.article;
            const body = box.firstElementChild;
            const saved = [...body.childNodes];
            const group = '<section class="word-group"><header class="headword">word</header>' +
                '<div class="dictionaries"><section class="dictionary">one</section>' +
                '<section class="dictionary">two</section></div></section>';
            body.innerHTML = group + group;
            const [first, second] = body.children;
            const pageKey = key => scan ? scrollScan(key === "PageDown" ? 34 : 33) :
                box.dispatchEvent(new KeyboardEvent("keydown",{key,bubbles:true,cancelable:true}));
            const wheel = dy => box.dispatchEvent(new WheelEvent("wheel",{deltaY:dy,bubbles:true,cancelable:true}));
            pageKey("PageDown");
            const topOf = node => node.getBoundingClientRect().top;
            check(Math.abs(topOf(first.querySelector(".dictionary + .dictionary")) -
                first.firstElementChild.getBoundingClientRect().bottom) < 1, "dictionary below sticky header");
            pageKey("PageUp");
            check(!box.scrollTop, "previous dictionary");
            check(!wheel(40) && Math.abs(topOf(second) - topOf(box)) < 1, "next headword");
            wheel(-40);
            check(!box.scrollTop, "previous headword");
            first.querySelector(".dictionary").style.height = (box.clientHeight * 3) + "px";
            pageKey("PageDown");
            check(box.scrollTop > 0 && box.scrollTop < box.clientHeight, "long definition overlap");
            box.classList.remove("snap");
            check(wheel(40), "native wheel when disabled");
            box.classList.add("snap");
            body.replaceChildren(...saved);
            box.scrollTop = 0;
        }
        checkSnap(true);
        unpinScan();
        window.switchProfile("ja");
        check(sent.at(-1).operation === "select" && sent.at(-1).id === "ja", "tray profile");
        receive({version:1,type:"profile",language:"ja",languages:["game","ja"],packs:[],
            profiles:{game:{language:"ja",name:"Game",target:"en"},ja:{language:"ja"}}});
        check(sent.at(-1).action === "scan" && sent.at(-1).language === "ja", "restart scan");
        endScan();
        check(sent.filter(s => s.action === "record").length === 1, "no backfill");
        element("visits").click();
        receive({version:1,type:"history",revision:sent.at(-1).revision,result:{languages:["ja"],total:1,
            rows:[{language:"ja",form:"猫",context:"あ猫い",start:1,end:2,timestamp:100,id:1,words:[["ja","猫","ねこ"]]}]}});
        check(element("history-list").querySelector("mark").textContent === "猫", "history span");
        element("history-close").click();
        check(query.value === "original" && !pinned && !current, "restore");
        element("visits").click();
        receive({version:1,type:"history",revision:sent.at(-1).revision,result:{languages:["ja"],total:1,
            rows:[{language:"ja",form:"猫",context:"あ猫い",start:1,end:2,timestamp:100,id:1,words:[["ja","猫","ねこ"]]}]}});
        const previous = inFlight;
        element("history-list").querySelector("button").click();
        if (previous !== null) receive({version:1,type:"result",id:previous,source:"en",text:"original",full:"Old"});
        check(JSON.stringify(sent.at(-1).restored) === JSON.stringify(["あ猫い",1,2]), "restore context");
        receive({version:1,type:"result",id:inFlight,source:"ja",target:"en",text:"猫",full:"cat"});
        checkSnap(false);
        translations.configure({enabled:true});
        window.activateSearch("猫だ", true);
        receive({version:1,type:"result",id:inFlight,source:"ja",target:"en",text:"猫だ",full:"cat"});
        check(sent.at(-1).action === "translate" && sent.at(-1).text === "猫だ", "translate shortcut");
        lookup("older");
        lookup("latest");
        receive({version:1,type:"result",id:inFlight,source:"en",text:"older",full:"Stale"});
        check(current.data.text !== "older" && sent.at(-1).text === "latest", "discard superseded search");
        receive({version:1,type:"result",id:inFlight,error:"Lookup failed"});
        check(!current && !pages.childElementCount && statusText.textContent === "Lookup failed", "clear stale definition on error");
        window.beginHold();
        receive({version:1,type:"scan",profile:"ja",source:"ja",text:"猫",context:"猫",target:"en",generation:124,full:"cat"});
        window.pinScan(false);
        const keyPin = sent.filter(s => s.action === "pin").at(-1);
        check(pinned && keyPin.pinned && keyPin.focus === false, "keyboard pin preserves source focus");
        let scanFocus = 0;
        const focusQuery = query.focus.bind(query);
        query.focus = () => { ++scanFocus; focusQuery(); };
        endScan();
        check(scanFocus === 0, "ending a background scan does not focus Search");
        window.beginHover();
        endScan(null, true);
        check(scanFocus === 1, "ending a manual scan restores Search focus");
        query.focus = focusQuery;
        const grammarBox = document.createElement("article");
        grammarBox.style.cssText = "width:360px;height:auto;flex:none";
        grammarBox.append(content('<header class="headword"><details class="metadata grammar tr-grammar"><summary><span class="tr-chain"><span class="tr-grammar-tag"><b>-lar</b> plural</span><span class="tr-grammar-tag"><b>-ı</b> 3sg possessive</span><span class="tr-grammar-tag"><b>-nı</b> accusative</span></span><span class="tr-readings">+2 readings</span></summary><ol class="tr-alternatives"><li class="tr-chain"><span class="tr-grammar-tag">-ları 3pl possessive</span></li><li class="tr-chain"><span class="tr-grammar-tag">-ın 2sg possessive</span></li></ol></details></header>'));
        document.body.append(grammarBox);
        const grammarDetails = grammarBox.querySelector("details");
        const tagTop = node => node.getBoundingClientRect().top;
        check(Math.abs(tagTop(grammarBox.querySelector(".tr-grammar-tag")) - tagTop(grammarBox.querySelector(".tr-readings"))) < 1, "grammar disclosure aligns with first tag row");
        grammarDetails.open = true;
        const alternatives = [...grammarBox.querySelectorAll(".tr-alternatives > li")];
        check(alternatives[1].getBoundingClientRect().top >= alternatives[0].getBoundingClientRect().bottom && parseFloat(getComputedStyle(alternatives[0]).borderTopWidth) > 0, "grammar alternatives have separate rows");
        grammarBox.classList.add("hideInflections");
        check(!grammarDetails.offsetHeight, "grammar tags respect inflection visibility");
        grammarBox.remove();
        visits.reset();
        visits.preferences({enabled:true,hover:true,pinned:true,delay:0.6});
        const realSetTimeout = window.setTimeout, realClearTimeout = window.clearTimeout;
        const timers = new Map();
        let nextTimer = 0;
        window.setTimeout = callback => { timers.set(++nextTimer, callback); return nextTimer; };
        window.clearTimeout = id => timers.delete(id);
        const encounter = {source:"tr",text:"kitap",context:"kitap",span:[0,5]};
        visits.display({data:{...encounter,token:20}}, "hover");
        visits.display({data:{...encounter,token:21}}, "hover");
        check(nextTimer === 1 && timers.size === 1, "refresh preserves the hover dwell timer");
        timers.get(1)(); timers.delete(1);
        check(sent.at(-1).action === "record" && sent.at(-1).token === 21, "record latest visible result");
        visits.reset();
        visits.display({data:{...encounter,token:22}}, "hover");
        visits.display({data:{...encounter,token:23}}, "pinned");
        check(timers.size === 0 && sent.at(-1).token === 23 && sent.at(-1).mode === "pinned", "pin claims the pending encounter once");
        window.setTimeout = realSetTimeout; window.clearTimeout = realClearTimeout;
        document.body.textContent = "passed";
    } catch (error) { document.body.textContent = error.stack; }
};
</script>"""
            page.write_text(html.replace("</head>", script + "</head>"), encoding="utf-8")
            output = subprocess.run([EDGE, "--headless", "--no-first-run", "--disable-background-networking",
                                     f"--user-data-dir={root / 'browser'}", "--dump-dom", page.as_uri()],
                                    capture_output=True, timeout=30, check=True).stdout.decode()
            self.assertIn(">passed</body>", output[-500:])


if __name__ == "__main__":
    unittest.main()
