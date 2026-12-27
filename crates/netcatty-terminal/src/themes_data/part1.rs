use super::TerminalThemeSpec;

pub(super) const THEME_0: TerminalThemeSpec = TerminalThemeSpec {
    id: "netcatty-dark",
    name: "Netcatty Dark",
    is_dark: true,
    background: "#0d1117",
    foreground: "#c9d1d9",
    foreground_intense: None,
    cursor: "#58a6ff",
    selection: "#264f78",
    ansi: [
        "#0d1117", "#ff7b72", "#3fb950", "#d29922",
        "#58a6ff", "#bc8cff", "#39c5cf", "#b1bac4",
        "#6e7681", "#ffa198", "#56d364", "#e3b341",
        "#79c0ff", "#d2a8ff", "#56d4dd", "#f0f6fc",
    ],
};

pub(super) const THEME_1: TerminalThemeSpec = TerminalThemeSpec {
    id: "netcatty-light",
    name: "Netcatty Light",
    is_dark: false,
    background: "#f6f8fa",
    foreground: "#24292f",
    foreground_intense: None,
    cursor: "#0969da",
    selection: "#add6ff",
    ansi: [
        "#24292f", "#cf222e", "#116329", "#9a6700",
        "#0969da", "#8250df", "#0e7574", "#6e7781",
        "#57606a", "#a40e26", "#1a7f37", "#7d4e00",
        "#218bff", "#a475f9", "#0c7875", "#8c959f",
    ],
};

pub(super) const THEME_2: TerminalThemeSpec = TerminalThemeSpec {
    id: "ui-snow",
    name: "Snow",
    is_dark: false,
    background: "#f1f4f8",
    foreground: "#24292f",
    foreground_intense: None,
    cursor: "#0969da",
    selection: "#add6ff",
    ansi: [
        "#24292f", "#cf222e", "#116329", "#9a6700",
        "#0969da", "#8250df", "#0e7574", "#6e7781",
        "#57606a", "#a40e26", "#1a7f37", "#7d4e00",
        "#218bff", "#a475f9", "#0c7875", "#8c959f",
    ],
};

pub(super) const THEME_3: TerminalThemeSpec = TerminalThemeSpec {
    id: "ui-pure-white",
    name: "Pure White",
    is_dark: false,
    background: "#ffffff",
    foreground: "#24292f",
    foreground_intense: None,
    cursor: "#0969da",
    selection: "#add6ff",
    ansi: [
        "#24292f", "#cf222e", "#116329", "#9a6700",
        "#0969da", "#8250df", "#0e7574", "#6e7781",
        "#57606a", "#a40e26", "#1a7f37", "#7d4e00",
        "#218bff", "#a475f9", "#0c7875", "#8c959f",
    ],
};

pub(super) const THEME_4: TerminalThemeSpec = TerminalThemeSpec {
    id: "ui-ivory",
    name: "Ivory",
    is_dark: false,
    background: "#f7f4ed",
    foreground: "#24292f",
    foreground_intense: None,
    cursor: "#b45309",
    selection: "#fde68a",
    ansi: [
        "#24292f", "#cf222e", "#116329", "#9a6700",
        "#0969da", "#8250df", "#0e7574", "#6e7781",
        "#57606a", "#a40e26", "#1a7f37", "#7d4e00",
        "#218bff", "#a475f9", "#0c7875", "#8c959f",
    ],
};

pub(super) const THEME_5: TerminalThemeSpec = TerminalThemeSpec {
    id: "ui-mist",
    name: "Mist",
    is_dark: false,
    background: "#f6f7f9",
    foreground: "#24292f",
    foreground_intense: None,
    cursor: "#0891b2",
    selection: "#a5f3fc",
    ansi: [
        "#24292f", "#cf222e", "#116329", "#9a6700",
        "#0969da", "#8250df", "#0e7574", "#6e7781",
        "#57606a", "#a40e26", "#1a7f37", "#7d4e00",
        "#218bff", "#a475f9", "#0c7875", "#8c959f",
    ],
};

pub(super) const THEME_6: TerminalThemeSpec = TerminalThemeSpec {
    id: "ui-mint",
    name: "Mint",
    is_dark: false,
    background: "#f2f8f5",
    foreground: "#24292f",
    foreground_intense: None,
    cursor: "#059669",
    selection: "#a7f3d0",
    ansi: [
        "#24292f", "#cf222e", "#116329", "#9a6700",
        "#0969da", "#8250df", "#0e7574", "#6e7781",
        "#57606a", "#a40e26", "#1a7f37", "#7d4e00",
        "#218bff", "#a475f9", "#0c7875", "#8c959f",
    ],
};

pub(super) const THEME_7: TerminalThemeSpec = TerminalThemeSpec {
    id: "ui-sand",
    name: "Sand",
    is_dark: false,
    background: "#f4f0eb",
    foreground: "#24292f",
    foreground_intense: None,
    cursor: "#c2410c",
    selection: "#fed7aa",
    ansi: [
        "#24292f", "#cf222e", "#116329", "#9a6700",
        "#0969da", "#8250df", "#0e7574", "#6e7781",
        "#57606a", "#a40e26", "#1a7f37", "#7d4e00",
        "#218bff", "#a475f9", "#0c7875", "#8c959f",
    ],
};

pub(super) const THEME_8: TerminalThemeSpec = TerminalThemeSpec {
    id: "ui-lavender",
    name: "Lavender",
    is_dark: false,
    background: "#f7f5fa",
    foreground: "#24292f",
    foreground_intense: None,
    cursor: "#7c3aed",
    selection: "#ddd6fe",
    ansi: [
        "#24292f", "#cf222e", "#116329", "#9a6700",
        "#0969da", "#8250df", "#0e7574", "#6e7781",
        "#57606a", "#a40e26", "#1a7f37", "#7d4e00",
        "#218bff", "#a475f9", "#0c7875", "#8c959f",
    ],
};

pub(super) const THEME_9: TerminalThemeSpec = TerminalThemeSpec {
    id: "ui-pure-black",
    name: "Pure Black",
    is_dark: true,
    background: "#000000",
    foreground: "#c9d1d9",
    foreground_intense: None,
    cursor: "#58a6ff",
    selection: "#264f78",
    ansi: [
        "#000000", "#ff7b72", "#3fb950", "#d29922",
        "#58a6ff", "#bc8cff", "#39c5cf", "#b1bac4",
        "#6e7681", "#ffa198", "#56d364", "#e3b341",
        "#79c0ff", "#d2a8ff", "#56d4dd", "#f0f6fc",
    ],
};

pub(super) const THEME_10: TerminalThemeSpec = TerminalThemeSpec {
    id: "ui-midnight",
    name: "Midnight",
    is_dark: true,
    background: "#141822",
    foreground: "#c9d1d9",
    foreground_intense: None,
    cursor: "#58a6ff",
    selection: "#264f78",
    ansi: [
        "#141822", "#ff7b72", "#3fb950", "#d29922",
        "#58a6ff", "#bc8cff", "#39c5cf", "#b1bac4",
        "#6e7681", "#ffa198", "#56d364", "#e3b341",
        "#79c0ff", "#d2a8ff", "#56d4dd", "#f0f6fc",
    ],
};

pub(super) const THEME_11: TerminalThemeSpec = TerminalThemeSpec {
    id: "ui-deep-blue",
    name: "Deep Blue",
    is_dark: true,
    background: "#111722",
    foreground: "#c9d1d9",
    foreground_intense: None,
    cursor: "#58a6ff",
    selection: "#264f78",
    ansi: [
        "#111722", "#ff7b72", "#3fb950", "#d29922",
        "#58a6ff", "#bc8cff", "#39c5cf", "#b1bac4",
        "#6e7681", "#ffa198", "#56d364", "#e3b341",
        "#79c0ff", "#d2a8ff", "#56d4dd", "#f0f6fc",
    ],
};

pub(super) const THEME_12: TerminalThemeSpec = TerminalThemeSpec {
    id: "ui-vscode",
    name: "VS Code",
    is_dark: true,
    background: "#1f1f1f",
    foreground: "#cccccc",
    foreground_intense: None,
    cursor: "#aeafad",
    selection: "#264f78",
    ansi: [
        "#1f1f1f", "#f44747", "#6a9955", "#dcdcaa",
        "#569cd6", "#c586c0", "#4ec9b0", "#d4d4d4",
        "#808080", "#f44747", "#6a9955", "#dcdcaa",
        "#569cd6", "#c586c0", "#4ec9b0", "#e5e5e5",
    ],
};

pub(super) const THEME_13: TerminalThemeSpec = TerminalThemeSpec {
    id: "ui-graphite",
    name: "Graphite",
    is_dark: true,
    background: "#1c1e21",
    foreground: "#c9d1d9",
    foreground_intense: None,
    cursor: "#58a6ff",
    selection: "#264f78",
    ansi: [
        "#1c1e21", "#ff7b72", "#3fb950", "#d29922",
        "#58a6ff", "#bc8cff", "#39c5cf", "#b1bac4",
        "#6e7681", "#ffa198", "#56d364", "#e3b341",
        "#79c0ff", "#d2a8ff", "#56d4dd", "#f0f6fc",
    ],
};

pub(super) const THEME_14: TerminalThemeSpec = TerminalThemeSpec {
    id: "ui-obsidian",
    name: "Obsidian",
    is_dark: true,
    background: "#131316",
    foreground: "#c9d1d9",
    foreground_intense: None,
    cursor: "#a78bfa",
    selection: "#3b3175",
    ansi: [
        "#131316", "#ff7b72", "#3fb950", "#d29922",
        "#58a6ff", "#bc8cff", "#39c5cf", "#b1bac4",
        "#6e7681", "#ffa198", "#56d364", "#e3b341",
        "#79c0ff", "#d2a8ff", "#56d4dd", "#f0f6fc",
    ],
};

pub(super) const THEME_15: TerminalThemeSpec = TerminalThemeSpec {
    id: "ui-forest",
    name: "Forest",
    is_dark: true,
    background: "#161d1a",
    foreground: "#c9d1d9",
    foreground_intense: None,
    cursor: "#34d399",
    selection: "#1a4a3a",
    ansi: [
        "#161d1a", "#ff7b72", "#3fb950", "#d29922",
        "#58a6ff", "#bc8cff", "#39c5cf", "#b1bac4",
        "#6e7681", "#ffa198", "#56d364", "#e3b341",
        "#79c0ff", "#d2a8ff", "#56d4dd", "#f0f6fc",
    ],
};

pub(super) const THEME_16: TerminalThemeSpec = TerminalThemeSpec {
    id: "flexoki-dark",
    name: "Flexoki Dark",
    is_dark: true,
    background: "#100F0F",
    foreground: "#CECDC3",
    foreground_intense: None,
    cursor: "#CECDC3",
    selection: "#282726",
    ansi: [
        "#100F0F", "#AF3029", "#66800B", "#AD8301",
        "#205EA6", "#5E409D", "#24837B", "#CECDC3",
        "#282726", "#D14D41", "#879A39", "#D0A215",
        "#4385BE", "#8B7EC8", "#3AA99F", "#FFFCF0",
    ],
};

pub(super) const THEME_17: TerminalThemeSpec = TerminalThemeSpec {
    id: "kanagawa-wave",
    name: "Kanagawa Wave",
    is_dark: true,
    background: "#1F1F28",
    foreground: "#DCD7BA",
    foreground_intense: None,
    cursor: "#C8C093",
    selection: "#2D4F67",
    ansi: [
        "#090618", "#C34043", "#76946A", "#C0A36E",
        "#7E9CD8", "#957FB8", "#6A9589", "#C8C093",
        "#727169", "#E82424", "#98BB6C", "#E6C384",
        "#7FB4CA", "#938AA9", "#7AA89F", "#DCD7BA",
    ],
};

pub(super) const THEME_18: TerminalThemeSpec = TerminalThemeSpec {
    id: "kanagawa-dragon",
    name: "Kanagawa Dragon",
    is_dark: true,
    background: "#181616",
    foreground: "#c5c9c5",
    foreground_intense: None,
    cursor: "#c8c093",
    selection: "#2d4f67",
    ansi: [
        "#0d0c0c", "#c4746e", "#8a9a7b", "#c4b28a",
        "#8ba4b0", "#a292a3", "#8ea4a2", "#c5c9c5",
        "#a6a69c", "#e46876", "#87a987", "#e6c384",
        "#7fb4ca", "#938aa9", "#7aa89f", "#c5c9c5",
    ],
};

pub(super) const THEME_19: TerminalThemeSpec = TerminalThemeSpec {
    id: "hacker-green",
    name: "Hacker Green",
    is_dark: true,
    background: "#0d0208",
    foreground: "#00ff41",
    foreground_intense: None,
    cursor: "#00ff41",
    selection: "#003b00",
    ansi: [
        "#000000", "#ff0000", "#00ff41", "#008F11",
        "#005F00", "#00ff41", "#00ff41", "#00ff41",
        "#001100", "#ff0000", "#00ff41", "#00ff41",
        "#00ff41", "#00ff41", "#00ff41", "#ccffcc",
    ],
};

pub(super) const THEME_20: TerminalThemeSpec = TerminalThemeSpec {
    id: "hacker-blue",
    name: "Hacker Blue",
    is_dark: true,
    background: "#050a14",
    foreground: "#00aaff",
    foreground_intense: None,
    cursor: "#00aaff",
    selection: "#002a4d",
    ansi: [
        "#000000", "#ff3333", "#33ff33", "#ffff33",
        "#00aaff", "#ff33ff", "#33ffff", "#ffffff",
        "#333333", "#ff6666", "#66ff66", "#ffff66",
        "#66ccff", "#ff66ff", "#66ffff", "#ffffff",
    ],
};

pub(super) const THEME_21: TerminalThemeSpec = TerminalThemeSpec {
    id: "night-owl",
    name: "Night Owl",
    is_dark: true,
    background: "#011627",
    foreground: "#d6deeb",
    foreground_intense: None,
    cursor: "#80a4c2",
    selection: "#1d3b53",
    ansi: [
        "#011627", "#ef5350", "#22da6e", "#addb67",
        "#82aaff", "#c792ea", "#21c7a8", "#ffffff",
        "#575656", "#ef5350", "#22da6e", "#ffeb95",
        "#82aaff", "#c792ea", "#7fdbca", "#ffffff",
    ],
};

pub(super) const THEME_22: TerminalThemeSpec = TerminalThemeSpec {
    id: "aura",
    name: "Aura",
    is_dark: true,
    background: "#15141b",
    foreground: "#eae8f5",
    foreground_intense: None,
    cursor: "#a594fd",
    selection: "#332e55",
    ansi: [
        "#15141b", "#f72585", "#00d9ff", "#f7e025",
        "#a594fd", "#f72585", "#00d9ff", "#eae8f5",
        "#433f5f", "#f72585", "#00d9ff", "#f7e025",
        "#a594fd", "#f72585", "#00d9ff", "#eae8f5",
    ],
};

pub(super) const THEME_23: TerminalThemeSpec = TerminalThemeSpec {
    id: "rose-pine",
    name: "Rose Pine",
    is_dark: true,
    background: "#191724",
    foreground: "#e0def4",
    foreground_intense: None,
    cursor: "#f6c6dc",
    selection: "#403d52",
    ansi: [
        "#191724", "#eb6f92", "#31748f", "#f6c177",
        "#9ccfd8", "#c4a7e7", "#ebbcba", "#e0def4",
        "#555169", "#eb6f92", "#31748f", "#f6c177",
        "#9ccfd8", "#c4a7e7", "#ebbcba", "#e0def4",
    ],
};

pub(super) const THEME_24: TerminalThemeSpec = TerminalThemeSpec {
    id: "rose-pine-moon",
    name: "Rose Pine Moon",
    is_dark: true,
    background: "#232136",
    foreground: "#e0def4",
    foreground_intense: None,
    cursor: "#f6c6dc",
    selection: "#44415a",
    ansi: [
        "#232136", "#eb6f92", "#3e8fb0", "#f6c177",
        "#9ccfd8", "#c4a7e7", "#ea9a97", "#e0def4",
        "#6e6a86", "#eb6f92", "#3e8fb0", "#f6c177",
        "#9ccfd8", "#c4a7e7", "#ea9a97", "#e0def4",
    ],
};

pub(super) const THEME_25: TerminalThemeSpec = TerminalThemeSpec {
    id: "rose-pine-dawn",
    name: "Rose Pine Dawn",
    is_dark: false,
    background: "#faf4ed",
    foreground: "#575279",
    foreground_intense: None,
    cursor: "#d7828d",
    selection: "#f2e9e1",
    ansi: [
        "#555169", "#b4637a", "#286983", "#d7af70",
        "#56949f", "#907aa9", "#ea9d34", "#faf4ed",
        "#9893a5", "#b4637a", "#286983", "#d7af70",
        "#56949f", "#907aa9", "#ea9d34", "#575279",
    ],
};

pub(super) const THEME_26: TerminalThemeSpec = TerminalThemeSpec {
    id: "cobalt2",
    name: "Cobalt2",
    is_dark: true,
    background: "#132738",
    foreground: "#ffffff",
    foreground_intense: None,
    cursor: "#ffffff",
    selection: "#1e3c41",
    ansi: [
        "#000000", "#ff5d38", "#3ad900", "#ffb402",
        "#0088ff", "#bc3fbc", "#00d0d0", "#d0d0d0",
        "#808080", "#ff8070", "#66ff00", "#ffeb3b",
        "#5ba3ff", "#ff4eff", "#5ce8e8", "#ffffff",
    ],
};

pub(super) const THEME_27: TerminalThemeSpec = TerminalThemeSpec {
    id: "octocat-dark",
    name: "Octocat Dark",
    is_dark: true,
    background: "#0d1117",
    foreground: "#c9d1d9",
    foreground_intense: None,
    cursor: "#58a6ff",
    selection: "#30363d",
    ansi: [
        "#0d1117", "#f85149", "#3fb950", "#d29922",
        "#58a6ff", "#bc8ef4", "#39c5cf", "#c9d1d9",
        "#30363d", "#f85149", "#3fb950", "#d29922",
        "#58a6ff", "#bc8ef4", "#39c5cf", "#c9d1d9",
    ],
};

pub(super) const THEME_28: TerminalThemeSpec = TerminalThemeSpec {
    id: "octocat-light",
    name: "Octocat Light",
    is_dark: false,
    background: "#ffffff",
    foreground: "#24292f",
    foreground_intense: None,
    cursor: "#0969da",
    selection: "#e1e9f0",
    ansi: [
        "#24292f", "#cf222e", "#1a7f37", "#9e6a03",
        "#0969da", "#8250df", "#0884d9", "#ffffff",
        "#57606a", "#d1242f", "#238636", "#b08900",
        "#388bfd", "#a371f7", "#56c2e6", "#ffffff",
    ],
};

pub(super) const THEME_29: TerminalThemeSpec = TerminalThemeSpec {
    id: "ayu-dark",
    name: "Ayu Dark",
    is_dark: true,
    background: "#0f1419",
    foreground: "#e6e1cf",
    foreground_intense: None,
    cursor: "#ffee99",
    selection: "#1f2430",
    ansi: [
        "#000000", "#ff3333", "#86b300", "#ffb454",
        "#36a3d9", "#f07178", "#95e1d3", "#ffffff",
        "#323232", "#ff6565", "#b8e536", "#ffc66d",
        "#55b4d4", "#ff8888", "#95e1d3", "#ffffff",
    ],
};

pub(super) const THEME_30: TerminalThemeSpec = TerminalThemeSpec {
    id: "ayu-light",
    name: "Ayu Light",
    is_dark: false,
    background: "#fafafa",
    foreground: "#5c6773",
    foreground_intense: None,
    cursor: "#ffb454",
    selection: "#f0eee4",
    ansi: [
        "#000000", "#ff3333", "#86b300", "#ffb454",
        "#36a3d9", "#f07178", "#4dbf99", "#ffffff",
        "#949494", "#ff6565", "#b8e536", "#ffc66d",
        "#55b4d4", "#ff8888", "#4dbf99", "#ffffff",
    ],
};

pub(super) const THEME_31: TerminalThemeSpec = TerminalThemeSpec {
    id: "cyberpunk",
    name: "Cyberpunk",
    is_dark: true,
    background: "#0d0221",
    foreground: "#ff006e",
    foreground_intense: None,
    cursor: "#ffbe0b",
    selection: "#3a0ca3",
    ansi: [
        "#0d0221", "#ff006e", "#8338ec", "#ffbe0b",
        "#3a86ff", "#ff006e", "#06ffa5", "#ffffff",
        "#6c5b7b", "#ff006e", "#8338ec", "#ffbe0b",
        "#3a86ff", "#ff006e", "#06ffa5", "#ffffff",
    ],
};

pub(super) const THEME_32: TerminalThemeSpec = TerminalThemeSpec {
    id: "cyberpunk-scarlet",
    name: "Cyberpunk Scarlet",
    is_dark: true,
    background: "#0d0221",
    foreground: "#ff0050",
    foreground_intense: None,
    cursor: "#ff0050",
    selection: "#3a0ca3",
    ansi: [
        "#0d0221", "#ff0050", "#ff0050", "#ff0050",
        "#3a86ff", "#ff0050", "#06ffa5", "#ffffff",
        "#6c5b7b", "#ff0050", "#ff0050", "#ff0050",
        "#3a86ff", "#ff0050", "#06ffa5", "#ffffff",
    ],
};

pub(super) const THEME_33: TerminalThemeSpec = TerminalThemeSpec {
    id: "romania-night",
    name: "Romania Night",
    is_dark: true,
    background: "#1e1b32",
    foreground: "#e0b5ff",
    foreground_intense: None,
    cursor: "#a78bfa",
    selection: "#3d2e5e",
    ansi: [
        "#0d0a1a", "#d96880", "#7ac67c", "#d4b896",
        "#7ca3d4", "#a58cd6", "#90bfe4", "#e0b5ff",
        "#6b5b7f", "#d96880", "#7ac67c", "#d4b896",
        "#7ca3d4", "#a58cd6", "#90bfe4", "#e0b5ff",
    ],
};

pub(super) const THEME_34: TerminalThemeSpec = TerminalThemeSpec {
    id: "romania-day",
    name: "Romania Day",
    is_dark: false,
    background: "#fdf3f7",
    foreground: "#5e4c6f",
    foreground_intense: None,
    cursor: "#a78bfa",
    selection: "#e8d4f0",
    ansi: [
        "#1e1b32", "#a73a5e", "#4a7c4e", "#a38060",
        "#4a6fa5", "#6b5b7f", "#4a7fb2", "#f5e0f0",
        "#8b7c9f", "#c75880", "#5a9c5e", "#c49878",
        "#5a8fb5", "#8b7b9f", "#5a8fb5", "#5e4c6f",
    ],
};

pub(super) const THEME_35: TerminalThemeSpec = TerminalThemeSpec {
    id: "aubergine",
    name: "Aubergine",
    is_dark: true,
    background: "#2d1b3d",
    foreground: "#d4a5d4",
    foreground_intense: None,
    cursor: "#ff8ccc",
    selection: "#5d3b6d",
    ansi: [
        "#1a0f2e", "#d46a6a", "#8fb06d", "#d4a574",
        "#6d99d4", "#9d7eca", "#7ecad4", "#d4a5d4",
        "#5d3b6d", "#ff8888", "#9fc66d", "#ffc585",
        "#8db5ff", "#c9a5ff", "#a5e6ff", "#ffd4ff",
    ],
};

pub(super) const THEME_36: TerminalThemeSpec = TerminalThemeSpec {
    id: "peach-fresh",
    name: "Peach Fresh",
    is_dark: false,
    background: "#fef5ed",
    foreground: "#5d4037",
    foreground_intense: None,
    cursor: "#ff8a65",
    selection: "#ffe0b2",
    ansi: [
        "#2c2416", "#d84315", "#558b2f", "#f57f17",
        "#01579b", "#6a1b9a", "#00838f", "#f5deb3",
        "#8d6e63", "#ff7043", "#7cb342", "#fbc02d",
        "#0277bd", "#8e24aa", "#00acc1", "#ffccbc",
    ],
};

pub(super) const THEME_37: TerminalThemeSpec = TerminalThemeSpec {
    id: "1984-dark",
    name: "1984 Dark",
    is_dark: true,
    background: "#0c1014",
    foreground: "#d4d4d4",
    foreground_intense: None,
    cursor: "#8fb5d9",
    selection: "#1b2d42",
    ansi: [
        "#000000", "#d71920", "#00a600", "#a6a614",
        "#2e7de8", "#8e35ef", "#5ebdab", "#d4d4d4",
        "#666666", "#ff6565", "#66ff66", "#ffff66",
        "#6699ff", "#ff99ff", "#99ffff", "#ffffff",
    ],
};

pub(super) const THEME_38: TerminalThemeSpec = TerminalThemeSpec {
    id: "1984-light",
    name: "1984 Light",
    is_dark: false,
    background: "#ffffff",
    foreground: "#3d3d3d",
    foreground_intense: None,
    cursor: "#333333",
    selection: "#e8e8e8",
    ansi: [
        "#000000", "#d71920", "#00a600", "#a6a614",
        "#2e7de8", "#8e35ef", "#5ebdab", "#ffffff",
        "#999999", "#ff6565", "#66ff66", "#ffff66",
        "#6699ff", "#ff99ff", "#99ffff", "#ffffff",
    ],
};

pub(super) const THEME_39: TerminalThemeSpec = TerminalThemeSpec {
    id: "winter-night",
    name: "Winter Night",
    is_dark: true,
    background: "#0d1117",
    foreground: "#c9d1d9",
    foreground_intense: None,
    cursor: "#79c0ff",
    selection: "#1f6feb",
    ansi: [
        "#0d1117", "#f85149", "#3fb950", "#d29922",
        "#79c0ff", "#bc8ef4", "#39c5cf", "#c9d1d9",
        "#30363d", "#f85149", "#3fb950", "#d29922",
        "#79c0ff", "#bc8ef4", "#39c5cf", "#c9d1d9",
    ],
};

pub(super) const THEME_40: TerminalThemeSpec = TerminalThemeSpec {
    id: "winter-day",
    name: "Winter Day",
    is_dark: false,
    background: "#ffffff",
    foreground: "#24292f",
    foreground_intense: None,
    cursor: "#0969da",
    selection: "#e1e9f0",
    ansi: [
        "#24292f", "#cf222e", "#1a7f37", "#9e6a03",
        "#0969da", "#8250df", "#0884d9", "#ffffff",
        "#57606a", "#d1242f", "#238636", "#b08900",
        "#388bfd", "#a371f7", "#56c2e6", "#ffffff",
    ],
};

pub(super) const THEME_41: TerminalThemeSpec = TerminalThemeSpec {
    id: "tokyo-night",
    name: "Tokyo Night",
    is_dark: true,
    background: "#1a1b26",
    foreground: "#c0caf5",
    foreground_intense: None,
    cursor: "#7dcfff",
    selection: "#3c5870",
    ansi: [
        "#15161e", "#f7768e", "#9ece6a", "#e0af68",
        "#7aa2f7", "#bb9af7", "#7dcfff", "#a9b1d6",
        "#414868", "#f7768e", "#9ece6a", "#e0af68",
        "#7aa2f7", "#bb9af7", "#7dcfff", "#c0caf5",
    ],
};

pub(super) const THEME_42: TerminalThemeSpec = TerminalThemeSpec {
    id: "tokyo-day",
    name: "Tokyo Day",
    is_dark: false,
    background: "#ffffff",
    foreground: "#3760bf",
    foreground_intense: None,
    cursor: "#188092",
    selection: "#e5e1ed",
    ansi: [
        "#1f2335", "#f52a65", "#587539", "#8e8a2b",
        "#188092", "#8c6cb8", "#007197", "#ffffff",
        "#9699a3", "#f52a65", "#587539", "#8e8a2b",
        "#188092", "#8c6cb8", "#007197", "#3760bf",
    ],
};

pub(super) const THEME_43: TerminalThemeSpec = TerminalThemeSpec {
    id: "catppuccin-latte",
    name: "Catppuccin Latte",
    is_dark: false,
    background: "#eff1f5",
    foreground: "#4c4f69",
    foreground_intense: None,
    cursor: "#dc8744",
    selection: "#e6e9ef",
    ansi: [
        "#5c5f77", "#d20f39", "#40a02b", "#df8e1d",
        "#1e66f5", "#ea76cb", "#04a5e5", "#eff1f5",
        "#6c6f85", "#d20f39", "#40a02b", "#df8e1d",
        "#1e66f5", "#ea76cb", "#04a5e5", "#bcc0cc",
    ],
};

pub(super) const THEME_44: TerminalThemeSpec = TerminalThemeSpec {
    id: "catppuccin-mocha",
    name: "Catppuccin Mocha",
    is_dark: true,
    background: "#1e1e2e",
    foreground: "#cdd6f4",
    foreground_intense: None,
    cursor: "#f5e0dc",
    selection: "#313244",
    ansi: [
        "#45475a", "#f38ba8", "#a6e3a1", "#f9e2af",
        "#89b4fa", "#f5c2de", "#94e2d5", "#cdd6f4",
        "#585b70", "#f38ba8", "#a6e3a1", "#f9e2af",
        "#89b4fa", "#f5c2de", "#94e2d5", "#cdd6f4",
    ],
};

pub(super) const THEME_45: TerminalThemeSpec = TerminalThemeSpec {
    id: "diwali",
    name: "Diwali",
    is_dark: true,
    background: "#10100f",
    foreground: "#e0e0e0",
    foreground_intense: None,
    cursor: "#ffb627",
    selection: "#33332d",
    ansi: [
        "#1a1a1a", "#d30102", "#2e8c00", "#d4af37",
        "#01a0e4", "#ff00ff", "#00ffff", "#e0e0e0",
        "#666666", "#ff3333", "#33ff33", "#ffff33",
        "#3399ff", "#ff33ff", "#33ffff", "#ffffff",
    ],
};

pub(super) const THEME_46: TerminalThemeSpec = TerminalThemeSpec {
    id: "movember",
    name: "Movember",
    is_dark: true,
    background: "#2d1b00",
    foreground: "#d4a574",
    foreground_intense: None,
    cursor: "#d4a574",
    selection: "#5d3b1a",
    ansi: [
        "#1a0f00", "#c85a54", "#9fb154", "#d4a574",
        "#8fa3b9", "#a18a8e", "#9a8f7f", "#d4a574",
        "#8d6e63", "#d87566", "#b5d376", "#ffc77d",
        "#9fb154", "#c5949e", "#a5a0a0", "#ffffff",
    ],
};

pub(super) const THEME_47: TerminalThemeSpec = TerminalThemeSpec {
    id: "atom-one-dark",
    name: "Atom One Dark",
    is_dark: true,
    background: "#282c34",
    foreground: "#abb2bf",
    foreground_intense: None,
    cursor: "#528b8b",
    selection: "#3e4451",
    ansi: [
        "#1e1e1e", "#e06c75", "#98c379", "#d19a66",
        "#61afef", "#c678dd", "#56b6c2", "#abb2bf",
        "#5c6370", "#e06c75", "#98c379", "#d19a66",
        "#61afef", "#c678dd", "#56b6c2", "#ffffff",
    ],
};

pub(super) const THEME_48: TerminalThemeSpec = TerminalThemeSpec {
    id: "atom-one-light",
    name: "Atom One Light",
    is_dark: false,
    background: "#fafafa",
    foreground: "#383a42",
    foreground_intense: None,
    cursor: "#4078f2",
    selection: "#e5ebf1",
    ansi: [
        "#383a42", "#e45649", "#50a14f", "#c18401",
        "#4078f2", "#a626a4", "#0184bc", "#fafafa",
        "#a0a1a7", "#e45649", "#50a14f", "#c18401",
        "#4078f2", "#a626a4", "#0184bc", "#383a42",
    ],
};

pub(super) const THEME_49: TerminalThemeSpec = TerminalThemeSpec {
    id: "halloween",
    name: "Halloween",
    is_dark: true,
    background: "#3d1f33",
    foreground: "#f6d5a8",
    foreground_intense: None,
    cursor: "#ff6600",
    selection: "#6d3f5f",
    ansi: [
        "#1a0f33", "#ff3300", "#ffcc00", "#ff9900",
        "#6600cc", "#ff0066", "#00ffcc", "#f6d5a8",
        "#8b5a7d", "#ff6633", "#ffff33", "#ffcc33",
        "#9933ff", "#ff33cc", "#33ffff", "#ffffff",
    ],
};

