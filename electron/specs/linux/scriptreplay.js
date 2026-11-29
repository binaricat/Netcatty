// Generated from linux-command reference docs; Linux-only.
export default {
  name: "scriptreplay",
  description: "Replay all operations of a recorded terminal session",
  options: [
    { name: ["-t","--timing"], description: "The name of the file that records the timing log", args: { name: "file" } },
    { name: ["-s","--typescript"], description: "The name of the log file that records terminal data", args: { name: "file" } },
    { name: ["-d","--divisor"], description: "Playback speed multiplier dividing all timing intervals by number; `-d 2` is 2x speed, `-d 0.1` is 10x slower", args: { name: "number" } },
    { name: ["-m","--maxdelay"], description: "Maximum delay between commands in seconds; larger gaps are replayed at this value", args: { name: "number" } },
    { name: ["-V","--version"], description: "Display version information and exit" },
    { name: ["-h","--help"], description: "Display help text and exit" },
  ],
};
