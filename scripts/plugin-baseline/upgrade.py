"""Check local GPUI package replacement using only disposable builds and profiles."""
import json
import os
from pathlib import Path
import runpy
import shutil
import subprocess
import sys
import tempfile
import zipfile

HERE = Path(__file__).resolve().parent
PREFIX = 'shell::plugin_settings_tests::'


def run(directory, case, **options):
    result = subprocess.run(
        [os.environ['NETCATTY_TEST_BINARY'], '--ignored', '--exact', PREFIX + case,
         '--nocapture', '--test-threads=1'],
        env=dict(os.environ, NETCATTY_SOURCE_PACKAGES=str(directory), **options),
        stdout=subprocess.PIPE, text=True, timeout=120)
    print(result.stdout, flush=True)
    result.check_returncode()
    if 'test result: ok. 1 passed;' not in result.stdout:
        raise RuntimeError('missing transition test ' + case)


def transition(profile, phase, directory):
    run(directory, 'source_upgrade::database_package_transition',
        NETCATTY_UPGRADE_PROFILE=profile, NETCATTY_UPGRADE_PHASE=phase)


def check(root):
    os.environ['NETCATTY_UPGRADE_PACKAGES'] = str(root)
    with tempfile.TemporaryDirectory(prefix='upgrade-profile-') as tmp:
        directory = Path(tmp).resolve()
        for package in ('database.ncpkg', 'monitor.ncpkg'):
            shutil.copyfile(root / 'original' / package, directory / package)
        run(directory, 'source_upgrade::settings_local_pair_transition')
        run(directory, 'source_upgrade::settings_pending_transition')
        run(directory, 'source_monitor::monitor_package_transition')
        run(directory, 'source_monitor::monitor_ambiguous_transition')
        run(directory, 'source_monitor::monitor_ambiguous_transition',
            NETCATTY_UPGRADE_PACKAGES=str(root / 'delayed'), NETCATTY_MONITOR_HOLD='1')
        run(directory, 'source_monitor::monitor_mixed_transition')
        run(directory, 'source_monitor::monitor_legacy_group_transition')
        run(directory, 'source_monitor::monitor_incomplete_transition')
        drafts = 'source_live::cold_drafts::original_sqlite_cold_drafts'
        run(directory, drafts, NETCATTY_DRAFT_PHASE='save')
        for phase in ('forward', 'rollback'):
            transition('drafts', phase, directory)
            run(directory, drafts, NETCATTY_DRAFT_PHASE='restore')

        sqlite = runpy.run_path(str(HERE / 'db/sqlite-file.py'))
        os.environ['NETCATTY_SOURCE_PACKAGES'] = str(root / 'original')
        sqlite['exercise'](directory, False, replace_package=lambda phase: transition('file', phase, directory))


def delayed_monitor(source, probe, root, package):
    # Widen the mouse-down window in a separate fixture only.
    delayed = root / 'delayed'
    for folder in ('original', 'collision', 'next'):
        (delayed / folder).mkdir(parents=True)
        if folder != 'next':
            shutil.copyfile(root / folder / package, delayed / folder / package)
    engine = source / 'src/services/monitorEngine.ts'
    saved = engine.read_bytes()
    schedule = b'this.#scheduleNext(entry, 0);'
    if saved.count(schedule) != 1:
        raise RuntimeError('expected one initial Monitor sample')
    try:
        engine.write_bytes(saved.replace(schedule, b'this.#scheduleNext(entry, 800);'))
        subprocess.run(['node', probe, source, delayed / 'next' / package, '--release'], check=True)
    finally:
        engine.write_bytes(saved)


def build(work, probe, root):
    for folder in ('original', 'collision', 'next'):
        (root / folder).mkdir()
    for name, version in [('monitor', '0.2.7-gpui.1'), ('database', '0.3.7-gpui.1')]:
        package = name + '.ncpkg'
        shutil.copyfile(Path(os.environ['NETCATTY_ORIGINAL_PACKAGES']) / package, root / 'original' / package)
        shutil.copyfile(work / package, root / 'collision' / package)
        # Only the disposable, patched source in build-repaired.sh is versioned.
        manifest = work / name / 'netcatty.plugin.json'
        saved = manifest.read_bytes()
        try:
            data = json.loads(saved)
            data['version'] = version
            manifest.write_text(json.dumps(data, ensure_ascii=False))
            subprocess.run(['node', probe, work / name, root / 'next' / package, '--release'], check=True)
            if name == 'monitor':
                delayed_monitor(work / name, probe, root, package)
        finally:
            manifest.write_bytes(saved)
        with zipfile.ZipFile(root / 'collision' / package) as old, zipfile.ZipFile(root / 'next' / package) as new:
            expected = json.loads(old.read('netcatty.plugin.json'))
            expected['version'] = version
            assert json.loads(new.read('netcatty.plugin.json')) == expected, 'unexpected declaration change'


if __name__ == '__main__':
    work, probe = map(Path, sys.argv[1:])
    root = work / 'upgrade'
    root.mkdir()
    build(work, probe, root)
    check(root)
