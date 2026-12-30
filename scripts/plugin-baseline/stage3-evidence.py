"""Read-only inventory for PLUGIN-STAGE3-EVIDENCE.md. No app launch or visual pass verdict."""
from hashlib import sha256
from itertools import product
from pathlib import Path
import json
import struct
import sys

ROOT = Path(sys.argv[1]) if len(sys.argv) == 2 else Path(__file__).resolve().parents[2] / 'target/plugin-baseline'
MATRIX = list(product(('en', 'zh-CN'), (760, 1100), ('light', 'dark')))
INDEX = {
    'forms': 'home dialog graph-tab neo4j neo4j-bottom relational-tab postgres postgres-bottom',
    'tools': 'home tools history restored',
    'context': 'home connected customers outside reopened escape',
    'chart': 'home connected query result chart dashboard',
    'fleet': 'home dialog cards table compare wallboard detail widgets processes services network health alerts paused resumed',
}


def read(path):
    return json.loads((ROOT / path).read_text())


def verify_index():
    index = read('review303.json')
    for plugin, folder in [('database', 'FORMS'), ('monitor', 'FLEET')]:
        package = ROOT / 'pinned303' / folder / f'{plugin}.ncpkg'
        if sha256(package.read_bytes()).hexdigest() != index['packages'][plugin]:
            raise ValueError(f'Unexpected package: {package}')
    expected = {(s, page, *slot) for s, pages in INDEX.items() for page in pages.split() for slot in MATRIX}
    manifests = set(product(INDEX, ('en', 'zh-CN')))
    for category, keys in [('evidence', ('manifest', 'comparison')), ('pairs', ('electron', 'gpui', 'difference'))]:
        for row in index[category]:
            if category == 'pairs':
                expected.remove(tuple(row[k] for k in ('scenario', 'stage', 'locale', 'width', 'theme')))
            else:
                manifests.remove((row['scenario'], row['locale']))
            for key in keys:
                if sha256((ROOT / row[key]).read_bytes()).hexdigest() != row['hashes'][key]:
                    raise ValueError('Changed evidence: ' + row[key])
    if expected or manifests:
        raise ValueError(f'Missing review303 entries: {expected} {manifests}')
    print('review303: verified 312 triplets and 10 manifest/comparison pairs by SHA-256')


def png(path, width):
    with (ROOT / path).open('rb') as stream:
        header = stream.read(24)
        stream.seek(-8, 2)
        if (header[:8] != b'\x89PNG\r\n\x1a\n' or stream.read() != b'IEND\xaeB`\x82'
                or struct.unpack('>II', header[16:]) != (2 * width, 1520)):
            raise ValueError('Check PNG dimensions or integrity: ' + path)


def pair(label, refs, native, stages, slots=MATRIX):
    # Supplemental snapshots have no shared 303 hashes. Check names, slots
    # and full viewport dimensions only. A listed pair is not a diff image.
    count = 0
    for loc, width, theme in slots:
        suffix = '' if loc == 'en' else '-zh-CN'
        for original, actual in stages:
            png(refs.format(l=loc, w=width, t=theme, s=original), width)
            png(native.format(l=loc, w=width, t=theme, s=actual, z=suffix), width)
            count += 1
    print(f'{label}: {len(stages)} states x {count // len(stages)} slots = {count} pairs')


def workbench():
    ref = 'live335/workbench-states-reference.8e4YbX'
    run = 'workbench-states.bTuDYyLr'
    stages = {'02b-synthetic-graph': 'synthetic', '07-live-locale': 'live-locale',
              '08-customers-sort-desc': 'live-desc'}
    expected = {(stage, *slot) for stage in stages for slot in MATRIX}
    for row in read(run + '/report.json'):
        stage, loc, w, t = (row[k] for k in ('stage', 'locale', 'width', 'theme'))
        expected.remove((stage, loc, w, t))
        target = 'zh-CN' if loc == 'en' else 'en'
        if row['displayed'] != (loc if stage == '02b-synthetic-graph' else target):
            raise ValueError('Unexpected display language: ' + stage)
        key = stages[stage]
        suffix = '' if loc == 'en' else '-zh-CN'
        folder = f'{run}/{loc}-{w}-{t}'
        paths = {'reference': f'{ref}/{loc}/electron-database/{t}-{w}-{stage}.png',
                 'actual': f'{folder}/database-{key}-{w}-{t}{suffix}.png',
                 'diff': f'{folder}/diff-{key}.png'}
        hashes = row
        if key == 'synthetic':
            if row['zoom'] != 'wheel 100% -> 121%' or row['caption']['columns'] < 45:
                raise ValueError('Invalid zoom or caption: ' + folder)
            hashes = {**row, 'panned': row['caption']['image']}
            for extra in ('panned', 'inspector'):
                paths[extra] = f'{folder}/database-{extra}-{w}-{t}{suffix}.png'
        for field, path in paths.items():
            png(path, w)
            if sha256((ROOT / path).read_bytes()).hexdigest() != hashes[field]:
                raise ValueError('Changed evidence: ' + path)
    if expected:
        raise ValueError(f'Missing workbench entries: {expected}')
    print('workbench: verified 24 triplets and 8 pairs of panned and inspector images.')


def supplemental():
    def db(label, ref, native, items, prefix=''):
        pair(label, ref + '/{l}/electron-database/{t}-{w}-{s}.png',
             native + '/database-' + prefix + '{s}-{w}-{t}{z}.png', items)

    picker = ['02-connection-picker', '03-picker-2', '04-picker-3', '05-picker-4']
    db('picker', 'picker-reference.adSJoY', 'picker-native.KgHgmz/{l}',
       [(name + ('-bottom' if at == 'bottom' else ''), f'{i}-{at}')
        for i, name in enumerate(picker, 1) for at in ('top', 'bottom')], 'picker-')
    for name, ref, native, stages in [
        ('draft', 'draft-reference.h5PGma', 'draft-native.TdxQyo',
         '03-initial 04-edited 04-edited-bottom 05-back 06-reselected 07-closed 08-reopened'),
        ('uri', 'uri-reference.p3FcJs', 'uri-native.F1uH2C',
         '03-invalid 04-parsed 05-wide 06-narrow 07-reselected 08-reopened')]:
        db(name, ref, native + '/{l}', [(v, v[3:]) for v in stages.split()], name + '-')
    db('result focus', 'pointer240/result-focus-reference.BXcvxb', 'focus243/{l}',
       [('04-sql-result-grid-' + v, v) for v in ('field', 'export')], 'result-')
    db('layers', 'layers306/layers-reference.9EsA9B', 'layers-check.iXvwkPdj/{l}-{w}-{t}',
       [('03-form', 'form'), ('04-covered', 'covered'), ('05-notice', 'notice')])
    db('danger', 'icons321/icons-danger-reference.20Z96s', 'icons321/final/native',
       [(v, v) for v in 'created danger danger-hover cancelled confirmed'.split()])
    pair('icons', 'icons317/electron/{l}/{s}-{w}-{t}.png', 'icons317/native/database-{s}-{w}-{t}{z}.png',
         [('primary', 'home'), ('primary-hover', 'primary-hover'), ('back', 'back'), ('back-hover', 'back-hover')])
    ime = 'ime345/ime-check.y0C7vRjd/'
    for app, ref in [('database', 'database-ime.rPJWYz'), ('monitor', 'monitor-ime.HY7vWH')]:
        labels = 'preedit escape cancelled before-enter enter candidate confirmed before-blur blur'
        if app == 'database':
            labels += ' scroll'
        pair(app + ' IME', ime + ref + '/{l}/' + app + '-ime-{s}-{w}-{t}.png',
             ime + app + '-ime-{s}-{w}-{t}{z}.png', [(v, v) for v in labels.split()])
    dialogs = read(ime + 'ime-comparison.json')
    expected = {(app, *slot) for app in ('database', 'monitor') for slot in MATRIX}
    for row in dialogs:
        app, lang, width, theme = (row[k] for k in ('plugin', 'language', 'width', 'theme'))
        expected.remove((app, lang, width, theme))
        if (row['scroll'] != (64 if app == 'database' else None)
                or row['commits'] != ['🌱中文', '🌱中文lin'] or row['released'] <= 0):
            raise ValueError('Check IME commit and cleanup')
    if expected or sum(r['released'] for r in dialogs) != 72:
        raise ValueError('Missing IME run or input release')
    pair('splitter', 'splitter.21Twvq/{l}/{t}-{w}-hover.png',
         'splitter.21Twvq/{l}/monitor-splitter-{s}-{w}-{t}{z}.png', [('hover', '224')])
    pair('resize', 'mon244/monitor-resize.UJTQ1S/{l}/{t}-{w}-{s}.png',
         'mon244/verified/{l}/monitor-{s}-{w}-{t}{z}.png',
         [(v, v) for v in '01-default 02-taller 03-horizontal 04-diagonal 05-minimum 06-clamped 07-restored 08-reopened'.split()])
    for width, folder, reference in [(760, 'CyM0f8sT', 'malIvq'), (1100, 'e5SEpXHC', 'D61FSX')]:
        alert = f'monitor342/tabs/alert-focus.{folder}/'
        pair(f'alert focus {width}', alert + 'monitor-alert-focus.' + reference + '/{l}/{t}-focus-{s}.png',
             alert + 'monitor-alert-{s}-{w}-{t}{z}.png', [('18', 'last'), ('36', 'first')],
             [slot for slot in MATRIX if slot[1] == width])
        log = (ROOT / alert / 'comparison.log').read_text().splitlines()
        for loc, _, theme in (slot for slot in MATRIX if slot[1] == width):
            native = (ROOT / alert / f'{loc}-{theme}.log').read_text()
            if 'alert-tab click' not in native or 'test result: ok. 1 passed' not in native:
                raise ValueError('Unverified alert tab selection')
            if loc == 'en' and width == 760:
                if 'alert-tab scrolled' not in native:
                    raise ValueError('Missing horizontal scroll to alert tab')
                png(alert + f'monitor-alert-focus.{reference}/en/{theme}-tab-scrolled.png', width)
                png(alert + f'monitor-alert-tab-scrolled-{width}-{theme}.png', width)
            if not any(line.startswith(f'{loc} {theme} 37 matched focus positions;')
                       and 'released all 19 fields and focus handles' in line for line in log):
                raise ValueError('Check focus trace: ' + alert)
    checkbox = 'check346/checkbox-check.kuqVzyeb/'
    for app, ref in [('database', 'database-checkbox.mnqzrg'), ('monitor', 'monitor-checkbox.V3nVeN')]:
        name = app + '-{s}-{w}-{t}.png'
        states = ['checked', 'unchecked', 'keyboard']
        if app == 'database':
            states.extend(['label-on', 'label-off'])
        pair(app + ' checkbox', checkbox + ref + '/{l}/' + name,
             checkbox + app + '-{s}-{w}-{t}{z}.png', [(v, v) for v in states])
        for locale, width, theme in MATRIX:
            log = (ROOT / checkbox / f'{app}-{locale}-{width}-{theme}.log').read_text()
            if 'closed checkbox focus and pointer released' not in log or 'test result: ok. 1 passed;' not in log:
                raise ValueError('Check checkbox cleanup')
    checked = read(checkbox + 'checkbox-pixels.json')
    outlines = read(checkbox + 'checkbox-outlines.json')
    if len(checked) != 128 or len(outlines) != 16:
        raise ValueError('Missing checkbox comparisons')
    for row in checked:
        if not row['expected']['checked'] == row['actual']['checked'] == row['again']['checked']:
            raise ValueError('Incorrect checkbox state or restore')


def wallboard_keys():
    folder = 'monitor349/wall-keys.T6MGji6f'
    expected = [{'type': action, 'key': key}
                for key in ('Enter', ' ') for action in ('keydown', 'keyup')]
    for loc, width, theme in MATRIX:
        original = read(f'{folder}/monitor-wall-keys.jZVMdk/{loc}/{theme}-{width}.json')
        if ([item['tile'] for item in original['visits']] != [False] * 11 + [True]
                or original['events'] != expected):
            raise ValueError(f'Unexpected Electron wallboard keys: {loc} {width} {theme}')
        suffix = '' if loc == 'en' else '-zh-CN'
        for key in ('enter', 'space'):
            run = f'{folder}/{loc}-{width}-{theme}-{key}'
            lines = (ROOT / run / 'test.log').read_text().splitlines()
            events = [line.split('wallboard ', 1)[1] for line in lines if 'wallboard ' in line]
            if events != [f'{key} events (1, 0)'] or not any(
                    line.startswith('test result: ok. 1 passed;') for line in lines):
                raise ValueError(f'Check wallboard key sequence: {run}')
            for state in ('focus', 'opened'):
                png(f'{run}/monitor-wall-{state}-{width}-{theme}{suffix}.png', width)
    print('Wallboard: 8 Electron traces, 16 native key sequences, 32 native images.')


def actions():
    # Explicitly separate interaction traces from screenshot evidence.
    search = ROOT / 'search299/search-check.QU38lNnx'
    matches = (search / 'comparison.log').read_text().splitlines()
    pages = '01-welcome, 09-processes, 10-services, 11-network'
    for loc, width, theme in MATRIX:
        if f'matched {loc} {theme} {width} {pages}' not in matches:
            raise ValueError(f'Search replay missing: {loc} {theme} {width}')
        for folder, marker in [('pager-check.eJ2ePIdL', 'pager released input'),
                               ('layers-check.iXvwkPdj', 'saved twice through overlapping notice')]:
            trace = ROOT / folder / f'{loc}-{width}-{theme}' / 'test.log'
            text = trace.read_text()
            if marker not in text or 'test result: ok. 1 passed' not in text:
                raise ValueError(f'Check trace: {trace}')
    rules = [r for folder in ('RE94X1Dg', 'GVTSBKfA')
             for r in read(f'monitor342/fixed/alert-rules.{folder}/rules-report.json')]
    expected = set(MATRIX)
    for record in rules:
        expected.remove((record['locale'], record['width'], record['theme']))
        steps = [(s['name'], s['start'], s['shown'], s['writes'], (s['stored'] or {}).get('cpuWarning'))
                 for s in record['steps']]
        if steps != [('discard', 80, 71, 0, None), ('save', 80, 73, 1, 73),
                     ('clamp', 73, 10, 2, 10), ('reset', 10, 80, 3, 80), ('restored', 80, 80, 3, 80)]:
            raise ValueError('Unexpected alert rule changes')
    if expected:
        raise ValueError(f'Missing alert rule trace: {expected}')
    badges = read('monitor342/fixed/badges.json')
    expected = {(*slot, stage) for slot in MATRIX for stage in ('paused', 'resumed')}
    for r in badges:
        expected.remove((r['locale'], r['width'], r['theme'], r['stage']))
        if len(r['electron']) != len(r['fixed']) or bool(r['fixed']) != (r['stage'] == 'paused'):
            raise ValueError('Unexpected stale state')
    if expected:
        raise ValueError(f'Missing stale state: {expected}')
    print('Traces: search, keyboard paging, layers, alert focus, rules and stale status 8 slots each.')



if __name__ == '__main__':
    verify_index()
    for stage in ('02b-synthetic-graph', '07-zh-cn', '08-customers-sort-desc'):
        for width, theme in product((760, 1100), ('light', 'dark')):
            png(f'mono89/en/electron-database/{theme}-{width}-{stage}.png', width)
        print(stage, '4 Electron originals in mixed-language replay, no GPUI pair in review303')
    workbench()
    supplemental()
    wallboard_keys()
    actions()
