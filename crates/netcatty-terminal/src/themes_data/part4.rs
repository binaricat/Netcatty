use super::TerminalThemeSpec;

pub(super) const THEME_150: TerminalThemeSpec = TerminalThemeSpec {
    id: "system-soft-color-dark",
    name: "Soft Color Dark",
    is_dark: true,
    background: "#252525",
    foreground: "#e6fff3",
    foreground_intense: None,
    cursor: "#e5e510",
    selection: "#66661e",
    ansi: [
        "#000000", "#cd3131", "#0dbc79", "#e5e510",
        "#2472c8", "#bc3fbc", "#11a8cd", "#e5e5e5",
        "#666666", "#f14c4c", "#23d18b", "#f5f543",
        "#3b8eea", "#d670d6", "#29b8db", "#e5e5e5",
    ],
};

pub(super) const THEME_151: TerminalThemeSpec = TerminalThemeSpec {
    id: "system-tearout-light",
    name: "Tearout Light",
    is_dark: false,
    background: "#e5ede0",
    foreground: "#262923",
    foreground_intense: None,
    cursor: "#785038",
    selection: "#cbc7b8",
    ansi: [
        "#3c2818", "#905048", "#505038", "#305028",
        "#705038", "#785038", "#706048", "#503820",
        "#503428", "#905048", "#505038", "#305028",
        "#705038", "#785038", "#706048", "#503820",
    ],
};

pub(super) const THEME_152: TerminalThemeSpec = TerminalThemeSpec {
    id: "system-tearout-dark",
    name: "Tearout Dark",
    is_dark: true,
    background: "#34392d",
    foreground: "#f4d2ae",
    foreground_intense: None,
    cursor: "#d7c483",
    selection: "#6b684a",
    ansi: [
        "#685742", "#cc967b", "#97976d", "#6c9861",
        "#b5955e", "#c9a554", "#d7c483", "#b5955e",
        "#74634e", "#cc967b", "#97976d", "#6c9861",
        "#b5955e", "#c9a554", "#d7c483", "#b5955e",
    ],
};

pub(super) const THEME_153: TerminalThemeSpec = TerminalThemeSpec {
    id: "system-tokyo-night-light",
    name: "Tokyo Night Light",
    is_dark: false,
    background: "#e1e2e7",
    foreground: "#3760bf",
    foreground_intense: None,
    cursor: "#007197",
    selection: "#abc7d4",
    ansi: [
        "#e9e9ed", "#f52a65", "#587539", "#8c6c3e",
        "#2e7de9", "#9854f1", "#007197", "#6172b0",
        "#a1a6c5", "#f52a65", "#587539", "#8c6c3e",
        "#2e7de9", "#9854f1", "#007197", "#3760bf",
    ],
};

pub(super) const THEME_154: TerminalThemeSpec = TerminalThemeSpec {
    id: "system-tokyo-night-dark",
    name: "Tokyo Night Dark",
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

pub(super) const THEME_155: TerminalThemeSpec = TerminalThemeSpec {
    id: "system-tomorrow-night-eighties-light",
    name: "Tomorrow Night Eighties Light",
    is_dark: false,
    background: "#ffffff",
    foreground: "#4d4d4c",
    foreground_intense: None,
    cursor: "#718c00",
    selection: "#dde3c2",
    ansi: [
        "#1d1f21", "#c82829", "#718c00", "#eab700",
        "#4271ae", "#8959a8", "#3e999f", "#c5c8c6",
        "#969896", "#cc6666", "#b5bd68", "#f0c674",
        "#81a2be", "#b294bb", "#8abeb7", "#ffffff",
    ],
};

pub(super) const THEME_156: TerminalThemeSpec = TerminalThemeSpec {
    id: "system-tomorrow-night-eighties-dark",
    name: "Tomorrow Night Eighties Dark",
    is_dark: true,
    background: "#2d2d2d",
    foreground: "#cccccc",
    foreground_intense: None,
    cursor: "#ffcc66",
    selection: "#746340",
    ansi: [
        "#000000", "#f2777a", "#99cc99", "#ffcc66",
        "#6699cc", "#cc99cc", "#66cccc", "#d3d3d3",
        "#999999", "#f2777a", "#99cc99", "#ffcc66",
        "#6699cc", "#cc99cc", "#66cccc", "#ffffff",
    ],
};

pub(super) const THEME_157: TerminalThemeSpec = TerminalThemeSpec {
    id: "system-vaporizer-turquoise-light",
    name: "Vaporizer Turquoise Light",
    is_dark: false,
    background: "#f3f3f3",
    foreground: "#1a4818",
    foreground_intense: None,
    cursor: "#bc05bc",
    selection: "#e6bae6",
    ansi: [
        "#000000", "#cd3131", "#00bc64", "#949800",
        "#5f9fe6", "#bc05bc", "#0598bc", "#555555",
        "#666666", "#cd3131", "#00bc64", "#b5ba00",
        "#3f75b0", "#bc05bc", "#0598bc", "#a5a5a5",
    ],
};

pub(super) const THEME_158: TerminalThemeSpec = TerminalThemeSpec {
    id: "system-vaporizer-turquoise-dark",
    name: "Vaporizer Turquoise Dark",
    is_dark: true,
    background: "#191919",
    foreground: "#9bc793",
    foreground_intense: None,
    cursor: "#00bc64",
    selection: "#115033",
    ansi: [
        "#000000", "#cd3131", "#00bc64", "#949800",
        "#5f9fe6", "#bc05bc", "#0598bc", "#555555",
        "#666666", "#cd3131", "#00bc64", "#b5ba00",
        "#3f75b0", "#bc05bc", "#0598bc", "#a5a5a5",
    ],
};

pub(super) const THEME_159: TerminalThemeSpec = TerminalThemeSpec {
    id: "system-xotopio-light",
    name: "Xotopio Light",
    is_dark: false,
    background: "#f7f5f4",
    foreground: "#212121",
    foreground_intense: None,
    cursor: "#d6438a",
    selection: "#efcadb",
    ansi: [
        "#403f53", "#de3d3b", "#3f987f", "#c9bd62",
        "#5885a5", "#d6438a", "#2aa298", "#f0f0f0",
        "#403f53", "#de3d3b", "#08916a", "#daaa01",
        "#288ed7", "#ba5887", "#2aa298", "#f0f0f0",
    ],
};

pub(super) const THEME_160: TerminalThemeSpec = TerminalThemeSpec {
    id: "system-xotopio-dark",
    name: "Xotopio Dark",
    is_dark: true,
    background: "#040616",
    foreground: "#ffffff",
    foreground_intense: None,
    cursor: "#54d4ff",
    selection: "#1f4c65",
    ansi: [
        "#3a3a3a", "#f90086", "#44b6fc", "#fff900",
        "#54d4ff", "#f90086", "#54d4ff", "#ffffff",
        "#3a3a3a", "#f90086", "#44b6fc", "#fff900",
        "#54d4ff", "#f90086", "#54d4ff", "#ffffff",
    ],
};

pub(super) const THEME_161: TerminalThemeSpec = TerminalThemeSpec {
    id: "system-yuttari-light",
    name: "Yuttari Light",
    is_dark: false,
    background: "#ffedf4",
    foreground: "#4a3c42",
    foreground_intense: None,
    cursor: "#7a8bb8",
    selection: "#dfd5e6",
    ansi: [
        "#3a2e34", "#b85e5e", "#7a9b7a", "#c2a875",
        "#7a8bb8", "#a67ba6", "#7bb8b8", "#b0a4aa",
        "#6b5c62", "#d47979", "#8fb58f", "#c4a570",
        "#8fa5d4", "#c299c2", "#70b0b0", "#e0d0d8",
    ],
};

pub(super) const THEME_162: TerminalThemeSpec = TerminalThemeSpec {
    id: "system-yuttari-dark",
    name: "Yuttari Dark",
    is_dark: true,
    background: "#1e181c",
    foreground: "#ffedf4",
    foreground_intense: None,
    cursor: "#ccb07e",
    selection: "#594c3d",
    ansi: [
        "#2e262a", "#c06868", "#82a682", "#ccb07e",
        "#8494c0", "#b085b0", "#82c0c0", "#d4c8ce",
        "#4a3e44", "#e08a8a", "#9cc49c", "#e6cda6",
        "#a0b4de", "#cda6cd", "#a6dede", "#ffedf4",
    ],
};

pub(super) const THEME_163: TerminalThemeSpec = TerminalThemeSpec {
    id: "system-zenbones-rosebones-light",
    name: "Zenbones Rosebones Light",
    is_dark: false,
    background: "#fbf6f0",
    foreground: "#724341",
    foreground_intense: None,
    cursor: "#ec9d33",
    selection: "#f7e1c3",
    ansi: [
        "#fbf6f0", "#b5637a", "#286a84", "#ec9d33",
        "#5795a0", "#917ba9", "#5795a0", "#724341",
        "#e8c48b", "#a54a66", "#1c5970", "#c68223",
        "#407d88", "#855aac", "#407d88", "#a4635f",
    ],
};

pub(super) const THEME_164: TerminalThemeSpec = TerminalThemeSpec {
    id: "system-zenbones-rosebones-dark",
    name: "Zenbones Rosebones Dark",
    is_dark: true,
    background: "#1a1825",
    foreground: "#e1d4d4",
    foreground_intense: None,
    cursor: "#f6c074",
    selection: "#655140",
    ansi: [
        "#1a1825", "#eb7193", "#317490", "#f6c074",
        "#9ccfd8", "#c4a7e7", "#9ccfd8", "#e1d4d4",
        "#3a3651", "#f289a4", "#358daf", "#f9ca8e",
        "#94dae6", "#ceb3ef", "#94dae6", "#bf9b99",
    ],
};

pub(super) const THEME_165: TerminalThemeSpec = TerminalThemeSpec {
    id: "system-zhxo-red-light",
    name: "Zhxo'red Light",
    is_dark: false,
    background: "#fff6f0",
    foreground: "#777790",
    foreground_intense: None,
    cursor: "#a313d7",
    selection: "#e9c0ea",
    ansi: [
        "#131313", "#c43d3d", "#00bc6d", "#cf9e0d",
        "#1f5fa5", "#a313d7", "#1fa1c0", "#585858",
        "#303030", "#ea5959", "#29d18a", "#e6ba38",
        "#4181c7", "#c421ff", "#34d0f5", "#949494",
    ],
};

pub(super) const THEME_166: TerminalThemeSpec = TerminalThemeSpec {
    id: "system-zhxo-red-dark",
    name: "Zhxo'red Dark",
    is_dark: true,
    background: "#1a1a1d",
    foreground: "#ababab",
    foreground_intense: None,
    cursor: "#10ccd5",
    selection: "#17575c",
    ansi: [
        "#3b3b3b", "#e03c3c", "#22cd8b", "#eec051",
        "#668be2", "#a34bb0", "#10ccd5", "#cbcbcb",
        "#66676f", "#f08359", "#3fe6a3", "#fbfb7b",
        "#81a6fd", "#c970d6", "#4deaea", "#ffffff",
    ],
};

pub(super) const THEME_167: TerminalThemeSpec = TerminalThemeSpec {
    id: "basic",
    name: "Basic",
    is_dark: false,
    background: "#ffffff",
    foreground: "#000000",
    foreground_intense: None,
    cursor: "#000000",
    selection: "#e8e8e8",
    ansi: [
        "#000000", "#990000", "#009900", "#999900",
        "#000099", "#990099", "#009999", "#ffffff",
        "#666666", "#ff0000", "#00ff00", "#ffff00",
        "#0000ff", "#ff00ff", "#00ffff", "#ffffff",
    ],
};

pub(super) const THEME_168: TerminalThemeSpec = TerminalThemeSpec {
    id: "homebrew",
    name: "Homebrew",
    is_dark: true,
    background: "#000000",
    foreground: "#00ff00",
    foreground_intense: None,
    cursor: "#00a6b2",
    selection: "#00383d",
    ansi: [
        "#000000", "#990000", "#00a600", "#999900",
        "#4d72ff", "#b200b2", "#00a6b2", "#bfbfbf",
        "#666666", "#e50000", "#00d900", "#e5e500",
        "#5a7aff", "#e500e5", "#00e5e5", "#e5e5e5",
    ],
};

pub(super) const THEME_169: TerminalThemeSpec = TerminalThemeSpec {
    id: "grass",
    name: "Grass",
    is_dark: false,
    background: "#a4e400",
    foreground: "#333333",
    foreground_intense: None,
    cursor: "#333333",
    selection: "#ccff00",
    ansi: [
        "#000000", "#cc0000", "#00cc00", "#ffff00",
        "#0000ff", "#ff00ff", "#00ffff", "#ffffff",
        "#999999", "#ff0000", "#00ff00", "#ffff00",
        "#0000ff", "#ff00ff", "#00ffff", "#ffffff",
    ],
};

pub(super) const THEME_170: TerminalThemeSpec = TerminalThemeSpec {
    id: "man-page",
    name: "Man Page",
    is_dark: false,
    background: "#fef5e7",
    foreground: "#2d2d2d",
    foreground_intense: None,
    cursor: "#2d2d2d",
    selection: "#e8e8d0",
    ansi: [
        "#000000", "#cc0000", "#009900", "#999900",
        "#000099", "#990099", "#009999", "#cccccc",
        "#999999", "#ff0000", "#00ff00", "#ffff00",
        "#0000ff", "#ff00ff", "#00ffff", "#ffffff",
    ],
};

pub(super) const THEME_171: TerminalThemeSpec = TerminalThemeSpec {
    id: "novel",
    name: "Novel",
    is_dark: false,
    background: "#eae6d8",
    foreground: "#3d2817",
    foreground_intense: None,
    cursor: "#3d2817",
    selection: "#ddd8ca",
    ansi: [
        "#2c2c2c", "#8b0000", "#006400", "#8b8b00",
        "#00008b", "#8b008b", "#008b8b", "#d3d3d3",
        "#696969", "#ff0000", "#00ff00", "#ffff00",
        "#0000ff", "#ff00ff", "#00ffff", "#ffffff",
    ],
};

pub(super) const THEME_172: TerminalThemeSpec = TerminalThemeSpec {
    id: "ocean",
    name: "Ocean",
    is_dark: true,
    background: "#000033",
    foreground: "#ffffff",
    foreground_intense: None,
    cursor: "#0066ff",
    selection: "#003366",
    ansi: [
        "#000000", "#ff0000", "#00ff00", "#ffff00",
        "#0066ff", "#ff00ff", "#00ffff", "#ffffff",
        "#666666", "#ff6666", "#66ff66", "#ffff66",
        "#6699ff", "#ff66ff", "#66ffff", "#ffffff",
    ],
};

pub(super) const THEME_173: TerminalThemeSpec = TerminalThemeSpec {
    id: "pro",
    name: "Pro",
    is_dark: true,
    background: "#000000",
    foreground: "#ffffff",
    foreground_intense: None,
    cursor: "#ffffff",
    selection: "#333333",
    ansi: [
        "#000000", "#cc0000", "#00cc00", "#cccc00",
        "#0000ff", "#ff00ff", "#00ffff", "#ffffff",
        "#666666", "#ff0000", "#00ff00", "#ffff00",
        "#0000ff", "#ff00ff", "#00ffff", "#ffffff",
    ],
};

pub(super) const THEME_174: TerminalThemeSpec = TerminalThemeSpec {
    id: "red-sands",
    name: "Red Sands",
    is_dark: true,
    background: "#3a2e2e",
    foreground: "#d4a9a0",
    foreground_intense: None,
    cursor: "#f7f0e0",
    selection: "#5d3f3f",
    ansi: [
        "#1a0f0f", "#cc4d4d", "#9fa877", "#d4b896",
        "#7a9a9f", "#a08080", "#8b9f9f", "#d4a9a0",
        "#8b6f6f", "#ff6666", "#b5d376", "#ffc77d",
        "#9fb5b5", "#c5a0a0", "#a5b5b5", "#ffffff",
    ],
};

pub(super) const THEME_175: TerminalThemeSpec = TerminalThemeSpec {
    id: "solarized-dark",
    name: "Solarized Dark",
    is_dark: true,
    background: "#002b36",
    foreground: "#839496",
    foreground_intense: None,
    cursor: "#839496",
    selection: "#073642",
    ansi: [
        "#073642", "#dc322f", "#859900", "#b58900",
        "#268bd2", "#d33682", "#2aa198", "#eee8d5",
        "#002b36", "#cb4b16", "#586e75", "#657b83",
        "#839496", "#6c71c4", "#93a1a1", "#fdf6e3",
    ],
};

pub(super) const THEME_176: TerminalThemeSpec = TerminalThemeSpec {
    id: "solarized-light",
    name: "Solarized Light",
    is_dark: false,
    background: "#fdf6e3",
    foreground: "#657b83",
    foreground_intense: None,
    cursor: "#657b83",
    selection: "#eee8d5",
    ansi: [
        "#073642", "#dc322f", "#859900", "#b58900",
        "#268bd2", "#d33682", "#2aa198", "#fdf6e3",
        "#586e75", "#cb4b16", "#586e75", "#657b83",
        "#839496", "#6c71c4", "#93a1a1", "#fdf6e3",
    ],
};

pub(super) const THEME_177: TerminalThemeSpec = TerminalThemeSpec {
    id: "silver-aerogel",
    name: "Silver Aerogel",
    is_dark: false,
    background: "#d4d4d4",
    foreground: "#4d4d4d",
    foreground_intense: None,
    cursor: "#4d4d4d",
    selection: "#c8c8c8",
    ansi: [
        "#2d2d2d", "#d4666e", "#8fa877", "#d4b896",
        "#7a9a9f", "#a08080", "#8b9f9f", "#d4d4d4",
        "#8b8b8b", "#ff7f7f", "#b5d376", "#ffc77d",
        "#9fb5b5", "#c5a0a0", "#a5b5b5", "#ffffff",
    ],
};

pub(super) const THEME_178: TerminalThemeSpec = TerminalThemeSpec {
    id: "dracula",
    name: "Dracula",
    is_dark: true,
    background: "#282a36",
    foreground: "#f8f8f2",
    foreground_intense: None,
    cursor: "#f8f8f2",
    selection: "#44475a",
    ansi: [
        "#000000", "#ff5555", "#50fa7b", "#f1fa8c",
        "#61bfff", "#ff79c6", "#8be9fd", "#bfbfbf",
        "#575b86", "#ff6e6e", "#69ff94", "#ffffa5",
        "#8be9fd", "#ff92df", "#a4ffff", "#ffffff",
    ],
};

pub(super) const THEME_179: TerminalThemeSpec = TerminalThemeSpec {
    id: "monokai",
    name: "Monokai",
    is_dark: true,
    background: "#272822",
    foreground: "#f8f8f2",
    foreground_intense: None,
    cursor: "#f8f8f0",
    selection: "#49483e",
    ansi: [
        "#272822", "#f92672", "#a6e22e", "#e6db74",
        "#66d9ef", "#ae81ff", "#a1efe4", "#f8f8f2",
        "#75715e", "#f92672", "#a6e22e", "#e6db74",
        "#66d9ef", "#ae81ff", "#a1efe4", "#f9f8f5",
    ],
};

pub(super) const THEME_180: TerminalThemeSpec = TerminalThemeSpec {
    id: "nord-light",
    name: "Nord Light",
    is_dark: false,
    background: "#eceff4",
    foreground: "#2e3440",
    foreground_intense: None,
    cursor: "#2e3440",
    selection: "#d8dee9",
    ansi: [
        "#2e3440", "#bf616a", "#a3be8c", "#ebcb8b",
        "#81a1c1", "#b48ead", "#88c0d0", "#eceff4",
        "#4c566a", "#bf616a", "#a3be8c", "#ebcb8b",
        "#81a1c1", "#b48ead", "#88c0d0", "#2e3440",
    ],
};

pub(super) const THEME_181: TerminalThemeSpec = TerminalThemeSpec {
    id: "nord-dark",
    name: "Nord Dark",
    is_dark: true,
    background: "#2e3440",
    foreground: "#d8dee9",
    foreground_intense: None,
    cursor: "#eceff4",
    selection: "#434c5e",
    ansi: [
        "#3b4252", "#bf616a", "#a3be8c", "#ebcb8b",
        "#81a1c1", "#b48ead", "#88c0d0", "#d8dee9",
        "#4c566a", "#bf616a", "#a3be8c", "#ebcb8b",
        "#81a1c1", "#b48ead", "#88c0d0", "#eceff4",
    ],
};

pub(super) const THEME_182: TerminalThemeSpec = TerminalThemeSpec {
    id: "flexoki-light",
    name: "Flexoki Light",
    is_dark: false,
    background: "#FFFCF0",
    foreground: "#423F34",
    foreground_intense: None,
    cursor: "#423F34",
    selection: "#F3EDE3",
    ansi: [
        "#423F34", "#D74E35", "#6E8326", "#D0A215",
        "#4385BE", "#8B7EC8", "#3AA99F", "#FFFCF0",
        "#9B9582", "#E0A76F", "#879A39", "#E5C335",
        "#6BA3D4", "#AE97D8", "#5CB9B5", "#423F34",
    ],
};

pub(super) const THEME_183: TerminalThemeSpec = TerminalThemeSpec {
    id: "kanagawa-lotus",
    name: "Kanagawa Lotus",
    is_dark: false,
    background: "#F4F1DE",
    foreground: "#545464",
    foreground_intense: None,
    cursor: "#C4B28A",
    selection: "#E2DCC5",
    ansi: [
        "#2B2D2E", "#C34043", "#6B8E71", "#C0A36E",
        "#7FB4CA", "#957FB8", "#7AA89F", "#DCD7BA",
        "#8A8C8E", "#D67878", "#98BB6C", "#E6C384",
        "#7FB4CA", "#938AA9", "#7AA89F", "#f4f1de",
    ],
};

pub(super) const THEME_184: TerminalThemeSpec = TerminalThemeSpec {
    id: "everforest-dark",
    name: "Everforest Dark",
    is_dark: true,
    background: "#2d353b",
    foreground: "#d3c6aa",
    foreground_intense: None,
    cursor: "#a7c957",
    selection: "#3d484d",
    ansi: [
        "#0d0d0d", "#f85552", "#a7c957", "#dbc074",
        "#7fbbb3", "#d699b6", "#83c092", "#d3c6aa",
        "#859289", "#f85552", "#a7c957", "#dbc074",
        "#7fbbb3", "#d699b6", "#83c092", "#d3c6aa",
    ],
};

pub(super) const THEME_185: TerminalThemeSpec = TerminalThemeSpec {
    id: "everforest-light",
    name: "Everforest Light",
    is_dark: false,
    background: "#faf4ed",
    foreground: "#5c6d64",
    foreground_intense: None,
    cursor: "#7cb342",
    selection: "#e8ddc9",
    ansi: [
        "#3d2817", "#f85149", "#7cb342", "#d4a574",
        "#4a7fa7", "#b58e8e", "#597445", "#faf4ed",
        "#9da9a0", "#f85552", "#a7c957", "#dbc074",
        "#7fbbb3", "#d699b6", "#83c092", "#5c6d64",
    ],
};

pub(super) const THEME_186: TerminalThemeSpec = TerminalThemeSpec {
    id: "github-dark",
    name: "GitHub Dark",
    is_dark: true,
    background: "#0d1117",
    foreground: "#e6edf3",
    foreground_intense: None,
    cursor: "#2f81f7",
    selection: "#264f78",
    ansi: [
        "#484f58", "#ff7b72", "#3fb950", "#d29922",
        "#58a6ff", "#bc8cff", "#39c5cf", "#b1bac4",
        "#6e7681", "#ffa198", "#56d364", "#e3b341",
        "#79c0ff", "#d2a8ff", "#56d4dd", "#ffffff",
    ],
};

pub(super) const THEME_187: TerminalThemeSpec = TerminalThemeSpec {
    id: "github-light",
    name: "GitHub Light",
    is_dark: false,
    background: "#ffffff",
    foreground: "#1f2328",
    foreground_intense: None,
    cursor: "#0969da",
    selection: "#add6ff",
    ansi: [
        "#24292f", "#cf222e", "#116329", "#4d2d00",
        "#0969da", "#8250df", "#1b7c83", "#6e7781",
        "#57606a", "#a40e26", "#1a7f37", "#633c01",
        "#218bff", "#a475f9", "#3192aa", "#8c959f",
    ],
};

pub(super) const THEME_188: TerminalThemeSpec = TerminalThemeSpec {
    id: "ubuntu",
    name: "Ubuntu",
    is_dark: true,
    background: "#300a24",
    foreground: "#eeeeec",
    foreground_intense: None,
    cursor: "#bbbbbb",
    selection: "#b5d5ff",
    ansi: [
        "#2e3436", "#cc0000", "#4e9a06", "#c4a000",
        "#3465a4", "#75507b", "#06989a", "#d3d7cf",
        "#555753", "#ef2929", "#8ae234", "#fce94f",
        "#729fcf", "#ad7fa8", "#34e2e2", "#eeeeec",
    ],
};

pub(super) const THEME_189: TerminalThemeSpec = TerminalThemeSpec {
    id: "one-dark-pro",
    name: "One Dark Pro",
    is_dark: true,
    background: "#282c34",
    foreground: "#abb2bf",
    foreground_intense: None,
    cursor: "#528bff",
    selection: "#3e4452",
    ansi: [
        "#3f4451", "#e05561", "#8cc265", "#d18f52",
        "#4aa5f0", "#c162de", "#42b3c2", "#d7dae0",
        "#4f5666", "#ff616e", "#a5e075", "#f0a45d",
        "#4dc4ff", "#de73ff", "#4cd1e0", "#e6e6e6",
    ],
};

pub(super) const THEME_190: TerminalThemeSpec = TerminalThemeSpec {
    id: "horizon-dark",
    name: "Horizon",
    is_dark: true,
    background: "#1c1e26",
    foreground: "#d5d8da",
    foreground_intense: None,
    cursor: "#6c6f93",
    selection: "#6c6f93",
    ansi: [
        "#16161c", "#e95678", "#29d398", "#fab795",
        "#26bbd9", "#ee64ac", "#59e1e3", "#d5d8da",
        "#6c6f93", "#ec6a88", "#3fdaa4", "#fbc3a7",
        "#3fc4de", "#f075b5", "#6be4e6", "#ffffff",
    ],
};

pub(super) const THEME_191: TerminalThemeSpec = TerminalThemeSpec {
    id: "palenight",
    name: "Palenight",
    is_dark: true,
    background: "#292d3e",
    foreground: "#bfc7d5",
    foreground_intense: None,
    cursor: "#ffcc00",
    selection: "#7580b8",
    ansi: [
        "#292d3e", "#ff5572", "#a9c77d", "#ffcb6b",
        "#82aaff", "#c792ea", "#89ddff", "#d0d0d0",
        "#676e95", "#ff5572", "#c3e88d", "#ffcb6b",
        "#82aaff", "#c792ea", "#89ddff", "#ffffff",
    ],
};

pub(super) const THEME_192: TerminalThemeSpec = TerminalThemeSpec {
    id: "panda",
    name: "Panda",
    is_dark: true,
    background: "#292a2b",
    foreground: "#e6e6e6",
    foreground_intense: None,
    cursor: "#ff4b82",
    selection: "#454647",
    ansi: [
        "#757575", "#ff2c6d", "#19f9d8", "#ffb86c",
        "#45a9f9", "#ff75b5", "#b084eb", "#cdcdcd",
        "#757575", "#ff2c6d", "#19f9d8", "#ffcc95",
        "#6fc1ff", "#ff9ac1", "#bcaafe", "#e6e6e6",
    ],
};

pub(super) const THEME_193: TerminalThemeSpec = TerminalThemeSpec {
    id: "snazzy",
    name: "Snazzy",
    is_dark: true,
    background: "#1e1f29",
    foreground: "#ebece6",
    foreground_intense: None,
    cursor: "#e4e4e4",
    selection: "#81aec6",
    ansi: [
        "#000000", "#fc4346", "#50fb7c", "#f0fb8c",
        "#49baff", "#fc4cb4", "#8be9fe", "#ededec",
        "#555555", "#fc4346", "#50fb7c", "#f0fb8c",
        "#49baff", "#fc4cb4", "#8be9fe", "#ededec",
    ],
};

pub(super) const THEME_194: TerminalThemeSpec = TerminalThemeSpec {
    id: "synthwave-84",
    name: "Synthwave '84",
    is_dark: true,
    background: "#262335",
    foreground: "#f0eff1",
    foreground_intense: None,
    cursor: "#72f1b8",
    selection: "#463465",
    ansi: [
        "#241b30", "#fe4450", "#72f1b8", "#fede5d",
        "#03edf9", "#ff7edb", "#03edf9", "#f0eff1",
        "#7f7094", "#fe4450", "#72f1b8", "#f9f972",
        "#aa54f9", "#ff7edb", "#03edf9", "#f2f2e3",
    ],
};

pub(super) const THEME_195: TerminalThemeSpec = TerminalThemeSpec {
    id: "vesper",
    name: "Vesper",
    is_dark: true,
    background: "#101010",
    foreground: "#ffffff",
    foreground_intense: None,
    cursor: "#acb1ab",
    selection: "#988049",
    ansi: [
        "#101010", "#f5a191", "#90b99f", "#e6b99d",
        "#aca1cf", "#e29eca", "#ea83a5", "#a0a0a0",
        "#7e7e7e", "#ff8080", "#99ffe4", "#ffc799",
        "#b9aeda", "#ecaad6", "#f591b2", "#ffffff",
    ],
};

pub(super) const THEME_196: TerminalThemeSpec = TerminalThemeSpec {
    id: "kanso-dark",
    name: "Kanso Dark",
    is_dark: true,
    background: "#090e13",
    foreground: "#c5c9c7",
    foreground_intense: None,
    cursor: "#c5c9c7",
    selection: "#393b44",
    ansi: [
        "#0d0c0c", "#c4746e", "#8a9a7b", "#c4b28a",
        "#8ba4b0", "#a292a3", "#8ea4a2", "#c8c093",
        "#a4a7a4", "#e46876", "#87a987", "#e6c384",
        "#7fbbb3", "#938aa9", "#7aa89f", "#c5c9c7",
    ],
};

pub(super) const THEME_197: TerminalThemeSpec = TerminalThemeSpec {
    id: "kanso-light",
    name: "Kanso Light",
    is_dark: false,
    background: "#f2f1ef",
    foreground: "#22262d",
    foreground_intense: None,
    cursor: "#22262d",
    selection: "#e2e1df",
    ansi: [
        "#22262d", "#c84053", "#6f894e", "#77713f",
        "#4d699b", "#b35b79", "#597b75", "#545464",
        "#6d6f6e", "#d7474b", "#6e915f", "#836f4a",
        "#6693bf", "#624c83", "#5e857a", "#43436c",
    ],
};

