"""Read verified local releases. Never load Squirrel or run the applications."""
from pathlib import Path
import runpy
import subprocess
import sys
import tempfile


def inspect(app, version, runtime, arch):
    resources = app / 'Contents/Resources'
    config = (resources / 'app-update.yml').read_text().splitlines()
    for line in ['owner: binaricat', 'repo: Netcatty', 'provider: github', 'releaseType: release']:
        assert line in config
    subprocess.run(['node', Path(__file__).with_suffix('.cjs'), runtime, resources / 'app.asar', version], check=True)
    framework = app / 'Contents/Frameworks/Squirrel.framework'
    code = subprocess.check_output(['xcrun', 'llvm-objdump', '--macho', '--disassemble', '--no-show-raw-insn',
                                    framework / 'Versions/A/Squirrel'], text=True)
    end = code.index('Objc cfstring ref: @"ProgramArguments"')
    start = code.rindex('Objc selector ref: bundleForClass:', 0, end)
    excerpt = code[code.rindex('\n', 0, start):code.index('\n', end + 150)]
    offset = 0
    for marker in ['URLForResource:withExtension:', '@"ShipIt"', 'selector ref: path',
                   'selector ref: addObject:', '@"ProgramArguments"']:
        offset = excerpt.index(marker, offset) + len(marker)
    print(version, arch, 'static launcher evidence:', excerpt, flush=True)
    # Bundle(path:) is an approximation of bundleForClass:, not a launchd observation.
    subprocess.run(['/usr/bin/swift', '-e', '''
        import Foundation
        let bundle = Bundle(path: CommandLine.arguments[1])!
        precondition(!bundle.isLoaded)
        let url = bundle.url(forResource: "ShipIt", withExtension: nil)!
        precondition(!bundle.isLoaded)
        print("Foundation lookup:", url.path, "canonical:", url.resolvingSymlinksInPath().path)
        precondition(url.resolvingSymlinksInPath().path.hasSuffix("/Squirrel.framework/Versions/A/Resources/ShipIt"))
    ''', framework], check=True)


if __name__ == '__main__':
    if sys.platform != 'darwin' or not __debug__:
        sys.exit('Requires macOS and Python assertions')
    media = runpy.run_path(str(Path(__file__).resolve().parents[1] / 'preflight-macos-upgrade.py'))
    for version in ('1.2.3', '1.2.4'):
        directory = Path(sys.argv[1]) / version
        found, files = media['manifest'](directory, reference=True)
        assert found == version
        for arch in ('arm64', 'x64'):
            archive = directory / f'Netcatty-{version}-mac-{arch}.zip'
            media['media'](archive, files[archive.name])
            with tempfile.TemporaryDirectory() as root:
                app = media['unpack'](archive, Path(root))
                subprocess.run(['codesign', '--verify', '--deep', '--strict', '-R=' + media['TEAM'], app], check=True)
                inspect(app, version, sys.argv[2], arch)
