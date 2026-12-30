use super::TerminalThemeSpec;

pub(super) const THEME_100: TerminalThemeSpec = TerminalThemeSpec {
    id: "system-homebrew-dark",
    name: "Homebrew Dark",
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

pub(super) const THEME_101: TerminalThemeSpec = TerminalThemeSpec {
    id: "system-ic-orange-ppl-light",
    name: "IC Orange PPL Light",
    is_dark: false,
    background: "#f6f1ea",
    foreground: "#3f2a0d",
    foreground_intense: None,
    cursor: "#783000",
    selection: "#d8c3b2",
    ansi: [
        "#1a1000", "#882000", "#585000", "#785800",
        "#783000", "#b83000", "#886800", "#503010",
        "#483010", "#b04830", "#b0b000", "#c08800",
        "#a07030", "#c05818", "#986848", "#888888",
    ],
};

pub(super) const THEME_102: TerminalThemeSpec = TerminalThemeSpec {
    id: "system-ic-orange-ppl-dark",
    name: "IC Orange PPL Dark",
    is_dark: true,
    background: "#262626",
    foreground: "#ffcb83",
    foreground_intense: None,
    cursor: "#f79500",
    selection: "#6d4c19",
    ansi: [
        "#000000", "#c13900", "#a4a900", "#caaf00",
        "#bd6d00", "#fc5e00", "#f79500", "#ffc88a",
        "#6a4f2a", "#ff8c68", "#f6ff40", "#ffe36e",
        "#ffbe55", "#fc874f", "#c69752", "#fafaff",
    ],
};

pub(super) const THEME_103: TerminalThemeSpec = TerminalThemeSpec {
    id: "system-ikki-light",
    name: "IKKI Light",
    is_dark: false,
    background: "#fffcf4",
    foreground: "#8d634a",
    foreground_intense: None,
    cursor: "#ff9800",
    selection: "#ffe4b9",
    ansi: [
        "#434a54", "#da4453", "#37bc9b", "#ff9800",
        "#4a89dc", "#d770ad", "#3bafda", "#8cc152",
        "#656d78", "#ed5565", "#48cfad", "#ffb74d",
        "#5d9cec", "#ec87c0", "#4fc1e9", "#a0d468",
    ],
};

pub(super) const THEME_104: TerminalThemeSpec = TerminalThemeSpec {
    id: "system-ikki-dark",
    name: "IKKI Dark",
    is_dark: true,
    background: "#535353",
    foreground: "#d6d6d6",
    foreground_intense: None,
    cursor: "#ff9800",
    selection: "#8d6a37",
    ansi: [
        "#e6e9ed", "#da4453", "#37bc9b", "#ff9800",
        "#4a89dc", "#d770ad", "#3bafda", "#8cc152",
        "#f5f7fa", "#ed5565", "#48cfad", "#ffb74d",
        "#5d9cec", "#ec87c0", "#4fc1e9", "#a0d468",
    ],
};

pub(super) const THEME_105: TerminalThemeSpec = TerminalThemeSpec {
    id: "system-kanso-ink-light",
    name: "Kanso Ink Light",
    is_dark: false,
    background: "#f2f1ef",
    foreground: "#22262d",
    foreground_intense: None,
    cursor: "#c84053",
    selection: "#e8c7ca",
    ansi: [
        "#1f1f28", "#c84053", "#6f894e", "#77713f",
        "#4d699b", "#b35b79", "#597b75", "#22262d",
        "#6d6d69", "#d7474b", "#6e915f", "#836f4a",
        "#6693bf", "#624c83", "#5e857a", "#43436c",
    ],
};

pub(super) const THEME_106: TerminalThemeSpec = TerminalThemeSpec {
    id: "system-kanso-ink-dark",
    name: "Kanso Ink Dark",
    is_dark: true,
    background: "#14171d",
    foreground: "#c5c9c7",
    foreground_intense: None,
    cursor: "#c4b28a",
    selection: "#504c42",
    ansi: [
        "#22262d", "#c4746e", "#8a9a7b", "#c4b28a",
        "#8ba4b0", "#a292a3", "#8ea4a2", "#c5c9c7",
        "#9e9b93", "#e46876", "#87a987", "#e6c384",
        "#7fb4ca", "#938aa9", "#7aa89f", "#c5c9c7",
    ],
};

pub(super) const THEME_107: TerminalThemeSpec = TerminalThemeSpec {
    id: "system-kary-pro-colors-light",
    name: "Kary Pro Colors Light",
    is_dark: false,
    background: "#f0f6fb",
    foreground: "#3778b7",
    foreground_intense: None,
    cursor: "#a56416",
    selection: "#ded3c4",
    ansi: [
        "#1a1a1a", "#c94824", "#428226", "#a56416",
        "#3778b7", "#b052a1", "#3778b7", "#f7f7f7",
        "#9b9b9b", "#c94824", "#428226", "#a56416",
        "#3778b7", "#b052a1", "#3778b7", "#f7f7f7",
    ],
};

pub(super) const THEME_108: TerminalThemeSpec = TerminalThemeSpec {
    id: "system-kary-pro-colors-dark",
    name: "Kary Pro Colors Dark",
    is_dark: true,
    background: "#1a1a1a",
    foreground: "#cccccc",
    foreground_intense: None,
    cursor: "#d38569",
    selection: "#593e35",
    ansi: [
        "#1a1a1a", "#d38569", "#7da76f", "#bc9550",
        "#819dc2", "#b98eb2", "#819dc2", "#cccccc",
        "#474747", "#d38569", "#7da76f", "#bc9550",
        "#819dc2", "#b98eb2", "#819dc2", "#f7f7f7",
    ],
};

pub(super) const THEME_109: TerminalThemeSpec = TerminalThemeSpec {
    id: "system-light-purple-light",
    name: "Light purple Light",
    is_dark: false,
    background: "#efeae9",
    foreground: "#4e3163",
    foreground_intense: None,
    cursor: "#e0af02",
    selection: "#ebdcb2",
    ansi: [
        "#4e3163", "#de3d3b", "#08916a", "#e0af02",
        "#288ed7", "#d6438a", "#715ab1", "#e4e4e4",
        "#4e3163", "#de3d3b", "#08916a", "#b1951d",
        "#288ed7", "#d6438a", "#715ab1", "#e4e4e4",
    ],
};

pub(super) const THEME_110: TerminalThemeSpec = TerminalThemeSpec {
    id: "system-light-purple-dark",
    name: "Light purple Dark",
    is_dark: true,
    background: "#39293b",
    foreground: "#ffe3e3",
    foreground_intense: None,
    cursor: "#9ae0f0",
    selection: "#5a6779",
    ansi: [
        "#9c6f9f", "#e05470", "#a4bc77", "#ebb984",
        "#8078d1", "#eb579c", "#9ae0f0", "#ffe3e3",
        "#9c6f9f", "#ef4568", "#a7c966", "#f9b975",
        "#9994ff", "#e54386", "#87ddee", "#fff0f0",
    ],
};

pub(super) const THEME_111: TerminalThemeSpec = TerminalThemeSpec {
    id: "system-mondrian-light",
    name: "Mondrian Light",
    is_dark: false,
    background: "#ffffff",
    foreground: "#000000",
    foreground_intense: None,
    cursor: "#4285f4",
    selection: "#d2e2fc",
    ansi: [
        "#000000", "#db4437", "#0f9d58", "#f4b400",
        "#4285f4", "#db4437", "#4285f4", "#bfbfbf",
        "#000000", "#db4437", "#0f9d58", "#f4b400",
        "#4285f4", "#4285f4", "#0f9d58", "#ffffff",
    ],
};

pub(super) const THEME_112: TerminalThemeSpec = TerminalThemeSpec {
    id: "system-mondrian-dark",
    name: "Mondrian Dark",
    is_dark: true,
    background: "#1a1a2e",
    foreground: "#ffffff",
    foreground_intense: None,
    cursor: "#00acc1",
    selection: "#114c60",
    ansi: [
        "#1a1a2e", "#ea4335", "#34a853", "#fbbc04",
        "#4285f4", "#9c27b0", "#00acc1", "#bfbfbf",
        "#3a3a52", "#ff6b5b", "#57c276", "#ffd34e",
        "#669df6", "#ba68c8", "#4dd0e1", "#ffffff",
    ],
};

pub(super) const THEME_113: TerminalThemeSpec = TerminalThemeSpec {
    id: "system-monochrome-light",
    name: "Monochrome Light",
    is_dark: false,
    background: "#f1f5f9",
    foreground: "#0f172a",
    foreground_intense: None,
    cursor: "#0f172a",
    selection: "#bbc0c7",
    ansi: [
        "#f1f5f9", "#0f172a", "#69707d", "#0f172a",
        "#979ca6", "#0f172a", "#3c4353", "#0f172a",
        "#c4c9d0", "#0f172a", "#69707d", "#0f172a",
        "#979ca6", "#0f172a", "#3c4353", "#0f172a",
    ],
};

pub(super) const THEME_114: TerminalThemeSpec = TerminalThemeSpec {
    id: "system-monochrome-dark",
    name: "Monochrome Dark",
    is_dark: true,
    background: "#0f172a",
    foreground: "#f1f5f9",
    foreground_intense: None,
    cursor: "#f1f5f9",
    selection: "#5c6270",
    ansi: [
        "#0f172a", "#f1f5f9", "#979ca6", "#f1f5f9",
        "#69707d", "#f1f5f9", "#c4c9d0", "#f1f5f9",
        "#3c4353", "#f1f5f9", "#979ca6", "#f1f5f9",
        "#69707d", "#f1f5f9", "#c4c9d0", "#f1f5f9",
    ],
};

pub(super) const THEME_115: TerminalThemeSpec = TerminalThemeSpec {
    id: "system-monochrome-stone-light",
    name: "Monochrome Stone Light",
    is_dark: false,
    background: "#f5f5f4",
    foreground: "#1c1917",
    foreground_intense: None,
    cursor: "#1c1917",
    selection: "#c1c0bf",
    ansi: [
        "#f5f5f4", "#1c1917", "#73716f", "#1c1917",
        "#9e9d9c", "#1c1917", "#474543", "#1c1917",
        "#cac9c8", "#1c1917", "#73716f", "#1c1917",
        "#9e9d9c", "#1c1917", "#474543", "#1c1917",
    ],
};

pub(super) const THEME_116: TerminalThemeSpec = TerminalThemeSpec {
    id: "system-monochrome-stone-dark",
    name: "Monochrome Stone Dark",
    is_dark: true,
    background: "#1c1917",
    foreground: "#f5f5f4",
    foreground_intense: None,
    cursor: "#f5f5f4",
    selection: "#666462",
    ansi: [
        "#1c1917", "#f5f5f4", "#9e9d9c", "#f5f5f4",
        "#73716f", "#f5f5f4", "#cac9c8", "#f5f5f4",
        "#474543", "#f5f5f4", "#9e9d9c", "#f5f5f4",
        "#73716f", "#f5f5f4", "#cac9c8", "#f5f5f4",
    ],
};

pub(super) const THEME_117: TerminalThemeSpec = TerminalThemeSpec {
    id: "system-monokai-pro-spectrum-light",
    name: "Monokai Pro Spectrum Light",
    is_dark: false,
    background: "#f8efe7",
    foreground: "#2c232e",
    foreground_intense: None,
    cursor: "#b16803",
    selection: "#e7cfb0",
    ansi: [
        "#f8efe7", "#ce4770", "#218871", "#b16803",
        "#d4572b", "#6851a2", "#2473b6", "#2c232e",
        "#a59c9c", "#ce4770", "#218871", "#b16803",
        "#d4572b", "#6851a2", "#2473b6", "#2c232e",
    ],
};

pub(super) const THEME_118: TerminalThemeSpec = TerminalThemeSpec {
    id: "system-monokai-pro-spectrum-dark",
    name: "Monokai Pro Spectrum Dark",
    is_dark: true,
    background: "#222222",
    foreground: "#f7f1ff",
    foreground_intense: None,
    cursor: "#fd9353",
    selection: "#6c4833",
    ansi: [
        "#222222", "#fc618d", "#7bd88f", "#fce566",
        "#fd9353", "#948ae3", "#5ad4e6", "#f7f1ff",
        "#69676c", "#fc618d", "#7bd88f", "#fce566",
        "#fd9353", "#948ae3", "#5ad4e6", "#f7f1ff",
    ],
};

pub(super) const THEME_119: TerminalThemeSpec = TerminalThemeSpec {
    id: "system-monospace-light",
    name: "Monospace Light",
    is_dark: false,
    background: "#ffffff",
    foreground: "#1f2939",
    foreground_intense: None,
    cursor: "#0075a2",
    selection: "#c2dee9",
    ansi: [
        "#333e4f", "#d03941", "#007b49", "#a65921",
        "#3c60dd", "#6f4cde", "#0075a2", "#5d6a7d",
        "#000000", "#a52430", "#00522f", "#904b1a",
        "#002487", "#4d21bb", "#00607e", "#475365",
    ],
};

pub(super) const THEME_120: TerminalThemeSpec = TerminalThemeSpec {
    id: "system-monospace-dark",
    name: "Monospace Dark",
    is_dark: true,
    background: "#171f2b",
    foreground: "#d9dfe7",
    foreground_intense: None,
    cursor: "#708fff",
    selection: "#354573",
    ansi: [
        "#738295", "#f76769", "#17b877", "#ffa23e",
        "#708fff", "#a87ffb", "#25a6e9", "#a4afbd",
        "#8b98a9", "#fc8f8e", "#66ce98", "#ffc26e",
        "#a2b6ff", "#c8aaff", "#71c2ee", "#fafbfe",
    ],
};

pub(super) const THEME_121: TerminalThemeSpec = TerminalThemeSpec {
    id: "system-noctis-azureus-light",
    name: "Noctis Azureus Light",
    is_dark: false,
    background: "#fef8ec",
    foreground: "#005661",
    foreground_intense: None,
    cursor: "#0094f0",
    selection: "#c1e0ed",
    ansi: [
        "#003b42", "#e34e1c", "#00b368", "#f49725",
        "#0094f0", "#ff5792", "#00bdd6", "#8ca6a6",
        "#004d57", "#ff4000", "#00d17a", "#ff8c00",
        "#0fa3ff", "#ff6b9f", "#00cbe6", "#bbc3c4",
    ],
};

pub(super) const THEME_122: TerminalThemeSpec = TerminalThemeSpec {
    id: "system-noctis-azureus-dark",
    name: "Noctis Azureus Dark",
    is_dark: true,
    background: "#07273b",
    foreground: "#becfda",
    foreground_intense: None,
    cursor: "#49d6e9",
    selection: "#1d6376",
    ansi: [
        "#28353e", "#e66533", "#49e9a6", "#e4b781",
        "#49ace9", "#df769b", "#49d6e9", "#aec3d0",
        "#475e6c", "#e97749", "#60ebb1", "#e69533",
        "#60b6eb", "#e798b3", "#60dbeb", "#becfda",
    ],
};

pub(super) const THEME_123: TerminalThemeSpec = TerminalThemeSpec {
    id: "system-noctis-hibernus-light",
    name: "Noctis Hibernus Light",
    is_dark: false,
    background: "#f4f6f6",
    foreground: "#005661",
    foreground_intense: None,
    cursor: "#0094f0",
    selection: "#b9def5",
    ansi: [
        "#003b42", "#e34e1c", "#00b368", "#f49725",
        "#0094f0", "#ff5792", "#00bdd6", "#8ca6a6",
        "#004d57", "#ff4000", "#00d17a", "#ff8c00",
        "#0fa3ff", "#ff6b9f", "#00cbe6", "#bbc3c4",
    ],
};

pub(super) const THEME_124: TerminalThemeSpec = TerminalThemeSpec {
    id: "system-noctis-hibernus-dark",
    name: "Noctis Hibernus Dark",
    is_dark: true,
    background: "#292640",
    foreground: "#c5c2d6",
    foreground_intense: None,
    cursor: "#49d6e9",
    selection: "#346279",
    ansi: [
        "#302f3d", "#e66533", "#49e9a6", "#e4b781",
        "#49ace9", "#df769b", "#49d6e9", "#b6b3cc",
        "#504e65", "#e97749", "#60ebb1", "#e69533",
        "#60b6eb", "#e798b3", "#60dbeb", "#c5c2d6",
    ],
};

pub(super) const THEME_125: TerminalThemeSpec = TerminalThemeSpec {
    id: "system-noir-essence-light",
    name: "Noir Essence Light",
    is_dark: false,
    background: "#f7f3ea",
    foreground: "#000000",
    foreground_intense: None,
    cursor: "#7a6e00",
    selection: "#d9d3b2",
    ansi: [
        "#111314", "#d15f59", "#a9b665", "#7a6e00",
        "#699289", "#c47d90", "#81a97a", "#c7c3ba",
        "#666666", "#ea6962", "#a9b665", "#eadb62",
        "#7daea3", "#d3869b", "#89b482", "#b4b1aa",
    ],
};

pub(super) const THEME_126: TerminalThemeSpec = TerminalThemeSpec {
    id: "system-noir-essence-dark",
    name: "Noir Essence Dark",
    is_dark: true,
    background: "#111314",
    foreground: "#f7f3ea",
    foreground_intense: None,
    cursor: "#e78a4e",
    selection: "#5a3b28",
    ansi: [
        "#2b2d2d", "#ea6962", "#89b482", "#e78a4e",
        "#7daea3", "#d3869b", "#a9b665", "#f7f3ea",
        "#434545", "#ea6962", "#89b482", "#e78a4e",
        "#7daea3", "#d3869b", "#a9b665", "#f7f3ea",
    ],
};

pub(super) const THEME_127: TerminalThemeSpec = TerminalThemeSpec {
    id: "system-nord-midnight-light",
    name: "Nord Midnight Light",
    is_dark: false,
    background: "#eceff4",
    foreground: "#2e3440",
    foreground_intense: None,
    cursor: "#0d7d8c",
    selection: "#b6d4db",
    ansi: [
        "#3b4252", "#bf616a", "#6b8b4f", "#b8941e",
        "#3b5e85", "#8b5e84", "#0d7d8c", "#e5e9f0",
        "#4c566a", "#bf616a", "#a3be8c", "#ebcb8b",
        "#5e81ac", "#b48ead", "#88c0d0", "#eceff4",
    ],
};

pub(super) const THEME_128: TerminalThemeSpec = TerminalThemeSpec {
    id: "system-nord-midnight-dark",
    name: "Nord Midnight Dark",
    is_dark: true,
    background: "#1a1d23",
    foreground: "#d8dee9",
    foreground_intense: None,
    cursor: "#ebcb8b",
    selection: "#615846",
    ansi: [
        "#3b4252", "#bf616a", "#a3be8c", "#ebcb8b",
        "#81a1c1", "#b48ead", "#88c0d0", "#e5e9f0",
        "#4c566a", "#bf616a", "#a3be8c", "#ebcb8b",
        "#81a1c1", "#b48ead", "#8fbcbb", "#eceff4",
    ],
};

pub(super) const THEME_129: TerminalThemeSpec = TerminalThemeSpec {
    id: "system-notionish-light",
    name: "Notionish Light",
    is_dark: false,
    background: "#ffffff",
    foreground: "#191918",
    foreground_intense: None,
    cursor: "#0075de",
    selection: "#c2def7",
    ansi: [
        "#191918", "#e32d14", "#14832b", "#e89d01",
        "#0075de", "#7237ae", "#0a7b77", "#615d59",
        "#494744", "#f64932", "#1aae39", "#ffb110",
        "#097fe8", "#9849e8", "#27918d", "#a39e98",
    ],
};

pub(super) const THEME_130: TerminalThemeSpec = TerminalThemeSpec {
    id: "system-notionish-dark",
    name: "Notionish Dark",
    is_dark: true,
    background: "#191918",
    foreground: "#f6f5f4",
    foreground_intense: None,
    cursor: "#ffc95e",
    selection: "#675530",
    ansi: [
        "#494744", "#f77463", "#68ce7e", "#ffc95e",
        "#62aef0", "#ad6ded", "#2a9d99", "#a39e98",
        "#615d59", "#ff8b7c", "#abe5b8", "#ffd786",
        "#93cdfe", "#d6b6f6", "#83cbc9", "#dfdcd9",
    ],
};

pub(super) const THEME_131: TerminalThemeSpec = TerminalThemeSpec {
    id: "system-phonebook-light",
    name: "Phonebook Light",
    is_dark: false,
    background: "#e4d7c4",
    foreground: "#4a341c",
    foreground_intense: None,
    cursor: "#00acc1",
    selection: "#adcdc3",
    ansi: [
        "#231e1a", "#f54e42", "#2f9369", "#d69a00",
        "#1e88e5", "#6547b8", "#00acc1", "#eee7dd",
        "#666666", "#db6057", "#42b885", "#d69a00",
        "#64b5f6", "#a993e6", "#00bcd4", "#f7f3ee",
    ],
};

pub(super) const THEME_132: TerminalThemeSpec = TerminalThemeSpec {
    id: "system-phonebook-dark",
    name: "Phonebook Dark",
    is_dark: true,
    background: "#2c2621",
    foreground: "#e7c56f",
    foreground_intense: None,
    cursor: "#00acc1",
    selection: "#1d5457",
    ansi: [
        "#231e1a", "#f54e42", "#27a06c", "#ebc300",
        "#1e88e5", "#6547b8", "#00acc1", "#dedede",
        "#666666", "#db6057", "#38d687", "#f8d668",
        "#64b5f6", "#a993e6", "#00bcd4", "#ffffff",
    ],
};

pub(super) const THEME_133: TerminalThemeSpec = TerminalThemeSpec {
    id: "system-polychrome-light",
    name: "Polychrome Light",
    is_dark: false,
    background: "#fbfaf9",
    foreground: "#502db4",
    foreground_intense: None,
    cursor: "#6b3df1",
    selection: "#d8cdf7",
    ansi: [
        "#d1c2f9", "#f42a2a", "#6b3df1", "#a97e50",
        "#502db4", "#a97e50", "#9e7ff5", "#f5f5f5",
        "#bda58c", "#a97e50", "#6b3df1", "#bda58c",
        "#351e78", "#bda58c", "#351e78", "#000000",
    ],
};

pub(super) const THEME_134: TerminalThemeSpec = TerminalThemeSpec {
    id: "system-polychrome-dark",
    name: "Polychrome Dark",
    is_dark: true,
    background: "#2a2833",
    foreground: "#bbb4d8",
    foreground_intense: None,
    cursor: "#ffe685",
    selection: "#72694f",
    ansi: [
        "#484459", "#ff6347", "#a59ccc", "#ffe685",
        "#bbb4d8", "#ffe685", "#767092", "#f5f5f5",
        "#b7a870", "#ffe685", "#a59ccc", "#b7a870",
        "#d2cde5", "#b7a870", "#d2cde5", "#ffffff",
    ],
};

pub(super) const THEME_135: TerminalThemeSpec = TerminalThemeSpec {
    id: "system-purplepeter-light",
    name: "Purplepeter Light",
    is_dark: false,
    background: "#f0ecf7",
    foreground: "#1e113b",
    foreground_intense: None,
    cursor: "#0d7d94",
    selection: "#bad1df",
    ansi: [
        "#080010", "#b04848", "#487040", "#806848",
        "#0d7d94", "#883878", "#583898", "#704838",
        "#383050", "#c06058", "#687858", "#b09068",
        "#3880a0", "#785890", "#6868a0", "#786878",
    ],
};

pub(super) const THEME_136: TerminalThemeSpec = TerminalThemeSpec {
    id: "system-purplepeter-dark",
    name: "Purplepeter Dark",
    is_dark: true,
    background: "#2a1a4a",
    foreground: "#ece7fa",
    foreground_intense: None,
    cursor: "#ba8cff",
    selection: "#5b4188",
    ansi: [
        "#0a0520", "#ff796d", "#99b481", "#efdfac",
        "#66d9ef", "#e78fcd", "#ba8cff", "#ffba81",
        "#504b63", "#f99f92", "#b4be8f", "#f2e9bf",
        "#79daed", "#ba91d4", "#a0a0d6", "#b9aed3",
    ],
};

pub(super) const THEME_137: TerminalThemeSpec = TerminalThemeSpec {
    id: "system-rainglow-codecourse-light",
    name: "Rainglow Codecourse Light",
    is_dark: false,
    background: "#ffffff",
    foreground: "#547f91",
    foreground_intense: None,
    cursor: "#1ea8fc",
    selection: "#c9eafe",
    ansi: [
        "#ffffff", "#ba0e2e", "#1ea8fc", "#5dcdfd",
        "#547f91", "#1ea8fc", "#5dcdfd", "#5d8da1",
        "#ffffff", "#f03e5f", "#83cffd", "#c2ecfe",
        "#8eafbd", "#83cffd", "#c2ecfe", "#8eafbd",
    ],
};

pub(super) const THEME_138: TerminalThemeSpec = TerminalThemeSpec {
    id: "system-rainglow-codecourse-dark",
    name: "Rainglow Codecourse Dark",
    is_dark: true,
    background: "#05080a",
    foreground: "#b6ced8",
    foreground_intense: None,
    cursor: "#1ea8fc",
    selection: "#0e3e5c",
    ansi: [
        "#0d161b", "#ba0e2e", "#1ea8fc", "#5dcdfd",
        "#ffffff", "#1ea8fc", "#5dcdfd", "#c7d9e1",
        "#273e4e", "#f03e5f", "#83cffd", "#c2ecfe",
        "#ffffff", "#83cffd", "#c2ecfe", "#f8fbfc",
    ],
};

pub(super) const THEME_139: TerminalThemeSpec = TerminalThemeSpec {
    id: "system-rainglow-crisp-light",
    name: "Rainglow Crisp Light",
    is_dark: false,
    background: "#ffffff",
    foreground: "#221a22",
    foreground_intense: None,
    cursor: "#fc6a0f",
    selection: "#fedbc5",
    ansi: [
        "#ffffff", "#ba0e2e", "#99769b", "#765478",
        "#fc6a0f", "#fc6a0f", "#99769b", "#302530",
        "#ffffff", "#f03e5f", "#c5b1c6", "#a987ab",
        "#fda974", "#fda974", "#c5b1c6", "#5c465c",
    ],
};

pub(super) const THEME_140: TerminalThemeSpec = TerminalThemeSpec {
    id: "system-rainglow-crisp-dark",
    name: "Rainglow Crisp Dark",
    is_dark: true,
    background: "#0c090c",
    foreground: "#ffffff",
    foreground_intense: None,
    cursor: "#fc6a0f",
    selection: "#5e2a0d",
    ansi: [
        "#1b141b", "#ba0e2e", "#cba0cd", "#765478",
        "#fc6a0f", "#fc6a0f", "#cba0cd", "#ffffff",
        "#463546", "#f03e5f", "#f0e3f0", "#a987ab",
        "#fda974", "#fda974", "#f0e3f0", "#ffffff",
    ],
};

pub(super) const THEME_141: TerminalThemeSpec = TerminalThemeSpec {
    id: "system-rainglow-lavender-light",
    name: "Rainglow Lavender Light",
    is_dark: false,
    background: "#ffffff",
    foreground: "#29222e",
    foreground_intense: None,
    cursor: "#b657ff",
    selection: "#edd7ff",
    ansi: [
        "#ffffff", "#ba0e2e", "#a29dfa", "#b657ff",
        "#f5b0ef", "#8e6da6", "#8e69c9", "#362d3d",
        "#ffffff", "#f03e5f", "#fefeff", "#e2bdff",
        "#ffffff", "#bfaccd", "#c7b4e4", "#5d4d69",
    ],
};

pub(super) const THEME_142: TerminalThemeSpec = TerminalThemeSpec {
    id: "system-rainglow-lavender-dark",
    name: "Rainglow Lavender Dark",
    is_dark: true,
    background: "#080709",
    foreground: "#e0ceed",
    foreground_intense: None,
    cursor: "#b657ff",
    selection: "#43225d",
    ansi: [
        "#151217", "#ba0e2e", "#a29dfa", "#b657ff",
        "#f5b0ef", "#8e6da6", "#8e69c9", "#ece1f4",
        "#3b3442", "#f03e5f", "#fefeff", "#e2bdff",
        "#ffffff", "#bfaccd", "#c7b4e4", "#ffffff",
    ],
};

pub(super) const THEME_143: TerminalThemeSpec = TerminalThemeSpec {
    id: "system-remedy-tilted-light",
    name: "Remedy Tilted Light",
    is_dark: false,
    background: "#fef8eb",
    foreground: "#563d0e",
    foreground_intense: None,
    cursor: "#de935f",
    selection: "#f6e0c9",
    ansi: [
        "#282a2e", "#a54242", "#8c9440", "#de935f",
        "#5f819d", "#85678f", "#5e8d87", "#707880",
        "#9ca19e", "#cc6666", "#b5bd68", "#d79a22",
        "#81a2be", "#b294bb", "#8abeb7", "#535961",
    ],
};

pub(super) const THEME_144: TerminalThemeSpec = TerminalThemeSpec {
    id: "system-remedy-tilted-dark",
    name: "Remedy Tilted Dark",
    is_dark: true,
    background: "#3f3433",
    foreground: "#f7e0b4",
    foreground_intense: None,
    cursor: "#de935f",
    selection: "#755442",
    ansi: [
        "#282a2e", "#a54242", "#8c9440", "#de935f",
        "#5f819d", "#85678f", "#5e8d87", "#707880",
        "#535961", "#cc6666", "#b5bd68", "#f0c674",
        "#81a2be", "#b294bb", "#8abeb7", "#eeefee",
    ],
};

pub(super) const THEME_145: TerminalThemeSpec = TerminalThemeSpec {
    id: "system-rose-pine-light",
    name: "Rosé Pine Light",
    is_dark: false,
    background: "#faf4ed",
    foreground: "#575279",
    foreground_intense: None,
    cursor: "#ea9d34",
    selection: "#f6dfc1",
    ansi: [
        "#f2e9e1", "#b4637a", "#286983", "#ea9d34",
        "#56949f", "#907aa9", "#d7827e", "#575279",
        "#797593", "#b4637a", "#286983", "#ea9d34",
        "#56949f", "#907aa9", "#d7827e", "#575279",
    ],
};

pub(super) const THEME_146: TerminalThemeSpec = TerminalThemeSpec {
    id: "system-rose-pine-dark",
    name: "Rosé Pine Dark",
    is_dark: true,
    background: "#191724",
    foreground: "#e0def4",
    foreground_intense: None,
    cursor: "#f6c177",
    selection: "#645140",
    ansi: [
        "#26233a", "#eb6f92", "#31748f", "#f6c177",
        "#9ccfd8", "#c4a7e7", "#ebbcba", "#e0def4",
        "#908caa", "#eb6f92", "#31748f", "#f6c177",
        "#9ccfd8", "#c4a7e7", "#ebbcba", "#e0def4",
    ],
};

pub(super) const THEME_147: TerminalThemeSpec = TerminalThemeSpec {
    id: "system-selene-selenized-light",
    name: "Selene Selenized Light",
    is_dark: false,
    background: "#fef3da",
    foreground: "#384c52",
    foreground_intense: None,
    cursor: "#0073d2",
    selection: "#c1d4d8",
    ansi: [
        "#f0e4cc", "#d4212b", "#539100", "#b38800",
        "#0073d2", "#cb4c99", "#009c8f", "#52666d",
        "#fef3da", "#c75d20", "#539100", "#b38800",
        "#0073d2", "#7d64c5", "#0073d2", "#384c52",
    ],
};

pub(super) const THEME_148: TerminalThemeSpec = TerminalThemeSpec {
    id: "system-selene-selenized-dark",
    name: "Selene Selenized Dark",
    is_dark: true,
    background: "#053d48",
    foreground: "#c8d7d8",
    foreground_intense: None,
    cursor: "#0096f5",
    selection: "#035b83",
    ansi: [
        "#0e4956", "#fd564e", "#80b83c", "#e3b230",
        "#0096f5", "#f176bd", "#39c7b9", "#adbcbc",
        "#053d48", "#f38649", "#80b83c", "#e3b230",
        "#0096f5", "#a58cec", "#0096f5", "#c8d7d8",
    ],
};

pub(super) const THEME_149: TerminalThemeSpec = TerminalThemeSpec {
    id: "system-soft-color-light",
    name: "Soft Color Light",
    is_dark: false,
    background: "#f8fff3",
    foreground: "#5a5a5a",
    foreground_intense: None,
    cursor: "#0451a5",
    selection: "#bdd5e0",
    ansi: [
        "#000000", "#cd3131", "#00bc00", "#949800",
        "#0451a5", "#bc05bc", "#0598bc", "#555555",
        "#666666", "#cd3131", "#14ce14", "#b5ba00",
        "#0451a5", "#bc05bc", "#0598bc", "#a5a5a5",
    ],
};

