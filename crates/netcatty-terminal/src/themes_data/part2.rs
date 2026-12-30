use super::TerminalThemeSpec;

pub(super) const THEME_50: TerminalThemeSpec = TerminalThemeSpec {
    id: "dia-de-muertos",
    name: "Dia De Muertos",
    is_dark: false,
    background: "#fef4e9",
    foreground: "#4a4040",
    foreground_intense: None,
    cursor: "#ff6b35",
    selection: "#ffe5cc",
    ansi: [
        "#2d1810", "#f05a28", "#04a777", "#f7931e",
        "#003d7a", "#6b4c8a", "#008b8b", "#f5e6d3",
        "#8b7355", "#ff7043", "#4caf50", "#fbc02d",
        "#2196f3", "#9c27b0", "#00bcd4", "#ffffff",
    ],
};

pub(super) const THEME_51: TerminalThemeSpec = TerminalThemeSpec {
    id: "gruvbox-dark",
    name: "Gruvbox Dark",
    is_dark: true,
    background: "#282828",
    foreground: "#ebdbb2",
    foreground_intense: None,
    cursor: "#ebdbb2",
    selection: "#504945",
    ansi: [
        "#282828", "#cc241d", "#98971a", "#d79921",
        "#458588", "#b16286", "#689d6a", "#a89984",
        "#928374", "#fb4934", "#b8bb26", "#fabd2f",
        "#83a598", "#d3869b", "#8ec07c", "#ebdbb2",
    ],
};

pub(super) const THEME_52: TerminalThemeSpec = TerminalThemeSpec {
    id: "gruvbox-light",
    name: "Gruvbox Light",
    is_dark: false,
    background: "#fbf1c7",
    foreground: "#3c3836",
    foreground_intense: None,
    cursor: "#3c3836",
    selection: "#f2e5bc",
    ansi: [
        "#fbf1c7", "#cc241d", "#98971a", "#d79921",
        "#458588", "#b16286", "#689d6a", "#7c6f64",
        "#928374", "#fb4934", "#b8bb26", "#fabd2f",
        "#83a598", "#d3869b", "#8ec07c", "#3c3836",
    ],
};

pub(super) const THEME_53: TerminalThemeSpec = TerminalThemeSpec {
    id: "material-dark",
    name: "Material Dark",
    is_dark: true,
    background: "#263238",
    foreground: "#eeffff",
    foreground_intense: None,
    cursor: "#eeffff",
    selection: "#37474f",
    ansi: [
        "#000000", "#f07178", "#c3e88d", "#ffcb8b",
        "#82b1ff", "#c792ea", "#89ddff", "#ffffff",
        "#546e7a", "#ef5350", "#9ccc65", "#ffeb3b",
        "#42a5f5", "#ab47bc", "#29b6f6", "#ffffff",
    ],
};

pub(super) const THEME_54: TerminalThemeSpec = TerminalThemeSpec {
    id: "material-light",
    name: "Material Light",
    is_dark: false,
    background: "#ffffff",
    foreground: "#263238",
    foreground_intense: None,
    cursor: "#263238",
    selection: "#eeebee",
    ansi: [
        "#000000", "#e53935", "#43a047", "#fb8c00",
        "#1e88e5", "#8e24aa", "#00acc1", "#ffffff",
        "#bdbdbd", "#ef5350", "#66bb6a", "#ffb74d",
        "#42a5f5", "#ab47bc", "#26c6da", "#263238",
    ],
};

pub(super) const THEME_55: TerminalThemeSpec = TerminalThemeSpec {
    id: "manhatta",
    name: "Manhattan",
    is_dark: true,
    background: "#1f1f1f",
    foreground: "#e3e3e3",
    foreground_intense: None,
    cursor: "#c4c4c4",
    selection: "#383838",
    ansi: [
        "#000000", "#cc0000", "#4e9e00", "#ffff00",
        "#0066ff", "#ff00ff", "#00ffff", "#e3e3e3",
        "#666666", "#ff0000", "#00ff00", "#ffff00",
        "#0099ff", "#ff00ff", "#00ffff", "#ffffff",
    ],
};

pub(super) const THEME_56: TerminalThemeSpec = TerminalThemeSpec {
    id: "plastic-world",
    name: "Plastic World",
    is_dark: true,
    background: "#ec008c",
    foreground: "#00bfff",
    foreground_intense: None,
    cursor: "#00bfff",
    selection: "#dc00c0",
    ansi: [
        "#000000", "#ff006e", "#00ff00", "#ffff00",
        "#00bfff", "#ff00ff", "#00ffff", "#ffffff",
        "#999999", "#ff0000", "#00ff00", "#ffff00",
        "#0099ff", "#ff00ff", "#00ffff", "#ffffff",
    ],
};

pub(super) const THEME_57: TerminalThemeSpec = TerminalThemeSpec {
    id: "system-a-cup-of-coffee-light",
    name: "A cup of coffee Light",
    is_dark: false,
    background: "#fbfbfb",
    foreground: "#000000",
    foreground_intense: None,
    cursor: "#0451a5",
    selection: "#c0d2e6",
    ansi: [
        "#000000", "#cd3131", "#00bc00", "#949800",
        "#0451a5", "#bc05bc", "#0598bc", "#555555",
        "#666666", "#cd3131", "#14ce14", "#b5ba00",
        "#0451a5", "#bc05bc", "#0598bc", "#a5a5a5",
    ],
};

pub(super) const THEME_58: TerminalThemeSpec = TerminalThemeSpec {
    id: "system-a-cup-of-coffee-dark",
    name: "A cup of coffee Dark",
    is_dark: true,
    background: "#1e1e1e",
    foreground: "#bebebe",
    foreground_intense: None,
    cursor: "#e5e510",
    selection: "#626219",
    ansi: [
        "#929292", "#cd3131", "#0dbc79", "#e5e510",
        "#2472c8", "#bc3fbc", "#11a8cd", "#e5e5e5",
        "#666666", "#f14c4c", "#23d18b", "#f5f543",
        "#3b8eea", "#d670d6", "#29b8db", "#e5e5e5",
    ],
};

pub(super) const THEME_59: TerminalThemeSpec = TerminalThemeSpec {
    id: "system-abolkog-light",
    name: "ABOLKOG Light",
    is_dark: false,
    background: "#ffffff",
    foreground: "#24292e",
    foreground_intense: None,
    cursor: "#ebcb8b",
    selection: "#faf3e3",
    ansi: [
        "#3b4252", "#bf616a", "#a3be8c", "#ebcb8b",
        "#81a1c1", "#b48ead", "#88c0d0", "#e5e9f0",
        "#4c566a", "#bf616a", "#a3be8c", "#ebcb8b",
        "#81a1c1", "#b48ead", "#8fbcbb", "#eceff4",
    ],
};

pub(super) const THEME_60: TerminalThemeSpec = TerminalThemeSpec {
    id: "system-abolkog-dark",
    name: "ABOLKOG Dark",
    is_dark: true,
    background: "#282c34",
    foreground: "#d8dee9",
    foreground_intense: None,
    cursor: "#ebcb8b",
    selection: "#6a6252",
    ansi: [
        "#3b4252", "#bf616a", "#a3be8c", "#ebcb8b",
        "#81a1c1", "#b48ead", "#88c0d0", "#e5e9f0",
        "#4c566a", "#bf616a", "#a3be8c", "#ebcb8b",
        "#81a1c1", "#b48ead", "#8fbcbb", "#eceff4",
    ],
};

pub(super) const THEME_61: TerminalThemeSpec = TerminalThemeSpec {
    id: "system-aurora-light",
    name: "Aurora Light",
    is_dark: false,
    background: "#fdf5de",
    foreground: "#4a3200",
    foreground_intense: None,
    cursor: "#007060",
    selection: "#c0d5c0",
    ansi: [
        "#2a2d38", "#b80038", "#3a7a20", "#8a6000",
        "#2040c8", "#b82c1c", "#007060", "#7015b0",
        "#4c505e", "#d0104c", "#4a9c30", "#a07800",
        "#007060", "#c43828", "#007060", "#9028d0",
    ],
};

pub(super) const THEME_62: TerminalThemeSpec = TerminalThemeSpec {
    id: "system-aurora-dark",
    name: "Aurora Dark",
    is_dark: true,
    background: "#23262e",
    foreground: "#ffca28",
    foreground_intense: None,
    cursor: "#03d6b8",
    selection: "#18625d",
    ansi: [
        "#23262e", "#f0266f", "#8fd46d", "#ffe66d",
        "#4f6ef7", "#ee5d43", "#03d6b8", "#c74ded",
        "#4f545e", "#f92672", "#8fd46d", "#ffe66d",
        "#6680ff", "#ee5d43", "#03d6b8", "#c74ded",
    ],
};

pub(super) const THEME_63: TerminalThemeSpec = TerminalThemeSpec {
    id: "system-ayu-light",
    name: "Ayu Light",
    is_dark: false,
    background: "#f8f9fa",
    foreground: "#5c6166",
    foreground_intense: None,
    cursor: "#86b300",
    selection: "#dde8be",
    ansi: [
        "#86878c", "#f07171", "#86b300", "#eba400",
        "#22a4e6", "#a37acc", "#4cbf99", "#adaeb1",
        "#939498", "#f07171", "#86b300", "#eba400",
        "#22a4e6", "#a37acc", "#4cbf99", "#c5c5c8",
    ],
};

pub(super) const THEME_64: TerminalThemeSpec = TerminalThemeSpec {
    id: "system-ayu-dark",
    name: "Ayu Dark",
    is_dark: true,
    background: "#1f2430",
    foreground: "#cccac2",
    foreground_intense: None,
    cursor: "#d09ffd",
    selection: "#5b4e76",
    ansi: [
        "#0a0000", "#f06b5c", "#bfe76d", "#e6b752",
        "#3bbbf4", "#d09ffd", "#84ceb5", "#d2d6dc",
        "#0a0000", "#f39184", "#d5ff80", "#ffcd66",
        "#73d0ff", "#dfbfff", "#95e6cb", "#e3e6ea",
    ],
};

pub(super) const THEME_65: TerminalThemeSpec = TerminalThemeSpec {
    id: "system-base16-flat-light",
    name: "Base16 Flat Light",
    is_dark: false,
    background: "#ecf0f1",
    foreground: "#7f8c8d",
    foreground_intense: None,
    cursor: "#3498db",
    selection: "#c0dbec",
    ansi: [
        "#e0e0e0", "#e74c3c", "#2ecc71", "#e67e22",
        "#3498db", "#9b59b6", "#1abc9c", "#34495e",
        "#bdc3c7", "#e74c3c", "#2ecc71", "#f1c40f",
        "#3498db", "#9b59b6", "#1abc9c", "#2c3e50",
    ],
};

pub(super) const THEME_66: TerminalThemeSpec = TerminalThemeSpec {
    id: "system-base16-flat-dark",
    name: "Base16 Flat Dark",
    is_dark: true,
    background: "#2c3e50",
    foreground: "#e0e0e0",
    foreground_intense: None,
    cursor: "#1abc9c",
    selection: "#26696a",
    ansi: [
        "#7f8c8d", "#e74c3c", "#2ecc71", "#e67e22",
        "#3498db", "#9b59b6", "#1abc9c", "#f5f5f5",
        "#95a5a6", "#e74c3c", "#2ecc71", "#f1c40f",
        "#3498db", "#9b59b6", "#1abc9c", "#ecf0f1",
    ],
};

pub(super) const THEME_67: TerminalThemeSpec = TerminalThemeSpec {
    id: "system-base16-mocha-light",
    name: "Base16 Mocha Light",
    is_dark: false,
    background: "#f5eeeb",
    foreground: "#645240",
    foreground_intense: None,
    cursor: "#d28b71",
    selection: "#edd6ce",
    ansi: [
        "#d0c8c6", "#cb6077", "#beb55b", "#d28b71",
        "#8ab3b5", "#a89bb9", "#7bbda4", "#534636",
        "#b8afad", "#cb6077", "#beb55b", "#f4bc87",
        "#8ab3b5", "#a89bb9", "#7bbda4", "#3b3228",
    ],
};

pub(super) const THEME_68: TerminalThemeSpec = TerminalThemeSpec {
    id: "system-base16-mocha-dark",
    name: "Base16 Mocha Dark",
    is_dark: true,
    background: "#3b3228",
    foreground: "#d0c8c6",
    foreground_intense: None,
    cursor: "#d28b71",
    selection: "#6e5041",
    ansi: [
        "#645240", "#cb6077", "#beb55b", "#d28b71",
        "#8ab3b5", "#a89bb9", "#7bbda4", "#e9e1dd",
        "#7e705a", "#cb6077", "#beb55b", "#f4bc87",
        "#8ab3b5", "#a89bb9", "#7bbda4", "#f5eeeb",
    ],
};

pub(super) const THEME_69: TerminalThemeSpec = TerminalThemeSpec {
    id: "system-blue-dolphin-light",
    name: "Blue Dolphin Light",
    is_dark: false,
    background: "#eaf3f6",
    foreground: "#0d343f",
    foreground_intense: None,
    cursor: "#006080",
    selection: "#b2d0da",
    ansi: [
        "#1a2030", "#b82838", "#1a6828", "#7a5800",
        "#1a58a0", "#6028a0", "#006080", "#383838",
        "#485870", "#d03040", "#1a8038", "#9a7000",
        "#2070c0", "#7038b8", "#008098", "#606060",
    ],
};

pub(super) const THEME_70: TerminalThemeSpec = TerminalThemeSpec {
    id: "system-blue-dolphin-dark",
    name: "Blue Dolphin Dark",
    is_dark: true,
    background: "#006984",
    foreground: "#c5f2ff",
    foreground_intense: None,
    cursor: "#aac8ff",
    selection: "#3a89ae",
    ansi: [
        "#292d3e", "#ff8288", "#b4e88d", "#f4d69f",
        "#aac8ff", "#d8a8ff", "#89ebff", "#d0d0d0",
        "#838798", "#ff8b92", "#ddffa7", "#ffe585",
        "#c0d8ff", "#e8c0ff", "#a3f7ff", "#ffffff",
    ],
};

pub(super) const THEME_71: TerminalThemeSpec = TerminalThemeSpec {
    id: "system-calm-days-sober-nights-sky-light",
    name: "Calm Days, Sober Nights Sky Light",
    is_dark: false,
    background: "#ffffff",
    foreground: "#687082",
    foreground_intense: None,
    cursor: "#00b342",
    selection: "#c2edd2",
    ansi: [
        "#000000", "#eb6c81", "#00b342", "#edc045",
        "#2ea0d1", "#b375c7", "#46acba", "#c5cde0",
        "#929bb0", "#f07186", "#00b342", "#f2c549",
        "#36a6d6", "#b87acc", "#4cb2bf", "#dae1f0",
    ],
};

pub(super) const THEME_72: TerminalThemeSpec = TerminalThemeSpec {
    id: "system-calm-days-sober-nights-sky-dark",
    name: "Calm Days, Sober Nights Sky Dark",
    is_dark: true,
    background: "#192030",
    foreground: "#d3dae8",
    foreground_intense: None,
    cursor: "#6ed0fa",
    selection: "#365c75",
    ansi: [
        "#000000", "#ed7480", "#70cc92", "#f2d988",
        "#6ed0fa", "#eab9fa", "#90d7e0", "#d2ddfa",
        "#63708c", "#f27985", "#70cc92", "#f7dd8d",
        "#73d5ff", "#efbfff", "#95dde6", "#ffffff",
    ],
};

pub(super) const THEME_73: TerminalThemeSpec = TerminalThemeSpec {
    id: "system-catppuccin-light",
    name: "Catppuccin Light",
    is_dark: false,
    background: "#eff1f5",
    foreground: "#4c4f69",
    foreground_intense: None,
    cursor: "#1e66f5",
    selection: "#bdd0f5",
    ansi: [
        "#5c5f77", "#d20f39", "#40a02b", "#df8e1d",
        "#1e66f5", "#ea76cb", "#179299", "#acb0be",
        "#6c6f85", "#d20f39", "#40a02b", "#df8e1d",
        "#1e66f5", "#ea76cb", "#179299", "#bcc0cc",
    ],
};

pub(super) const THEME_74: TerminalThemeSpec = TerminalThemeSpec {
    id: "system-catppuccin-dark",
    name: "Catppuccin Dark",
    is_dark: true,
    background: "#303446",
    foreground: "#c6d0f5",
    foreground_intense: None,
    cursor: "#f4b8e4",
    selection: "#73617c",
    ansi: [
        "#51576d", "#e78284", "#a6d189", "#e5c890",
        "#8caaee", "#f4b8e4", "#81c8be", "#a5adce",
        "#626880", "#e78284", "#a6d189", "#e5c890",
        "#8caaee", "#f4b8e4", "#81c8be", "#b5bfe2",
    ],
};

pub(super) const THEME_75: TerminalThemeSpec = TerminalThemeSpec {
    id: "system-chai-light",
    name: "Chai Light",
    is_dark: false,
    background: "#f7f7f7",
    foreground: "#383a42",
    foreground_intense: None,
    cursor: "#823ef0",
    selection: "#dbcbf5",
    ansi: [
        "#373a41", "#d52652", "#239749", "#df621b",
        "#275fe4", "#823ef0", "#26608c", "#b9bac1",
        "#676a77", "#ff637f", "#3cbc66", "#c5a231",
        "#0099e0", "#ce32c0", "#6d92ba", "#d3d3d3",
    ],
};

pub(super) const THEME_76: TerminalThemeSpec = TerminalThemeSpec {
    id: "system-chai-dark",
    name: "Chai Dark",
    is_dark: true,
    background: "#010107",
    foreground: "#becfda",
    foreground_intense: None,
    cursor: "#49ace9",
    selection: "#193b54",
    ansi: [
        "#28353e", "#e66533", "#49e9a6", "#e4b781",
        "#49ace9", "#df769b", "#49d6e9", "#aec3d0",
        "#475e6c", "#e97749", "#60ebb1", "#e69533",
        "#60b6eb", "#e798b3", "#60dbeb", "#becfda",
    ],
};

pub(super) const THEME_77: TerminalThemeSpec = TerminalThemeSpec {
    id: "system-chinolor-light",
    name: "Chinolor Light",
    is_dark: false,
    background: "#f8f4ed",
    foreground: "#2b312c",
    foreground_intense: None,
    cursor: "#7a6200",
    selection: "#dad1b4",
    ansi: [
        "#000000", "#ee3f4d", "#96c24e", "#7a6200",
        "#619ac3", "#d276a3", "#57c3c2", "#e4dfd7",
        "#2b312c", "#ee3f4d", "#41ae3c", "#b78d12",
        "#619ac3", "#cc5595", "#12aa9c", "#f8f4ed",
    ],
};

pub(super) const THEME_78: TerminalThemeSpec = TerminalThemeSpec {
    id: "system-chinolor-dark",
    name: "Chinolor Dark",
    is_dark: true,
    background: "#2b312c",
    foreground: "#e4dfd7",
    foreground_intense: None,
    cursor: "#f9d367",
    selection: "#716840",
    ansi: [
        "#000000", "#ee3f4d", "#96c24e", "#f9d367",
        "#619ac3", "#d276a3", "#57c3c2", "#e4dfd7",
        "#8a988e", "#ee3f4d", "#41ae3c", "#b78d12",
        "#619ac3", "#cc5595", "#12aa9c", "#f8f4ed",
    ],
};

pub(super) const THEME_79: TerminalThemeSpec = TerminalThemeSpec {
    id: "system-cyberdyne-light",
    name: "Cyberdyne Light",
    is_dark: false,
    background: "#edecf3",
    foreground: "#0a3824",
    foreground_intense: None,
    cursor: "#0048a0",
    selection: "#b4c5df",
    ansi: [
        "#080808", "#b83018", "#006838", "#786000",
        "#0048a0", "#8050b0", "#008068", "#484848",
        "#404040", "#d85038", "#308040", "#987828",
        "#4880c8", "#a060c0", "#50a090", "#787878",
    ],
};

pub(super) const THEME_80: TerminalThemeSpec = TerminalThemeSpec {
    id: "system-cyberdyne-dark",
    name: "Cyberdyne Dark",
    is_dark: true,
    background: "#151144",
    foreground: "#00ff92",
    foreground_intense: None,
    cursor: "#ff90fe",
    selection: "#653c83",
    ansi: [
        "#080808", "#ff8373", "#00c172", "#d2a700",
        "#0071cf", "#ff90fe", "#6bffdd", "#f1f1f1",
        "#474747", "#ffc4be", "#d6fcba", "#fffed5",
        "#c2e3ff", "#ffb2fe", "#e6e7fe", "#ffffff",
    ],
};

pub(super) const THEME_81: TerminalThemeSpec = TerminalThemeSpec {
    id: "system-desert-light",
    name: "Desert Light",
    is_dark: false,
    background: "#f3f0ec",
    foreground: "#59300d",
    foreground_intense: None,
    cursor: "#006830",
    selection: "#b9cfbf",
    ansi: [
        "#3c3c3c", "#b80000", "#006830", "#6a5800",
        "#6a3c18", "#886020", "#885050", "#585438",
        "#585858", "#bb2222", "#005a00", "#666600",
        "#3870a0", "#880088", "#909000", "#707070",
    ],
};

pub(super) const THEME_82: TerminalThemeSpec = TerminalThemeSpec {
    id: "system-desert-dark",
    name: "Desert Dark",
    is_dark: true,
    background: "#333333",
    foreground: "#ffffff",
    foreground_intense: None,
    cursor: "#ffdead",
    selection: "#786d5c",
    ansi: [
        "#4d4d4d", "#ff2b2b", "#98fb98", "#f0e68c",
        "#cd853f", "#ffdead", "#ffa0a0", "#f5deb3",
        "#626262", "#ff5555", "#55ff55", "#ffff55",
        "#87ceff", "#ff55ff", "#ffd700", "#ffffff",
    ],
};

pub(super) const THEME_83: TerminalThemeSpec = TerminalThemeSpec {
    id: "system-django-reborn-again-light",
    name: "Django Reborn Again Light",
    is_dark: false,
    background: "#ecf4f0",
    foreground: "#143829",
    foreground_intense: None,
    cursor: "#7a6800",
    selection: "#d1d2b6",
    ansi: [
        "#181818", "#b84000", "#1a5818", "#7a6800",
        "#1a3820", "#484848", "#1a6020", "#383838",
        "#3c3c3c", "#c86020", "#1a7818", "#9a8800",
        "#305848", "#686868", "#1a8028", "#585858",
    ],
};

pub(super) const THEME_84: TerminalThemeSpec = TerminalThemeSpec {
    id: "system-django-reborn-again-dark",
    name: "Django Reborn Again Dark",
    is_dark: true,
    background: "#051f14",
    foreground: "#dadedc",
    foreground_intense: None,
    cursor: "#ffe862",
    selection: "#5a632f",
    ansi: [
        "#000000", "#fd6209", "#5dba5a", "#ffe862",
        "#3d7a60", "#f8f8f8", "#9df39f", "#ffffff",
        "#4c4c4c", "#ff943b", "#73da70", "#ffff94",
        "#568264", "#ffffff", "#cfffd1", "#ffffff",
    ],
};

pub(super) const THEME_85: TerminalThemeSpec = TerminalThemeSpec {
    id: "system-espresso-light",
    name: "Espresso Light",
    is_dark: false,
    background: "#f0eee7",
    foreground: "#1b3c3c",
    foreground_intense: None,
    cursor: "#4a6670",
    selection: "#c8cdca",
    ansi: [
        "#213535", "#9e5a5a", "#6b7d5e", "#8b7355",
        "#4a6670", "#7a6b7a", "#4a7a75", "#e8e6df",
        "#6b6b65", "#b86b6b", "#7a8e6d", "#a08560",
        "#5a7a85", "#8e7d8e", "#5a8e88", "#f5f3ec",
    ],
};

pub(super) const THEME_86: TerminalThemeSpec = TerminalThemeSpec {
    id: "system-espresso-dark",
    name: "Espresso Dark",
    is_dark: true,
    background: "#1e1714",
    foreground: "#d4c4b0",
    foreground_intense: None,
    cursor: "#e8c878",
    selection: "#635336",
    ansi: [
        "#2a211a", "#e88878", "#a4c484", "#e8c878",
        "#88b4d4", "#c4a4dd", "#8ac4c4", "#d4c4b0",
        "#6a5a48", "#ffaa98", "#c4e4a4", "#ffe898",
        "#a8d4f4", "#e4c4ff", "#aae4e4", "#faf4e8",
    ],
};

pub(super) const THEME_87: TerminalThemeSpec = TerminalThemeSpec {
    id: "system-eyehealth-light",
    name: "EyeHealth Light",
    is_dark: false,
    background: "#fffae8",
    foreground: "#8d634a",
    foreground_intense: None,
    cursor: "#ff9800",
    selection: "#ffe2b0",
    ansi: [
        "#434a54", "#da4453", "#37bc9b", "#ff9800",
        "#4a89dc", "#d770ad", "#3bafda", "#8cc152",
        "#656d78", "#ed5565", "#48cfad", "#ffb74d",
        "#5d9cec", "#ec87c0", "#4fc1e9", "#a0d468",
    ],
};

pub(super) const THEME_88: TerminalThemeSpec = TerminalThemeSpec {
    id: "system-eyehealth-dark",
    name: "EyeHealth Dark",
    is_dark: true,
    background: "#424242",
    foreground: "#ffffff",
    foreground_intense: None,
    cursor: "#ff9800",
    selection: "#825f2c",
    ansi: [
        "#e6e9ed", "#da4453", "#37bc9b", "#ff9800",
        "#4a89dc", "#d770ad", "#3bafda", "#8cc152",
        "#f5f7fa", "#ed5565", "#48cfad", "#ffb74d",
        "#5d9cec", "#ec87c0", "#4fc1e9", "#a0d468",
    ],
};

pub(super) const THEME_89: TerminalThemeSpec = TerminalThemeSpec {
    id: "system-flexoki-light",
    name: "Flexoki Light",
    is_dark: false,
    background: "#fffcf0",
    foreground: "#100f0f",
    foreground_intense: None,
    cursor: "#ad8301",
    selection: "#ebdfb7",
    ansi: [
        "#282726", "#af3029", "#66800b", "#ad8301",
        "#205ea6", "#a02f6f", "#24837b", "#878580",
        "#575653", "#c03e35", "#768d21", "#be9207",
        "#3171b2", "#b74583", "#2f968d", "#b7b5ac",
    ],
};

pub(super) const THEME_90: TerminalThemeSpec = TerminalThemeSpec {
    id: "system-flexoki-dark",
    name: "Flexoki Dark",
    is_dark: true,
    background: "#100f0f",
    foreground: "#cecdc3",
    foreground_intense: None,
    cursor: "#d0a215",
    selection: "#514111",
    ansi: [
        "#575653", "#d14d41", "#879a39", "#d0a215",
        "#4385be", "#ce5d97", "#3aa99f", "#878580",
        "#6f6e69", "#e8705f", "#a0af54", "#dfb431",
        "#66a0c8", "#e47da8", "#5abdac", "#b7b5ac",
    ],
};

pub(super) const THEME_91: TerminalThemeSpec = TerminalThemeSpec {
    id: "system-fox-light",
    name: "Fox Light",
    is_dark: false,
    background: "#f6f2ee",
    foreground: "#3d2b5a",
    foreground_intense: None,
    cursor: "#ac5402",
    selection: "#e4ccb5",
    ansi: [
        "#352c24", "#a5222f", "#396847", "#ac5402",
        "#2848a9", "#6e33ce", "#287980", "#bfb6ae",
        "#534c45", "#b3434e", "#577f63", "#b86e28",
        "#4863b6", "#8452d5", "#488d93", "#f4ece6",
    ],
};

pub(super) const THEME_92: TerminalThemeSpec = TerminalThemeSpec {
    id: "system-fox-dark",
    name: "Fox Dark",
    is_dark: true,
    background: "#192330",
    foreground: "#cdcecf",
    foreground_intense: None,
    cursor: "#63cdcf",
    selection: "#325d66",
    ansi: [
        "#393b44", "#c94f6d", "#81b29a", "#dbc074",
        "#719cd6", "#9d79d6", "#63cdcf", "#dfdfe0",
        "#575860", "#d16983", "#8ebaa4", "#e0c989",
        "#86abdc", "#baa1e2", "#7ad5d6", "#e4e4e5",
    ],
};

pub(super) const THEME_93: TerminalThemeSpec = TerminalThemeSpec {
    id: "system-garbage-oracle-light",
    name: "Garbage Oracle Light",
    is_dark: false,
    background: "#f2e2f1",
    foreground: "#870058",
    foreground_intense: None,
    cursor: "#7b3e19",
    selection: "#d5bbbd",
    ansi: [
        "#f2e2f1", "#a4303f", "#376954", "#734d90",
        "#684f54", "#7b3e19", "#3f59b7", "#96206e",
        "#e3c2db", "#2b5b75", "#3f59b7", "#734d90",
        "#684f54", "#7b3e19", "#3f59b7", "#870058",
    ],
};

pub(super) const THEME_94: TerminalThemeSpec = TerminalThemeSpec {
    id: "system-garbage-oracle-dark",
    name: "Garbage Oracle Dark",
    is_dark: true,
    background: "#371d32",
    foreground: "#f2e2f1",
    foreground_intense: None,
    cursor: "#aafdb0",
    selection: "#5e695d",
    ansi: [
        "#371d32", "#fb9495", "#c1edcc", "#a9cdd6",
        "#19d3db", "#aafdb0", "#b0c0bc", "#d7c6d6",
        "#52394d", "#bbbcf0", "#b0c0bc", "#a9cdd6",
        "#19d3db", "#aafdb0", "#b0c0bc", "#f2e2f1",
    ],
};

pub(super) const THEME_95: TerminalThemeSpec = TerminalThemeSpec {
    id: "system-github-light",
    name: "GitHub Light",
    is_dark: false,
    background: "#ffffff",
    foreground: "#1f2328",
    foreground_intense: None,
    cursor: "#0969da",
    selection: "#c4dbf6",
    ansi: [
        "#6e7781", "#cf222e", "#116329", "#9a6700",
        "#0969da", "#8250df", "#1b7c83", "#6e7781",
        "#57606a", "#a40e26", "#1a7f37", "#633c01",
        "#218bff", "#a475f9", "#3192aa", "#8c959f",
    ],
};

pub(super) const THEME_96: TerminalThemeSpec = TerminalThemeSpec {
    id: "system-github-dark",
    name: "GitHub Dark",
    is_dark: true,
    background: "#0d1117",
    foreground: "#e6edf3",
    foreground_intense: None,
    cursor: "#58a6ff",
    selection: "#274466",
    ansi: [
        "#484f58", "#ff7b72", "#3fb950", "#d29922",
        "#58a6ff", "#bc8cff", "#39c5cf", "#b1bac4",
        "#6e7681", "#ffa198", "#56d364", "#e3b341",
        "#79c0ff", "#d2a8ff", "#56d4dd", "#f0f6fc",
    ],
};

pub(super) const THEME_97: TerminalThemeSpec = TerminalThemeSpec {
    id: "system-gruvbox-material-light",
    name: "Gruvbox Material Light",
    is_dark: false,
    background: "#fbf1c7",
    foreground: "#654735",
    foreground_intense: None,
    cursor: "#b47109",
    selection: "#ead299",
    ansi: [
        "#4f3829", "#c14a4a", "#6c782e", "#b47109",
        "#45707a", "#945e80", "#4c7a5d", "#928374",
        "#654735", "#c14a4a", "#6c782e", "#b47109",
        "#45707a", "#945e80", "#4c7a5d", "#f2e5bc",
    ],
};

pub(super) const THEME_98: TerminalThemeSpec = TerminalThemeSpec {
    id: "system-gruvbox-material-dark",
    name: "Gruvbox Material Dark",
    is_dark: true,
    background: "#292828",
    foreground: "#d4be98",
    foreground_intense: None,
    cursor: "#ea6962",
    selection: "#6b3e3c",
    ansi: [
        "#32302f", "#ea6962", "#a9b665", "#d8a657",
        "#7daea3", "#d3869b", "#89b482", "#d4be98",
        "#928374", "#ea6962", "#a9b665", "#d8a657",
        "#7daea3", "#d3869b", "#89b482", "#ddc7a1",
    ],
};

pub(super) const THEME_99: TerminalThemeSpec = TerminalThemeSpec {
    id: "system-homebrew-light",
    name: "Homebrew Light",
    is_dark: false,
    background: "#eaf6ea",
    foreground: "#0d3f0d",
    foreground_intense: None,
    cursor: "#780078",
    selection: "#cfbbcf",
    ansi: [
        "#001800", "#7a0000", "#005800", "#585800",
        "#080878", "#780078", "#005868", "#484848",
        "#3c3c3c", "#a80000", "#007000", "#787800",
        "#0000a0", "#a000a0", "#009898", "#686868",
    ],
};

