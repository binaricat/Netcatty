// Generated from linux-command reference docs; Linux-only.
export default {
  name: "beep",
  description: "A command-line tool for controlling the PC speaker to emit beeps.",
  options: [
    { name: ["-h","--help"], description: "Show help information and exit." },
    { name: ["-v","-V","--version"], description: "Show version information and exit." },
    { name: ["-e","--device"], description: "Explicitly specify the device used to output the beep; without it, `beep` tries its internal device list in order until one succeeds.", args: { name: "DEVICE" } },
    { name: ["--debug","--verbose"], description: "Enable verbose output and show debug information." },
    { name: "-f", description: "Set the beep frequency in Hz; must satisfy 0 < FREQ < 20000. Floats are accepted but the kernel API rounds to an integer. Default: 440 Hz.", args: { name: "FREQ" } },
    { name: "-l", description: "Set the beep duration in ms. Default: 200 ms.", args: { name: "LEN" } },
    { name: "-r", description: "Set the repeat count for the current tone, including delays. Default: 1 (once, no repeats).", args: { name: "REPEATS" } },
    { name: "-d", description: "Set the delay between repeats in ms; do **not** add a delay after the last repeat. Default: 100 ms.", args: { name: "DELAY" } },
    { name: "-D", description: "Set the delay between repeats in ms and **also** add it after the last repeat. No delay by default.", args: { name: "DELAY" } },
    { name: ["-n","--new"], description: "Start defining a new tone. Each `-n` may be followed by new tone options; the new tone inherits defaults until overridden." },
    { name: "-s", description: "Put `beep` in input mode: read stdin, emit the current tone once per newline, and copy input unchanged to stdout." },
    { name: "-c", description: "Similar to `-s`, but trigger a beep on every character." },
  ],
};
