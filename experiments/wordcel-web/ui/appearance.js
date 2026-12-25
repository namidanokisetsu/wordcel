"use strict";
function profileAppearance(element) {
    const themes = ["Dark","Light"];
    const theme = element("theme"), scale = element("scale");
    for (const name of themes) theme.add(new Option(name === "Dark" ? "Dark Blue" : name,name));
    const managed = document.createElement("style"), custom = document.createElement("style");
    document.head.append(managed,custom);
    return {
        load(value = {}) {
            theme.value = ["Light","Paper"].includes(value.theme) ? "Light" : "Dark";
            scale.value = value.scale || 100;
        },
        read() { return {theme:theme.value,scale:Number(scale.value)}; },
        apply([defaults, overrides] = []) {
            if (managed.textContent !== (defaults || "")) managed.textContent = defaults || "";
            if (custom.textContent !== (overrides || "")) custom.textContent = overrides || "";
        }
    };
}
