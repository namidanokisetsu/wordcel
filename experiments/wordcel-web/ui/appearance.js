"use strict";
function profileAppearance(element) {
    const themes = {"Dark": ["#000000", "#FFFFFF", "#FFFFFF", "#B8B8B8"], "Tokyo Night": ["#0B0E18", "#E4E9FF", "#82AAFF", "#86E1FC"], "Dracula": ["#100D17", "#F8F8F2", "#FF92D0", "#C8ACFF"], "EVA": ["#1C102D", "#F4F1FF", "#B8FF3D", "#C09AFF"], "Light": ["#FFFFFF", "#202020", "#202020", "#606060"], "Custom": []};
    const theme = element("theme"), font = element("font");
    const sizes = [element("scale"), ...element("font-sizes").querySelectorAll("input")];
    const slider = element("scale-range"), scale = element("scale");
    slider.oninput = () => scale.value = slider.value;
    scale.oninput = () => slider.value = scale.value;
    const colors = [...element("custom-colors").querySelectorAll("input")];
    const family = {"Noto Sans":"Wordcel","Noto Sans JP":"Japanese","Noto Naskh Arabic":"Arabic"};
    for (const name of Object.keys(themes)) theme.add(new Option(name,name));
    theme.onchange = () => element("custom-colors").hidden = theme.value !== "Custom";
    function scaled(value, scale) {
        const pixels = value * scale / 100;
        return (pixels % 1 === .5 && Math.floor(pixels) % 2 === 0 ? Math.floor(pixels) : Math.round(pixels)) + "px";
    }
    function bounded(input, value) {
        return Math.max(+input.min, Math.min(+input.max, Math.round(value || +input.defaultValue)));
    }
    let previous;
    return {
        load(value = {}) {
            theme.value = Object.hasOwn(themes,value.theme) ? value.theme : "Dark";
            theme.onchange();
            font.value = value.font || "";
            sizes.forEach(input => input.value = bounded(input,value[input.id]));
            slider.value = scale.value;
            colors.forEach((input,i) => input.value = value.custom?.[i] || themes.Dark[i]);
        },
        read() {
            const values = sizes.map(input => [input.id,bounded(input,input.valueAsNumber)]);
            return {...Object.fromEntries(values), theme:theme.value, font:font.value.trim(), custom:colors.map(input => input.value)};
        },
        apply(value = {}) {
            const state = JSON.stringify(value);
            if (previous === state) return;
            previous = state;
            const root = document.documentElement.style;
            const palette = value.theme === "Custom" ? value.custom : themes[value.theme];
            const valid = Array.isArray(palette) && palette.length === 4 && palette.every(color => /^#[0-9a-f]{6}$/i.test(color));
            const chosen = valid ? palette : themes.Dark;
            ["background","foreground","headword","reading"].forEach((key,i) => root.setProperty("--" + key,chosen[i]));
            root.colorScheme = chosen[0].toLowerCase() === "#ffffff" ? "light" : "dark";
            const scale = bounded(element("scale"),value.scale);
            for (const input of sizes) {
                if (input.id === "scale") continue;
                const size = bounded(input, value[input.id]);
                const name = input.id.replace("Size","-size");
                root.setProperty("--" + name, input.id === "ruby" ? size + "%" : scaled(size,scale));
            }
            if (value.font) root.setProperty("--font", CSS.escape(Object.hasOwn(family,value.font) ? family[value.font] : value.font));
            else root.removeProperty("--font");
        }
    };
}
