import assert from 'node:assert/strict';
import test from 'node:test';
import { directoryDisplayName, directoryEntries, filterDirectories } from './directoryPicker';
import { isAbsoluteDirectoryPath, labelDirectoryPath, parentDirectoryPath } from './directoryPath';

test('directory paths preserve names, enforce home boundaries, and stop at root', () => {
  assert.equal(labelDirectoryPath('/home/me/a ', '/home/me', 'posix'), '~/a ');
  assert.equal(labelDirectoryPath('/home/metal/a', '/home/me', 'posix'), '/home/metal/a');
  assert.equal(parentDirectoryPath('/', 'posix'), null);
  assert.equal(parentDirectoryPath('/one/', 'posix'), '/');
  assert.equal(parentDirectoryPath('/one/two ', 'posix'), '/one');
  assert.ok(isAbsoluteDirectoryPath("/a '$()`中文", 'posix'));
  for (const value of ['~/a', 'C:\\a', '/a\n', '/a\x1b', '/a\0']) assert.equal(isAbsoluteDirectoryPath(value, 'posix'), false);
  assert.equal(directoryDisplayName('a\n\x1b'), 'a\\x0a\\x1b');
});

test('directory results include only directories and directory symlinks; filtering is local and natural', () => {
  const entries = directoryEntries('/base', [
    { name: 'app10', type: 'directory', size: '', lastModified: '' },
    { name: 'app2', type: 'symlink', linkTarget: 'directory', size: '', lastModified: '' },
    { name: '.config', type: 'directory', size: '', lastModified: '' },
    { name: 'broken', type: 'symlink', size: '', lastModified: '' },
    { name: 'file', type: 'file', size: '', lastModified: '' },
    { name: '..', type: 'directory', size: '', lastModified: '' },
  ]);
  assert.deepEqual(filterDirectories(entries, 'APP', false).map(entry => entry.path), ['/base/app2', '/base/app10']);
  assert.equal(filterDirectories(entries, '', false).length, 2);
  assert.equal(filterDirectories(entries, '', true).length, 3);
  assert.deepEqual(filterDirectories(entries, 'missing', true), []);
});

test('POSIX control-byte names remain visible as escaped data but cannot become command input', () => {
  const entries = directoryEntries('/base', [{ name: 'line\nbreak', type: 'directory', size: '', lastModified: '' }]);
  assert.equal(entries[0].path, '/base/line\nbreak');
  assert.equal(directoryDisplayName(entries[0].name), 'line\\x0abreak');
  assert.equal(isAbsoluteDirectoryPath(entries[0].path, 'posix'), false);
});
