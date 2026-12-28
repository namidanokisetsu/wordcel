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
        receive({version:1,type:"init",tray:true,scan:true,login:false,catalogLanguages:["ru","tr","ja","ady","en","es"],shortcuts:{back:"Alt+ArrowLeft"},scrollKeys:true,language:"ja",languages:["ja","en"],
            profiles:{ja:{language:"ja",target:"en",recommendations:[{id:"jmdict",title:"JMdict"}]},en:{language:"en",target:"ja"}}});
        check(!element("dismiss") && element("actions").hidden, "no empty footer or close button");
        const miss = {version:1,type:"result",text:"book",context:"book",source:"ja",entries:[],full:""};
        lookup("book");
        check(!sent.at(-1).other_profiles, "Search starts in the active profile");
        check(sent.at(-1).nested === false, "typed text completes");
        receive({...miss,id:sent.at(-1).id,offerOtherProfiles:true});
        current.article.querySelector(".search-other-profiles").click();
        check(sent.at(-1).other_profiles && sent.at(-1).text === "book", "explicitly search other profiles");
        receive({...miss,id:sent.at(-1).id,owner:"en",matches:["en"],full:"English result"});
        check(current.profile === "en" && language.value === "ja" && !back.hidden, "fallback keeps active profile");
        back.click();
        check(current.article.querySelector(".search-other-profiles"), "Back restores the active-profile miss");
        lookup("kar");
        const related = {...miss, source:"tr", text:"kar", context:"kar", full:
            '<div class="suggestions"><a href="suggest:0">kar yağmak</a></div>'};
        receive({...related,id:sent.at(-1).id});
        check(element("search").nextElementSibling === searchSuggestions && !searchSuggestions.hidden &&
            !current.article.querySelector(".suggestions"), "Turkish suggestions stay next to search");
        const row = searchSuggestions.firstElementChild, chip = row.querySelector("button");
        row.style.width = "3em";
        check(getComputedStyle(row).scrollbarWidth === "none", "suggestion scrollbar hidden");
        row.dispatchEvent(new WheelEvent("wheel",{deltaY:12,bubbles:true,cancelable:true}));
        check(row.scrollLeft > 0, "vertical wheel scrolls suggestions horizontally");
        row.scrollLeft = 0;
        chip.setPointerCapture = () => {};
        const pointer = (type, x) => chip.dispatchEvent(new PointerEvent(type,
            {pointerId:1,pointerType:"mouse",buttons:1,clientX:x,bubbles:true}));
        pointer("pointerdown", 30);
        pointer("pointermove", 10);
        const afterDrag = sent.length;
        chip.dispatchEvent(new MouseEvent("click",{detail:1,bubbles:true,cancelable:true}));
        check(row.scrollLeft > 0 && sent.length === afterDrag, "drag scrolls without activating the suggestion");
        chip.click();
        check(sent.at(-1).text === "kar yağmak" && sent.at(-1).nested, "Suggestion opens its lookup");
        receive({...related,id:sent.at(-1).id,full:"",text:"kar yağmak"});
        check(searchSuggestions.hidden, "Hide the strip for a result without suggestions");
        back.click();
        check(searchSuggestions.querySelector("button")?.textContent === "kar yağmak", "Back restores suggestions");
        query.value = "";
        edited();
        navigation.open();
        check(tools.open && tools.dataset.page === "popup" && element("profile-editor").open, "open popup settings");
        check(popupPreview.page().article.querySelector("h2").textContent === "出発", "Japanese preview");
        check(popupPreview.page().preview && !current, "preview independent of lookup");
        element("pin-mode").click();
        check(!popupPreview.page().preview && popupPreview.page().article.querySelector(".examples-section").open,
            "examples open in pinned preview");
        element("hover-mode").click();
        element("ocr-settings").click();
        check(element("auto-copy-hover").offsetWidth && !element("lookup-freeze").closest("details").open, "scan options collapsed");
        element("lookup-freeze").closest("details").open = true;
        check(!element("lookup-freeze").checked, "live scan by default");
        element("lookup-freeze").click();
        check(sent.at(-1).operation === "lookup" && sent.at(-1).lookup.refresh === false, "save freeze immediately");
        element("lookup-freeze").click();
        check(sent.at(-1).lookup.refresh, "reset to live scan");
        check(!element("key-editor").open && element("preload").offsetWidth, "OCR preferences on Screen OCR");
        element("keys").click();
        check(element("hold-key").offsetWidth && !element("preload").offsetWidth, "scan bindings on Shortcuts");
        element("ocr-settings").click();
        element("preload").click();
        check(sent.at(-1).action === "startup" && !sent.at(-1).preload && !("id" in sent.at(-1)), "preload preference");
        check(element("login").closest("#settings-footer") && element("login").offsetWidth, "app-wide login control");
        element("login").click();
        check(sent.at(-1).action === "login" && sent.at(-1).enabled, "start at login");
        check(element("manage-profile").parentElement === element("scope") &&
            element("new-profile").parentElement === element("scope"), "profile actions by the profile picker");
        element("new-profile").click();
        check(createProfile.open && submitProfile.disabled && sourceSelect.length === 7, "new profile language choices");
        sourceSelect.value = "ady";
        sourceSelect.onchange();
        check(createName.placeholder === "West Circassian" && createTarget.value === "en", "language defaults");
        submitProfile.click();
        check(sent.at(-1).operation === "new" && sent.at(-1).source === "ady", "independent profile");
        receive({version:1,type:"profile",operation:"new",error:"Could not save."});
        check(createProfile.open && !submitProfile.disabled, "retry new profile");
        element("cancel-create").click();
        element("manage-profile").click();
        check(tools.dataset.page === "switching", "profile manager");
        check(element("suggestion-limit-row").hidden, "suggestion limit is Turkish only");
        profiles.ja.language = "tr";
        profiles.ja.suggestionLimit = 8;
        loadLookupOptions("ja");
        const suggestionLimit = element("suggestion-limit");
        check(!element("suggestion-limit-row").hidden && suggestionLimit.valueAsNumber === 8, "load suggestion limit");
        suggestionLimit.value = "0";
        change(suggestionLimit);
        check(sent.at(-1).operation === "lookup" && sent.at(-1).lookup.suggestion_limit === 0, "save zero suggestion limit");
        profiles.ja.language = "ja";
        delete profiles.ja.suggestionLimit;
        loadLookupOptions("ja");
        const meanings = document.createElement("section");
        meanings.className = "dictionary";
        meanings.innerHTML = '<details open><div class="entry-senses"><ol><li>one</li><li>two</li><li>three</li><li>four</li></ol></div></details>';
        markPreviewMeanings(meanings);
        applyDisplay(meanings, {data:{}});
        document.body.append(meanings);
        document.body.classList.add("preview");
        check(!meanings.querySelector('li[data-preview-meaning="4"]').offsetHeight, "stock hover limit");
        applyDisplay(meanings, {data:{display:{previewSenses:2}}});
        check([...meanings.querySelectorAll("li")].filter(item => item.offsetHeight).length === 2, "custom hover limit");
        document.body.classList.remove("preview");
        check(meanings.querySelector('li[data-preview-meaning="4"]').offsetHeight, "all pinned meanings");
        meanings.remove();
        const sample = document.createElement("article");
        sample.lang = "en";
        sample.innerHTML = '<div class="entry-senses"><div class="part-of-speech">noun</div><div dir="auto"><span class="grammar-label">[uncountable]</span><ol><li>Food and lodging.</li></ol></div></div>';
        groupEntryLabels(sample);
        document.body.append(sample);
        const part = sample.querySelector(".part-of-speech"), grammar = sample.querySelector(".grammar-label");
        check(!part.offsetWidth, "parts of speech are hidden by default");
        appearance.apply([":root { --part-of-speech:inline }", ""]);
        const single = sample.querySelector("li");
        check(part.offsetTop === grammar.offsetTop && part.offsetLeft < grammar.offsetLeft, "inline entry labels");
        check(getComputedStyle(single).listStyleType === "none", "unnumbered single sense");
        single.after(single.cloneNode(true));
        check(getComputedStyle(single).listStyleType === "decimal", "number multiple senses");
        appearance.apply(["", "article .part-of-speech { display:none }"]);
        sample.classList.add("dictionary");
        check(!part.offsetWidth && grammar.offsetWidth, "CSS hides POS independently");
        appearance.apply();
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
        groupExamples(sample);
        appearance.apply(["", ".example-item:nth-child(n+2 of .example-item) { display:none }"]);
        check(examples.open && examples.children[1].offsetHeight && !examples.lastChild.offsetHeight, "CSS example limit");
        appearance.apply();
        check(examples.lastChild.offsetHeight, "inline examples restored");
        examples.firstChild.click();
        applyDisplay(sample, {data:{display:{snapScrolling:false}}});
        check(!examples.open, "manual collapse survives a behavior change");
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
        const rows = ["adjective","adjective","noun","adjective","adjective","adjective"].map((part,i) =>
            '<div class="entry-senses"><div class="part-of-speech">' + part + '</div><div class="sense">' +
            '<span class="grammar-label">[figurative · dated]</span><div class="sense"><span class="sense-number">' + (i+1) + '.</span><div class="reading-heading"><span class="gloss" style="font-weight:bold">durable</span><span class="gloss" style="font-weight:bold"> · resistant</span></div><div lang="tr"><span class="usage">figurative</span><span class="usage">dated</span>Meaning</div>' +
            '<div class="example example-card" style="border-color:#429e93"><span class="example-keyword">Bir</span><div class="example-translation">One</div></div>' +
            '<div class="example example-card">Two</div></div></div></div>').join("");
        display(enhanced, '<section class="dictionary" data-dictionary="turkdict">' +
            '<div class="entry-senses"><div class="sense"><div class="overview">Overview</div></div></div>' + rows + '</section>',
            {data:{source:"tr",display:{}}});
        check([...enhanced.querySelectorAll(".part-of-speech")].map(t=>t.textContent).join() === "adjective,adjective,noun,adjective,adjective,adjective", "preserve repeated source POS");
        check([...enhanced.querySelectorAll(".sense-number")].map(t=>t.textContent).join() === "1.,2.,3.,4.,5.,6.", "overview and numbering");
        const number = enhanced.querySelector(".sense-number");
        const numberText = document.createRange();
        numberText.selectNodeContents(number);
        check(Math.abs(numberText.getBoundingClientRect().left - enhanced.getBoundingClientRect().left) < 1,
            "Turkdict numbers start at the result edge");
        const taggedDefinition = enhanced.querySelector('div[lang="tr"]');
        check(taggedDefinition.textContent === "figurativedatedMeaning" && taggedDefinition.children.length === 2, "inline sense badges");
        const meaningRange = document.createRange();
        meaningRange.selectNodeContents(taggedDefinition.lastChild);
        const firstLine = meaningRange.getBoundingClientRect();
        const badge = taggedDefinition.firstElementChild.getBoundingClientRect();
        check(badge.bottom > firstLine.top && badge.top < firstLine.bottom, "tag shares the definition line");
        check(enhanced.querySelectorAll(".usage").length === 12 && enhanced.querySelectorAll(".example-card.example-item").length === 12, "usage and example limit");
        const heading = enhanced.querySelector(".reading-heading");
        check(heading.textContent === "durable, resistant" &&
            [...heading.children].every(gloss => getComputedStyle(gloss).fontWeight === "700"),
            "use commas and preserve the dictionary's bold glosses");
        const card = enhanced.querySelector(".example-card");
        for (const accent of ["rgb(130, 170, 255)", "rgb(255, 146, 208)"]) {
            enhanced.style.setProperty("--headword", accent);
            check(getComputedStyle(card).borderInlineStartColor === accent &&
                getComputedStyle(card.querySelector(".example-keyword")).color === accent, "live example accent");
        }
        display(enhanced, '<section data-dictionary="turkdict"><details open><summary class="source"><small>turkdict</small></summary>' +
            '<div class="entry-senses"><div class="part-of-speech">noun</div><div class="sense">' +
            '<div><span class="gloss" lang="en">memory</span></div><div lang="tr"><span class="part-of-speech inline-pos">(n.)</span>bellek</div></div></div></details></section>',
            {sample:true,data:{source:"tr"}});
        const noun = enhanced.querySelector('div[lang="tr"] > .inline-pos');
        check(noun && enhanced.querySelectorAll(".part-of-speech").length === 1 && !noun.offsetWidth && enhanced.querySelector("summary.source").textContent === "turkdict", "POS stays out of the source");
        enhanced.style.setProperty("--part-of-speech","inline");
        check(noun.offsetWidth && noun.nextSibling.textContent === "bellek", "POS appears on the supplied definition line");
        enhanced.remove();
        const wiki = document.createElement("section");
        wiki.dataset.dictionary = "wty-tr-en";
        sample.append(wiki);
        wiki.innerHTML = '<div class="entry-senses">greeting<details class="example examples-section"><summary>2 examples</summary>' +
            '<div><div class="example-pair"><div class="example-original" lang="tr" style="font-style:italic"><span class="example-keyword">Merhaba</span>!</div>' +
            '<div class="example-translation" lang="en">Hello!</div><div class="example-credit">1997, “Şımarık”, performed by Tarkan</div></div></div>' +
            '<div><div class="example-pair"><div class="example-original" lang="tr">Selam!</div></div></div></details></div>';
        groupExamples(wiki);
        const cards = wiki.querySelectorAll(".entry-senses > .example-card.example-item");
        check(cards.length === 2 && !wiki.querySelector("summary"), "Turkish Wiktionary uses inline example cards");
        check(cards[0].children[0].lang === "tr" && cards[0].children[1].lang === "en" && !cards[0].children[0].style.fontStyle,
            "same example style with separate original and translation");
        const credit = cards[0].querySelector(".example-credit");
        check(credit.previousElementSibling.matches(".example-translation") &&
            parseFloat(getComputedStyle(credit).fontSize) < parseFloat(getComputedStyle(credit.previousElementSibling).fontSize),
            "credit appears below the translation in smaller type");
        wiki.innerHTML = '<div class="related"><p class="source">Synonyms</p><ul><li><i>karıştırmak</i></li><li>katmak</li></ul>' +
            '<ul><li>other<ul><li>nested</li></ul></li></ul></div>';
        inlineRelatedWords(wiki);
        check(wiki.querySelector(".inline-related").textContent === "Synonyms: karıştırmak, katmak" &&
            wiki.querySelector(".inline-related i").textContent === "karıştırmak" &&
            wiki.querySelectorAll(".inline-related").length === 1, "only flatten simple related lists");
        check(getComputedStyle(wiki.querySelector(".inline-related .source")).fontSize ===
            getComputedStyle(wiki.querySelector(".inline-related i")).fontSize, "synonym labels share the text size");
        const tabResult = document.createElement("article");
        tabResult.lang = "tr";
        pages.append(tabResult);
        display(tabResult, '<section class="dictionary" data-dictionary="wty-tr-en"><div class="entry-senses"><div>' +
            '<ol class="glosses"><li><div>causative of karışmak:</div><ul><li>to confuse<div class="example">Example</div></li>' +
            '<li>to jumble</li></ul></li></ol></div></div></section>', {sample:true,data:{source:"tr"}});
        const subSense = tabResult.querySelector(".glosses ul > li");
        const marker = getComputedStyle(subSense,"::marker");
        check(marker.content === "normal" && getComputedStyle(subSense).listStyleType === "decimal" &&
            getComputedStyle(subSense).listStylePosition === "inside" &&
            getComputedStyle(subSense.parentElement).paddingInlineStart === "0px" &&
            subSense.querySelector(".example"), "number nested Turkish Wiktionary senses in place");
        const sourceMarkup = '<section class="dictionary" data-dictionary="wty-tr-en"><details open>' +
            '<summary class="source"><small>wty-tr-en</small></summary><div class="entry-senses">with</div></details></section>';
        const pageWithTabs = {article:tabResult,sample:true,data:{source:"tr",display:{dictionaryTabs:true}}};
        display(tabResult, sourceMarkup, pageWithTabs);
        check(!pageWithTabs.dictionaries && !tabResult.querySelector("summary.source").offsetWidth, "one Turkish dictionary has no source control");
        display(tabResult, '<section class="word-group" data-group>' + sourceMarkup +
            '<section class="dictionary" data-dictionary="turkdict">and</section></section>' +
            '<section class="word-group" data-group>' + sourceMarkup + '</section>', pageWithTabs);
        const footer = element("actions");
        syncFooter(footer, pageWithTabs);
        const tabs = [...footer.querySelectorAll(".dictionary-tabs button")];
        check(tabs[0].offsetTop === tabs[1].offsetTop, "dictionary tabs share the bottom strip");
        const colors = tabs.map(tab => getComputedStyle(tab).color);
        check(colors[0] !== colors[1], "the active dictionary has a brighter label");
        const original = tabResult.querySelector(".dictionary");
        check(tabs.map(tab=>tab.textContent).join() === "Wiktionary,Turkdict" && original.offsetWidth, "first dictionary is active");
        tabs[1].click();
        check(tabs.map(tab => getComputedStyle(tab).color).join("|") === colors.reverse().join("|"),
            "dictionary label colors follow the active tab");
        check(!original.offsetWidth && tabResult.querySelectorAll(".word-group[hidden]").length === 1 &&
            tabs[1].getAttribute("aria-pressed") === "true", "switch source and hide its unmatched headwords");
        pageWithTabs.data.display.dictionaryTabs = false;
        applyDisplay(tabResult,pageWithTabs);
        syncFooter(footer, pageWithTabs);
        check(footer.hidden && original.offsetWidth && !tabs[0].offsetWidth && tabResult.querySelector(".dictionary") === original,
            "switch to the list without rebuilding entries");
        pageWithTabs.data.display.dictionaryTabs = true;
        applyDisplay(tabResult,pageWithTabs);
        syncFooter(footer, pageWithTabs);
        check(!original.offsetWidth && tabs[1].offsetWidth, "remember the selected dictionary");
        const firstSource = sourceMarkup.replace("wty-tr-en", "turkdict");
        const listPage = {article:tabResult,sample:true,data:{source:"tr"}};
        display(tabResult, '<section class="word-group"><div class="dictionaries">' + sourceMarkup + firstSource +
            '</div></section><section class="word-group"><div class="dictionaries">' + sourceMarkup +
            '</div></section>', listPage);
        const labels = [...tabResult.querySelectorAll("summary.source")];
        check(labels[0].offsetWidth && labels[1].offsetWidth && !labels[2].offsetWidth &&
            getComputedStyle(labels[0]).marginBlockStart === "0px", "only show source labels where they distinguish dictionaries");
        syncFooter(footer, null);
        tabResult.remove();
        const turkdictBlocks = [...sample.querySelectorAll("details.example")];
        check(turkdictBlocks.length === 3 && turkdictBlocks.every(block=>block.open && block.children.length === 2),
            "keep source example boundaries");
        sample.innerHTML = '<section data-group><header class="headword"><h2>went</h2></header></section><section data-group>GO</section><section data-group>go</section>';
        linkEnglishForm(sample,{article:sample,data:{source:"en",entries:[{route:"exact"},...["GO","go","wend"].map(term=>({term,reading:"",route:"form",inflection:["past simple"]}))],recordings:[["went",""],["GO",""],["go",""]]}});
        check(sample.querySelector(".form-link").textContent === "→ go","link the lower-case verb");
        sample.remove();
        const popup = tools.querySelector('button[data-page="popup"]');
        popup.click();
        check(tools.dataset.page === "popup", "popup settings");
        check(element("language").offsetWidth && element("manage-profile").offsetWidth, "profile switcher stays visible");
        check(tools.querySelectorAll("#profile-editor #display-options [data-reset]").length === 1 &&
            element("profile-editor").querySelector('[data-reset="profile"]').parentElement.offsetHeight === 0,
            "Popup settings expose only their own reset");
        const previewArticle = popupPreview.page().article;
        receive({version:1,type:"sample",owner:"ja",id:999,full:"stale"});
        check(popupPreview.page().article === previewArticle, "ignore stale preview");
        element("theme").value = "Light";
        change(element("theme"));
        const update = sent.at(-1);
        check(update.operation === "popup" && update.display.appearance.theme === "Light","save selected theme");
        receive({version:1,type:"profileSettings",operation:"popup",language:"ja",profiles:{...profiles,ja:{...profiles.ja,display:update.display,styles:[":root { --background:#F6F5EE }",""]}}});
        element("dictionary-layout").value = "tabs";
        change(element("dictionary-layout"));
        check(sent.at(-1).operation === "popup" && sent.at(-1).display.dictionaryTabs, "save dictionary layout");
        check(getComputedStyle(document.body).backgroundColor === "rgb(246, 245, 238)" && profileEditor.open, "apply saved theme in place");
        check(popupPreview.page().article === previewArticle, "theme preserves preview");
        element("open-popup-css").click();
        check(sent.at(-1).action === "popupcss" && sent.at(-1).open, "open profile CSS");
        window.dispatchEvent(new Event("focus"));
        check(sent.at(-1).action === "popupcss" && !sent.at(-1).open, "reload CSS on return");
        receive({version:1,type:"popupCss",profile:"ja",styles:[":root { --background:#F6F5EE }",":root { --background:#123456 }"]});
        check(getComputedStyle(document.body).backgroundColor === "rgb(18, 52, 86)", "user CSS loaded after managed appearance");
        tools.querySelector('[data-page="dictionaries"]').click();
        element("open-setup").click();
        setupLanguage.value = "tr";
        element("setup-form").requestSubmit();
        check(sent.at(-1).action === "quicksetup" && sent.at(-1).language === "tr", "Quick Setup language");
        receive({version:1,type:"setup",error:"Fixture error"});
        element("setup-close").click();
        element("import").click();
        check(sent.at(-1).action === "import" && sent.at(-1).owner === "ja", "import ZIPs into active profile");
        receive({version:1,type:"import",busy:true,total:2,completed:0});
        check(!element("pack-progress").hidden && element("pack-progress").max === 2 &&
            element("import").disabled && element("bundle-import").disabled, "batch import progress");
        receive({version:1,type:"import",busy:true,total:2,completed:1});
        check(element("pack-progress").value === 1 && element("pack-error").textContent.includes("2 of 2"), "advance after first archive");
        receive({version:1,type:"import",packs:[
            {id:"wty-en-ja",title:"wty-en-ja",language:"en",enabled:true},
            {id:"jmdict",title:"JMdict",language:"ja",enabled:true,bytes:1250000},
            {id:"wty-ja-en",title:"wty-ja-en",language:"ja",enabled:false}
        ],languages:["ja","en"]});
        check(packList.children.length === 2 && !packList.textContent.includes("wty-en-ja"),"source dictionaries only");
        check(packList.querySelector("small").textContent.endsWith(" MB") && !packList.textContent.includes("Replace") &&
            element("pack-progress").hidden && !element("import").disabled, "sizes and controls on installed rows");
        packList.children[1].children[1].click();
        check(sent.at(-1).order.join() === "wty-ja-en,jmdict" && sent.at(-1).disabled.join() === "wty-ja-en","save visible dictionaries");
        packList.querySelector("input").click();
        check(sent.at(-1).disabled.length === 0, "save enabled dictionary");
        packList.children[0].lastElementChild.click();
        element("remove-pack").click();
        check(sent.at(-1).action === "remove" && sent.at(-1).owner === "ja" && sent.at(-1).id === "wty-ja-en", "remove dictionary from active profile");
        element("storage").open = true;
        receive({version:1,type:"bundle",busy:true,export:true});
        check(element("bundle-import").disabled && !element("bundle-stop").hidden && !element("bundle-progress").hidden,"bundle progress");
        element("bundle-stop").click();
        check(sent.at(-1).action === "canceljob","stop bundle");
        receive({version:1,type:"bundle",packs:[{id:"fixture",title:"Words",language:"ja",bytes:1250000}],languages:["ja","en"]});
        check(packList.textContent.includes("Words") && element("bundle-stop").hidden && element("bundle-progress").hidden,"refresh restored library");
        element("tools-close").click();
        check(!tools.open && !element("profile-editor").open && !sent.at(-1).open, "restore Search");
        element("keys").click();
        element("selection-lookup").click();
        check(sent.at(-1).operation === "lookup" && sent.at(-1).lookup.selection, "Japanese selection setting");
        element("cancel-keys").click();
        profiles.ja.selection = true;
        showProfileSettings();
        check(element("theme").value === "Light", "reload confirmed theme");
        element("profile-name").value = "Game";
        element("duplicate-profile").click();
        check(sent.at(-1).lookup.selection && sent.at(-1).operation === "duplicate" && sent.at(-1).target === "en", "duplicate");
        receive({version:1,type:"profile",language:"game",shortcuts:{},audio:{file:"android.db",playback:{volume:80},names:["B","A"],preferred:"B"},languages:["game","ja"],packs:[],
            profiles:{game:{language:"ja",name:"Game",target:"en"},ja:{language:"ja"}}});
        element("audio-options").click();
        element("audio-volume").value = "35";
        change(element("audio-volume"));
        check(sent.at(-1).owner === "game" && sent.at(-1).playback.volume === 35, "save audio volume");
        element("preferred-source").value = "A";
        change(element("preferred-source"));
        check(sent.at(-1).preferred === "A", "save preferred recording");
        element("audio-close").click();
        const defaults = {search:"Control+Shift+KeyD",back:"Alt+ArrowLeft",next:"Control+PageDown",previous:"Control+PageUp"};
        receive({version:1,type:"shortcuts",shortcuts:defaults});
        element("keys").click();
        check(!keyEditor.querySelector("#shortcut-preset,#default-keys,#game-keys,#middle-key,[data-reset]"), "no preset controls in Shortcuts");
        element("scan-key-options").open = true;
        for (const id of ["reserve-keys","scroll-keys"]) {
            const toggle = element(id), label = toggle.parentElement;
            const text = document.createRange();
            text.selectNode(label.lastChild);
            const gap = text.getBoundingClientRect().left - toggle.getBoundingClientRect().right;
            check(gap >= 0 && gap <= 16, "checkbox next to its label");
        }
        const searchBinding = element("shortcut-list").querySelector("button");
        check(searchBinding.textContent === "Ctrl+Shift+D", "default Search label");
        searchBinding.click();
        check(document.activeElement === searchBinding && searchBinding.textContent === "Press keys", "shortcut recorder retains focus");
        document.activeElement.dispatchEvent(new KeyboardEvent("keydown",{key:"s",ctrlKey:true,bubbles:true}));
        check(sent.at(-1).bindings.search === "Control+KeyS", "capture from the focused recorder");
        receive({version:1,type:"shortcuts",error:"Shortcut already in use."});
        check(searchBinding.textContent === "Ctrl+Shift+D" && element("key-error").textContent, "rejected shortcut shows saved binding");
        searchBinding.click();
        window.recordRegisteredShortcut("shift+control+KeyD");
        check(sent.at(-1).bindings.search === defaults.search, "record a shortcut already registered by Wordcel");
        searchBinding.click();
        document.activeElement.dispatchEvent(new KeyboardEvent("keydown",{code:"KeyS",ctrlKey:true,bubbles:true}));
        receive({version:1,type:"shortcuts",shortcuts:sent.at(-1).bindings});
        element("shortcut-list").querySelector(".shortcut-row:last-child button:last-child").click();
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
        for (const [id,code] of [["pin-key","F9"],["dismiss-key","F10"]]) {
            element(id).click();
            document.activeElement.dispatchEvent(new KeyboardEvent("keydown",{key:code,code,bubbles:true}));
        }
        element("scroll-keys").click();
        element("reserve-keys").click();
        element("hold-key").click();
        keyEditor.dispatchEvent(new KeyboardEvent("keydown",{code:"F7",bubbles:true}));
        const saved = sent.at(-1);
        check(saved.language === "game" && saved.keys.hold === "F7" && saved.keys.pin === "F9"
            && saved.keys.dismiss === "F10" && saved.keys.scroll && saved.keys.reserve, "keys");
        receive({version:1,type:"keys",profile:"game",keys:saved.keys});
        check(keyEditor.open, "keep shortcut controls open");
        check(element("shortcut-list").querySelector(".shortcut-row").tagName === "DIV", "shortcut controls have independent hit areas");
        element("cancel-keys").click();
        showProfileSettings();
        element("auto-copy-hover").click();
        check(sent.at(-1).keys.auto_copy && sent.at(-1).keys.hold === "F7", "save auto-copy independently");
        profileEditor.close();
        query.value = "original";
        startScan(false);
        check(sent.at(-1).action === "scan" && sent.at(-1).language === "game", "start");
        receive({version:1,type:"scan",profile:"game",source:"ja",text:"test",context:"a test",target:"en",display:{pinnedSentence:true,copyButton:true,sentenceAudioButton:true},recordings:[["猫","ねこ"]],token:1,
            kanji:[{character:"猫", meanings:["cat"],onyomi:["ビョウ"],source:"A"}, {character:"猫", meanings:["cat","feline"],kunyomi:["ねこ"],source:"B",examples:[{w:"子猫",r:"こねこ",m:"kitten"}],components:[{c:"苗",m:"seedling"}]}],
             full:'<section data-group><header class="headword"><h2>猫犬</h2></header></section><div class="entry-senses"><p class="sense" lang="en">Preview ► <a href="?query=g%C3%B6z+%C3%B6n%C3%BCnde">Look here</a></p><div class="reading-heading"><span class="gloss" lang="en">written work</span></div></div><div class="example">Example</div><details><summary>More</summary></details>' + "<p>Meaning</p>".repeat(100)});
        const example = current.article.querySelector(".example");
        const anchor = {point:[120,80],area:[0,0,800,600]};
        receive({...current.data,anchor,generation:121});
        receive({...current.data,anchor:{...anchor},context:"new a test",span:[6,10],generation:122});
        check(current.article.querySelector(".example") === example && current.sentence.textContent === "new a test", "same word in refreshed paragraph");
        receive({...current.data,context:"a test",span:undefined,generation:123});
        check(current.article.querySelector(".example") === example && current.data.generation === 123, "stable hover");
        const chain = document.createElement("div");
        chain.className = "metadata grammar";
        chain.textContent = "past · plural";
        current.article.querySelector(".headword").append(chain);
        check(!chain.offsetHeight, "no chain in preview");
        const disclosure = current.article.querySelector("details");
        disclosure.open = true;
                check(!current.sentence.offsetHeight, "hide sentence in preview");
        check(!element("actions").offsetHeight && !element("pin") && !element("open"), "unobstructed preview");
        check(!example.offsetHeight, "compact example");
        const text = current.article.querySelector(".sense").firstChild;
        getSelection().setBaseAndExtent(text, 0, text, 4);
        scrollScan(34);
        check(current.article.scrollTop === 0, "preview");
        check(!sent.some(s => s.action === "play"), "no sound before pin");
        text.parentNode.click();
        check(pinned && !current.preview, "click preview to pin");
        check(sent.filter(s => s.action === "pin").at(-1).focus === true, "click pin requests focus");
        current.data.display.pinnedGrammar = true;
        controls();
        check(!sent.some(s => s.action === "play"), "pin is silent");
        const head = current.article.querySelector('[data-speak="headword"]');
        const oldVoices = speechSynthesis.getVoices;
        const originalSpeak = speechSynthesis.speak;
        const originalCancel = speechSynthesis.cancel;
        const originalUtterance = window.SpeechSynthesisUtterance;
        const voice = {voiceURI:"test",lang:"ja-JP",localService:true};
        const english = {voiceURI:"en",lang:"en-US",localService:true,name:"English"};
        const englishTwo = {...english,voiceURI:"en-two",name:"English 2"};
        let spoken, cancelled = 0;
        speechSynthesis.getVoices = () => [voice,english,englishTwo];
        speechSynthesis.dispatchEvent(new Event("voiceschanged"));
        window.SpeechSynthesisUtterance = class {constructor(text) {this.text = text;}};
        speechSynthesis.speak = speech => spoken = speech;
        speechSynthesis.cancel = () => cancelled++;
        getSelection().removeAllRanges();
        head.click();
        const first = sent.at(-1);
        check(first.action === "play" && first.audio.term === "猫" && first.audio.reading === "ねこ", "match headword and reading");
        receive({version:1,type:"clip",request:first.request,data:{error:"No recording found."}});
        check(spoken.text === "ねこ" && spoken.voice === voice && spoken.volume === .8, "voice fallback");
        head.click();
        check(cancelled === 1 && !head.classList.contains("speaking"), "second click stops speech");
        head.dispatchEvent(new KeyboardEvent("keydown",{key:"Enter",bubbles:true}));
        const pendingClip = sent.at(-1);
        check(!current.sentence.offsetHeight, "pinned sentence is hidden by default");
        current.article.style.setProperty("--captured-sentence", "block");
        check(current.sentence.offsetHeight, "CSS can show the pinned sentence");
        current.sentence.click();
        check(spoken.text === current.data.context && spoken.voice === voice, "sentence switches playback");
        let player;
        window.Audio = class {
            constructor(uri) { this.uri = uri; player = this; }
            play() { return Promise.resolve(); }
            pause() { this.paused = true; }
            removeAttribute() {}
        };
        receive({version:1,type:"clip",request:pendingClip.request,data:{uri:"data:audio/wav;base64,AA=="}});
        check(!player, "stale clip cannot interrupt");
        head.click();
        const latest = sent.at(-1);
        receive({version:1,type:"clip",request:latest.request,data:{uri:"data:audio/wav;base64,AQ=="}});
        check(player.uri.endsWith("AQ==") && head.classList.contains("speaking"), "first recording plays");
        player.onended();
        head.click();
        check(sent.at(-1).action === "play" && sent.at(-1).request !== latest.request, "recording replays after completion");
        head.click();
        check(sent.at(-1).action === "stopaudio", "second click cancels pending recording");
        head.dispatchEvent(new MouseEvent("contextmenu",{bubbles:true,cancelable:true}));
        const sources = sent.at(-1);
        check(sources.audio.kind === "sources", "query matching audio sources");
        receive({version:1,type:"audioChoices",request:sources.request,data:{sources:["B"]}});
        element("read-recordings").querySelector("button").click();
        check(sent.at(-1).audio.source === "B", "recording menu picks source for one play");
        const englishGloss = current.article.querySelector(".reading-heading .gloss");
        englishGloss.dispatchEvent(new MouseEvent("contextmenu",{bubbles:true,cancelable:true}));
        element("read-play").click();
        check(spoken.voice === english && spoken.text === "written work",
            "read only the English gloss with the English voice");
        const definition = current.article.querySelector(".sense");
        definition.dispatchEvent(new MouseEvent("contextmenu",{bubbles:true,cancelable:true}));
        check(!element("read-voices"), "voice choice stays in Audio settings");
        element("read-play").click();
        check(spoken.voice === english && spoken.text === "Preview", "read aloud uses the definition language and skips the reference");
        if (CSS.highlights) {
            const spokenRanges = CSS.highlights.get("spoken-text");
            check([...spokenRanges].map(range=>range.toString()).join("").trim() === "Preview",
                "playback colors the spoken text without the reference");
        }
        const reference = definition.querySelector('a[role="link"]');
        check(reference.textContent === "► Look here" && !reference.hasAttribute("href") &&
            getComputedStyle(reference).textDecorationLine === "none" && getComputedStyle(reference).color === getComputedStyle(definition).color,
            "dictionary reference keeps its original appearance");
        const referenceMenu = new MouseEvent("contextmenu",{bubbles:true,cancelable:true});
        reference.dispatchEvent(referenceMenu);
        check(referenceMenu.defaultPrevented && !element("read-menu").hidden &&
            !element("read-lookup").hidden && !element("read-play").hidden,
            "right-click offers copy, lookup and speech for the reference");
        const linkActionCount = sent.length;
        element("read-play").click();
        check(spoken.voice === english && spoken.text === reference.innerText && sent.length === linkActionCount,
            "read the visible reference with the selection voice without following the link");
        reference.dispatchEvent(new KeyboardEvent("keydown",{key:"F10",shiftKey:true,bubbles:true,cancelable:true}));
        check(element("read-play").textContent === "Stop reading", "keyboard menu can stop the reference");
        element("read-play").click();
        reference.dispatchEvent(new MouseEvent("contextmenu",{bubbles:true,cancelable:true}));
        element("read-copy").click();
        check(sent.at(-1).action === "copy" && sent.at(-1).text === reference.innerText,
            "copy the visible reference");
        const referenceSpeech = spoken;
        for (const activate of [() => reference.click(), () => reference.dispatchEvent(new KeyboardEvent("keydown",{key:"Enter",bubbles:true,cancelable:true}))]) {
            activate();
            const linked = sent.at(-1);
            check(linked.action === "lookup" && linked.text === "göz önünde" && linked.preferred === current.profile &&
                spoken === referenceSpeech, "open the decoded reference without speech");
            receive({version:1,type:"result",id:linked.id,source:"ja",text:linked.text,full:"Linked result"});
            check(pinned && current.article.innerText === "Linked result", "reference opens inside the popup");
            back.click();
            check(current.article.contains(reference), "Back restores the reference");
        }
        current.sentence.dispatchEvent(new MouseEvent("contextmenu",{bubbles:true,cancelable:true}));
        element("read-copy").click();
        check(sent.at(-1).action === "copy" && sent.at(-1).text === current.data.context, "copy sentence from its context menu");
        check(getComputedStyle(head).textDecorationLine === "none", "playback does not underline the headword");
        getSelection().setBaseAndExtent(text,0,text,4);
        const previousPlay = sent.filter(s => s.action === "play").length;
        head.click();
        check(sent.filter(s => s.action === "play").length === previousPlay, "selection takes priority over playback");
        recordings.stop();
        speechSynthesis.getVoices = oldVoices;
        speechSynthesis.speak = originalSpeak;
        speechSynthesis.cancel = originalCancel;
        window.SpeechSynthesisUtterance = originalUtterance;
        check(example.offsetHeight && disclosure.isConnected && disclosure.open, "inline example");
        check(getSelection().toString() === "Prev", "selection");
        scrollScan(34);
        check(current.article.scrollTop > 0, "page down");
        const top = current.article.scrollTop;
        current.article.querySelector(".kanji-cards button").click();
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
        current.data.selectionLookup = true;
        text.parentNode.dispatchEvent(new MouseEvent("mouseup", {bubbles:true}));
        check(sent.at(-1).text === "Prev", "automatic selection");
        receive({version:1,type:"result",id:sent.at(-1).id,source:"en",text:"Prev",full:"Nested"});
        back.click();
        scrollScan(36);
        check(current.article.scrollTop === 0, "home");
        function checkSnap() {
            const box = current.article;
            const body = box.firstElementChild;
            const saved = [...body.childNodes];
            const group = '<section class="word-group"><header class="headword">word</header>' +
                '<div class="dictionaries"><section class="dictionary">one</section>' +
                '<section class="dictionary">two</section></div></section>';
            body.innerHTML = group + group;
            box.classList.add("snap");
            box.scrollTop = 0;
            const wheel = dy => box.dispatchEvent(new WheelEvent("wheel",{deltaY:dy,bubbles:true,cancelable:true}));
            check(box.scrollHeight === box.clientHeight, "short results share the same viewport");
            scrollScan(34);
            check(box.scrollTop === 0 && wheel(40), "short results have no artificial page stops");
            body.querySelector(".dictionary").style.height = (box.clientHeight * 3) + "px";
            scrollScan(34);
            check(box.scrollTop > 0 && box.scrollTop < box.clientHeight, "long definition keeps page overlap");
            scrollScan(33);
            check(!box.scrollTop, "page up returns to start");
            const next = body.lastElementChild;
            next.style.minHeight = box.clientHeight * 2 + "px";
            const boundary = Math.round(next.getBoundingClientRect().top - box.getBoundingClientRect().top);
            const end = boundary - box.clientHeight;
            box.scrollTop = end - 10;
            check(!wheel(40) && box.scrollTop === end + 30, "wheel moves normally past the old end stop");
            box.scrollTop = boundary - 20;
            check(!wheel(40) && box.scrollTop === boundary, "wheel stops where the next headword becomes sticky");
            const heading = next.firstElementChild;
            const pinnedTop = heading.getBoundingClientRect().top;
            check(Math.abs(pinnedTop - box.getBoundingClientRect().top) < 1, "heading starts at the top");
            check(!wheel(-1) && box.scrollTop === boundary - 1, "small reversal moves only one pixel");
            wheel(120);
            wheel(120);
            check(box.scrollTop === boundary + 120 && heading.getBoundingClientRect().top === pinnedTop,
                "the headword stays at the same height as its content scrolls");
            box.classList.remove("snap");
            check(wheel(40), "wheel is native when snapping is disabled");
            box.classList.add("snap");
            body.replaceChildren(...saved);
            box.scrollTop = 0;
        }
        checkSnap();
        unpinScan();
        window.switchProfile("ja");
        check(sent.at(-1).operation === "select" && sent.at(-1).id === "ja", "tray profile");
        receive({version:1,type:"profile",language:"ja",languages:["game","ja"],packs:[],
            profiles:{game:{language:"ja",name:"Game",target:"en"},ja:{language:"ja"}}});
        check(sent.at(-1).action === "scan" && sent.at(-1).language === "ja", "restart scan");
        endScan();
        check(query.value === "original" && !pinned && !current, "restore search");
        if (inFlight !== null) receive({version:1,type:"result",id:inFlight,source:"ja",text:"original",full:"Previous"});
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
        window.beginHover();
        receive({version:1,type:"scan",profile:"ja",source:"tr",text:"taşıt",selectionLookup:true,
            otherAudio:{ema:true,playback:{voice:"wordcel:ema"}},display:{dictionaryTabs:true},
            full:'<section class="word-group" data-group><header class="headword"><h2>taşıt</h2></header>' +
                sourceMarkup.replace("with","araç") + firstSource + '</section>'});
        const turkishGloss = current.article.querySelector(".entry-senses");
        const selectedWord = turkishGloss.firstChild;
        const previewBounds = turkishGloss.getBoundingClientRect();
        getSelection().setBaseAndExtent(selectedWord,0,selectedWord,selectedWord.length);
        window.pinScan();
        const pinnedBounds = turkishGloss.getBoundingClientRect();
        check(previewBounds.y === pinnedBounds.y && previewBounds.width === pinnedBounds.width &&
            getSelection().toString() === "araç" && footer.querySelector(".dictionary-tabs"),
            "pin keeps the preview text and selection in place");
        const actionCount = sent.length;
        turkishGloss.dispatchEvent(new MouseEvent("mouseup",{button:0,bubbles:true}));
        turkishGloss.click();
        check(sent.length === actionCount, "selection and clicks stay passive");
        const selectionMenu = () => turkishGloss.dispatchEvent(new MouseEvent("contextmenu",{bubbles:true,cancelable:true}));
        selectionMenu();
        element("read-play").click();
        check(sent.at(-1).audio.kind === "ema" && sent.at(-1).audio.text === "araç", "read selected text");
        selectionMenu();
        element("read-lookup").click();
        check(sent.at(-1).action === "lookup" && sent.at(-1).text === "araç", "look up selection explicitly");
        endScan();
        const compactTurkdict = document.createElement("article");
        compactTurkdict.lang = "tr";
        pages.append(compactTurkdict);
        const compactRows = ["one", "two", "three", "four"].map((gloss, i) =>
            '<div class="entry-senses"><div class="sense"><div class="reading-heading">' +
            '<span class="gloss" lang="en" style="font-weight:' + (i % 2 ? 400 : 700) + '">' + gloss + '</span></div><div lang="tr">Turkish definition</div></div></div>');
        const continued = '<div class="entry-senses"><div class="sense"><div class="sense continued">' +
            '<div class="reading-heading"><span class="gloss" lang="en">one</span></div>' +
            '<div class="explanation">Second explanation</div></div></div></div>';
        const numbered = '<div class="entry-senses"><div class="sense"><div class="sense">' +
            '<span class="sense-number">1.</span><div class="reading-heading"><span class="gloss" lang="en">to think</span>' +
            '<span class="gloss" lang="en"> · to imagine</span></div>' +
            '<div class="explanation">First explanation</div></div></div></div>';
        display(compactTurkdict, '<section class="dictionary" data-dictionary="turkdict"><details open>' +
            numbered + continued + compactRows.slice(1).join("") + '</details></section>', {data:{source:"tr"}});
        const continuation = compactTurkdict.querySelector(".continued .explanation");
        const numberedSense = compactTurkdict.querySelector(".sense-number").parentElement;
        check(numberedSense.contains(continuation) &&
            continuation.getBoundingClientRect().left === numberedSense.querySelector(".explanation").getBoundingClientRect().left &&
            getComputedStyle(continuation).listStyleType === "disc" &&
            getComputedStyle(numberedSense.querySelector(".explanation")).listStyleType === "disc",
            "each explanation is marked within its numbered sense");
        const compactGlosses = compactTurkdict.querySelector(".turkdict-preview-glosses");
        const fullSense = compactTurkdict.querySelector(".entry-senses");
        document.body.classList.add("preview");
        check(compactGlosses.firstElementChild.textContent === "to think, to imagine" &&
            numberedSense.querySelector(".reading-heading").textContent === "to think, to imagine",
            "reuse the dictionary gloss separator in the preview");
        check(compactGlosses.offsetWidth && !fullSense.offsetWidth &&
            [...compactGlosses.children].filter(node => node.offsetWidth).slice(1).map(node => node.textContent).join() === "two,three" &&
            getComputedStyle(compactGlosses.children[1]).listStyleType === "decimal" &&
            [...compactGlosses.querySelectorAll(".gloss")].map(node => getComputedStyle(node).fontWeight).join() ===
                [...compactTurkdict.querySelectorAll(".entry-senses .gloss")].filter(node => !node.closest(".continued")).map(node => getComputedStyle(node).fontWeight).join(),
            "Turkdict preview numbers only the English glosses");
        appearance.apply(["", "body { --turkdict-preview-glosses:none; --turkdict-preview-senses:block }"]);
        check(!compactGlosses.offsetWidth && fullSense.offsetWidth, "profile CSS can restore the full preview");
        document.body.classList.remove("preview");
        check(!compactGlosses.offsetWidth && fullSense.offsetWidth, "pin keeps full dictionary senses");
        compactTurkdict.remove();
        const grammarBox = document.createElement("article");
        grammarBox.style.cssText = "width:360px;height:auto;flex:none";
        appearance.apply(["", "article .grammar { display:block }"]);
        grammarBox.append(content('<header class="headword"><details class="metadata grammar tr-grammar"><summary><span class="tr-chain"><span class="tr-grammar-tag"><b>-lar</b> plural</span><span class="tr-grammar-tag"><b>-ı</b> 3sg possessive</span><span class="tr-grammar-tag"><b>-nı</b> accusative</span></span><span class="tr-readings">+2 readings</span></summary><ol class="tr-alternatives"><li class="tr-chain"><span class="tr-grammar-tag">-ları 3pl possessive</span></li><li class="tr-chain"><span class="tr-grammar-tag">-ın 2sg possessive</span></li></ol></details></header>'));
        document.body.append(grammarBox);
        const grammarDetails = grammarBox.querySelector("details");
        const tagTop = node => node.getBoundingClientRect().top;
        check(Math.abs(tagTop(grammarBox.querySelector(".tr-grammar-tag")) - tagTop(grammarBox.querySelector(".tr-readings"))) < 1, "grammar disclosure aligns with first tag row");
        grammarDetails.open = true;
        const alternatives = [...grammarBox.querySelectorAll(".tr-alternatives > li")];
        check(alternatives[1].getBoundingClientRect().top >= alternatives[0].getBoundingClientRect().bottom && parseFloat(getComputedStyle(alternatives[0]).borderTopWidth) > 0, "grammar alternatives have separate rows");
        appearance.apply(["", "article .grammar { display:none }"]);
        check(!grammarDetails.offsetHeight, "grammar visibility is stylesheet controlled");
        grammarBox.remove();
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
