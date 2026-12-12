(async () => {
    const report = probe => send("painted", {id: 1, elapsed: 0, probe});
    async function until(ready, description) {
        const deadline = performance.now() + 8000;
        while (!ready()) {
            if (performance.now() > deadline) throw Error(description + " " + statusText.textContent);
            await new Promise(resolve => setTimeout(resolve, 5));
        }
    }
    const button = () => current?.article.querySelector(".save-note");
    async function search(word) {
        query.value = word;
        element("search").requestSubmit();
        await until(() => current?.data.text === word, word);
    }
    try {
        const samples = [], profile = activeProfile;
        const count = profile === "tr" ? 21 : 1;
        const replies = [];
        const saved = cards.saved;
        cards.saved = reply => { saved(reply); replies.push({...reply, time: performance.now()}); };
        async function click(mark) {
            const previous = replies.length;
            const target = button();
            const start = performance.now();
            target.click();
            await until(() => replies.length > previous, "Save");
            const reply = replies[previous];
            if (reply.error || target.disabled || target.textContent !== mark) throw Error(reply.error || target.title);
            return reply.time - start;
        }
        for (let i = 0; i < count; ++i) {
            if (profile === "en") await until(() => current?.data.text === "run", "OCR");
            else await search(profile === "ja" ? "日本" : i % 2 ? "run" : "kitap");
            if (profile === "ja" && !(await recordings.exercise(current.article.querySelector(".play-clip"))).ended)
                throw Error("Playback");
            if (!i) {
                for (const id of ["anki-options", "anki-refresh", "anki-close"]) element(id).click();
            }
            if (count === 1 && !current.preview)
                await until(() => button()?.title === "Save to Anki", "Anki status");
            samples.push(await click("✓"));
        }
        await click("✓");
        if (count > 1) {
            await search("run");
            await until(() => button()?.noteIds?.join() === "31,42", "Existing Anki note");
            await click("✓");
            const before = replies.length;
            for (const word of ["kitap", "run", "resim"]) {
                await search(word);
                button().click();
            }
            language.value = "ja";
            language.dispatchEvent(new Event("change"));
            await until(() => activeProfile === "ja", "Switch");
            await search("日本");
            if (button() || replies.length !== before) throw Error("Queue isolation");
            send("painted", {id:0, elapsed:0, probe:"queued"});
            await until(() => replies.length === before + 3, "Queue drain");
            if (replies.slice(before).some(r => r.error) || statusText.textContent || current.data.text !== "日本")
                throw Error("Stale reply");
        }
        report({samples});
    } catch (error) {
        report({error:String(error)});
    }
})();
