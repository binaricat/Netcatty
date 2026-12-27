import crypto from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';

function usage() {
  console.error('Usage: node .github/scripts/update-nix-release.js --artifacts <dir> --version <semver>');
}

function parseArgs(argv) {
  const args = {};
  for (let index = 2; index < argv.length; index += 1) {
    const arg = argv[index];
    if (arg === '--artifacts' || arg === '--version') {
      args[arg.slice(2)] = argv[index + 1];
      index += 1;
      continue;
    }
    usage();
    process.exit(2);
  }
  if (!args.artifacts || !args.version) {
    usage();
    process.exit(2);
  }
  return args;
}

function sriSha256(filePath) {
  const digest = crypto.createHash('sha256').update(fs.readFileSync(filePath)).digest('base64');
  return `sha256-${digest}`;
}

function findArtifact(artifactsDir, fileName) {
  const filePath = path.join(artifactsDir, fileName);
  if (!fs.existsSync(filePath)) {
    throw new Error(`Missing release artifact: ${filePath}`);
  }
  return filePath;
}

function findArmArtifact(artifactsDir, version) {
  const candidates = ['aarch64', 'arm64'].map(arch => ({
    arch,
    file: path.join(artifactsDir, `Netcatty-${version}-linux-${arch}.AppImage`),
  })).filter(candidate => fs.existsSync(candidate.file));
  if (candidates.length !== 1) {
    throw new Error(`Expected exactly one ARM Linux AppImage (aarch64 or legacy arm64), found ${candidates.length}`);
  }
  return candidates[0];
}

function renderReleaseNix({ version, x64Hash, arm64Hash, armArch }) {
  return `{
  version = "${version}";

  sources = {
    x86_64-linux = {
      appImageArch = "x86_64";
      hash = "${x64Hash}";
    };
    aarch64-linux = {
      appImageArch = "${armArch}";
      hash = "${arm64Hash}";
    };
  };
}
`;
}

const args = parseArgs(process.argv);
const version = args.version.replace(/^v/, '');

if (!/^(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)(-.+)?$/.test(version)) {
  throw new Error(`Expected semver version, got: ${args.version}`);
}

const x64AppImage = findArtifact(args.artifacts, `Netcatty-${version}-linux-x86_64.AppImage`);
const arm64AppImage = findArmArtifact(args.artifacts, version);

const releaseNix = renderReleaseNix({
  version,
  x64Hash: sriSha256(x64AppImage),
  arm64Hash: sriSha256(arm64AppImage.file),
  armArch: arm64AppImage.arch,
});

fs.writeFileSync('nix/release.nix', releaseNix);
console.log(`Updated nix/release.nix for Netcatty ${version}`);
