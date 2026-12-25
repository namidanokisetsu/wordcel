"use strict";
function profileAppearance(element) {
    const themes = ["Ink","Paper","Blue Hour","Dark","Light","Dracula"];
    const theme = element("theme"), scale = element("scale");
    for (const name of themes) theme.add(new Option(name,name));
    const managed = document.createElement("style"), custom = document.createElement("style");
    document.head.append(managed,custom);
    return {
        load(value = {}) {
            theme.value = themes.includes(value.theme) ? value.theme : "Dark";
            scale.value = value.scale || 100;
        },
        read() { return {theme:theme.value,scale:Number(scale.value)}; },
        apply([defaults, overrides] = []) {
            if (managed.textContent !== (defaults || "")) managed.textContent = defaults || "";
            if (custom.textContent !== (overrides || "")) custom.textContent = overrides || "";
        }
    };
}
