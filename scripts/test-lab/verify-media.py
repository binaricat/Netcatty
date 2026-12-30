"""Build and verify synthetic desktop recordings on macOS or isolated Linux."""
import hashlib
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile

ROOT = Path(__file__).resolve().parents[2]
TESTS = (
    'runtime::rdp_vnc_runtime::recording::tests::recorded_opus_contains_the_remote_samples_and_obeys_audio_preference',
    'runtime::rdp_vnc_runtime::recording::tests::recording_caps_hidpi_and_letterboxes_resized_frames',
    'runtime::rdp_vnc_runtime::tests::rgba_to_gpui_render_image_swaps_to_bgra',
    'shell::desktop_playback::tests::desktop_recording_settings_apply_live_and_protect_saved_media',
)


def digest(path):
    sha = hashlib.sha256()
    with path.open('rb') as file:
        for chunk in iter(lambda: file.read(1024 * 1024), b''):
            sha.update(chunk)
    return sha.hexdigest()


def verify(binary, root):
    env = dict(HOME=str(root), TMPDIR=str(root), PATH=os.environ['PATH'], LANG='en_US.UTF-8')
    sandbox = []
    if sys.platform == 'darwin':
        sandbox = ['sandbox-exec', '-D', f'TMP={root}', '-D', f'LIB={Path.home()}/Library',
                   '-p', '(version 1)(allow default)(deny network*)(deny mach-lookup)'
                   '(deny file-read* (subpath (param "LIB")))'
                   '(deny file-write* (require-not (subpath (param "TMP"))))'
                   '(allow file-write* (subpath "/dev"))']
    before = digest(binary)
    print(f'executable={binary} sha256={before}', flush=True)
    result = subprocess.run([*sandbox, str(binary), '--exact', *TESTS, '--test-threads=1',
                             '--show-output', '--format=pretty', '--color=never'],
                            cwd=root, env=env, stdout=subprocess.PIPE, text=True)
    print(result.stdout, end='')
    result.check_returncode()
    lines = result.stdout.splitlines()
    for name in TESTS:
        if lines.count(f'test {name} ... ok') != 1:
            sys.exit(f'Missing successful test: {name}')
    for enabled in ('true', 'false'):
        if not any(line.startswith(f'recorded-media audio={enabled} ') for line in lines):
            sys.exit(f'Missing media evidence for audio={enabled}; check the test artifact')
    if digest(binary) != before:
        sys.exit('Test executable changed during verification')


def main():
    if len(sys.argv) != 1 or sys.platform not in ('linux', 'darwin'):
        sys.exit('Run verify-media.py without arguments on macOS or isolated Linux')
    for tool in ('ffmpeg', 'ffprobe'):
        path = shutil.which(tool)
        if not path:
            sys.exit(f'Missing dependency: {tool}. Install FFmpeg and put both tools on PATH.')
        print(path, subprocess.check_output([path, '-version'], text=True).splitlines()[0])
    revision = subprocess.check_output(['git', 'rev-parse', 'HEAD'], cwd=ROOT, text=True).strip()
    dirty = subprocess.check_output(['git', 'status', '--porcelain'], cwd=ROOT)
    print(f'revision={revision} dirty={bool(dirty)}', flush=True)
    launcher = 'dev-macos.py' if sys.platform == 'darwin' else 'dev-linux.py'
    path = subprocess.check_output([sys.executable, ROOT / 'scripts' / launcher, 'test',
                                    '--offline', '--print-test-binary'], cwd=ROOT, text=True).strip()
    binary = Path(path)
    if not binary.is_absolute() or not binary.is_file() or not binary.name.startswith('netcatty_gpui-'):
        sys.exit(f'Unexpected Cargo test artifact: {path!r}')
    with tempfile.TemporaryDirectory(prefix='netcatty-media-') as tmp:
        verify(binary, Path(tmp).resolve())
    print('Synthetic media verification passed')


if __name__ == '__main__':
    main()
