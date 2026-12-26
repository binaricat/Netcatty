import test from "node:test";
import assert from "node:assert/strict";

import {
  getDefaultExtractDirectory,
  getSftpArchiveKind,
  isExtractableArchive,
  resolveExtractDirectory,
} from "./sftpArchive.ts";

test("SFTP extract menu matches compound archive suffixes", () => {
  assert.equal(getSftpArchiveKind("backup.tar.gz"), "tar.gz");
  assert.equal(getSftpArchiveKind("logs.tgz"), "tar.gz");
  assert.equal(getSftpArchiveKind("src.tar.bz2"), "tar.bz2");
  assert.equal(getSftpArchiveKind("app.zip"), "zip");
  assert.equal(getSftpArchiveKind("notes.txt.gz"), "gz");
  assert.equal(isExtractableArchive("/var/tmp/payload.tar.xz"), true);
  assert.equal(isExtractableArchive("readme.md"), false);
  assert.equal(isExtractableArchive(".zip"), false);
});

test("the suggested folder is named after the archive and sits beside it", () => {
  assert.equal(getDefaultExtractDirectory("/srv/www/dist.zip"), "/srv/www/dist");
  assert.equal(getDefaultExtractDirectory("/srv/My App.TAR.GZ"), "/srv/My App");
  assert.equal(getDefaultExtractDirectory("/site.tgz"), "/site");
  assert.equal(getDefaultExtractDirectory("/srv/notes.txt.gz"), "/srv");
  assert.equal(getDefaultExtractDirectory("/srv/www/...zip"), "/srv/www");
  assert.equal(getDefaultExtractDirectory("/srv/~.zip"), "/srv/~");
  assert.equal(getDefaultExtractDirectory("C:\\Users\\me\\dist.zip"), "C:\\Users\\me\\dist");
  assert.equal(getDefaultExtractDirectory("C:\\dist.zip"), "C:\\dist");
  assert.equal(getDefaultExtractDirectory("\\\\nas\\share\\dist.zip"), "\\\\nas\\share\\dist");
});

test("a typed folder resolves to one absolute path", () => {
  const zip = "/srv/www/dist.zip";
  assert.equal(resolveExtractDirectory("/var/app/", zip), "/var/app");
  assert.equal(resolveExtractDirectory("out/new", zip), "/srv/www/out/new");
  assert.equal(resolveExtractDirectory("../../../etc", zip), "/etc");
  assert.equal(resolveExtractDirectory("/", zip), "/");
  for (const bad of ["", "  ", "~", "~/app", "a\nb", "a\0b"]) {
    assert.equal(resolveExtractDirectory(bad, zip), null, JSON.stringify(bad));
  }
  const local = "C:\\work\\dist.zip";
  assert.equal(resolveExtractDirectory("D:/out/./x", local), "D:\\out\\x");
  assert.equal(resolveExtractDirectory("..\\..\\..\\out", local), "C:\\out");
  assert.equal(resolveExtractDirectory("C:\\", local), "C:\\");
  for (const bad of ["C:out", "\\out", "/out"]) assert.equal(resolveExtractDirectory(bad, local), null, bad);
});
