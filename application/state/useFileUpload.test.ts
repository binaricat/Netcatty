import assert from 'node:assert/strict';
import { afterEach, describe, it } from 'node:test';
import {
  MAX_AI_CHAT_ATTACHMENT_BYTES,
  convertFilesToUploads,
} from './useFileUpload';

const originalFileReader = globalThis.FileReader;

function installStubFileReader() {
  const readFiles: File[] = [];

  class StubFileReader {
    result: string | ArrayBuffer | null = null;
    onloadend: (() => void) | null = null;
    onerror: ((err: unknown) => void) | null = null;

    readAsDataURL(blob: Blob) {
      readFiles.push(blob as File);
      void blob.arrayBuffer().then(
        (buf) => {
          const base64 = Buffer.from(buf).toString('base64');
          const mime = blob.type || 'application/octet-stream';
          this.result = `data:${mime};base64,${base64}`;
          this.onloadend?.();
        },
        (err) => {
          this.onerror?.(err);
        },
      );
    }
  }

  globalThis.FileReader = StubFileReader as unknown as typeof FileReader;
  return { readFiles };
}

function createFileWithStubbedSize(
  content: string,
  name: string,
  type: string,
  size: number,
): File {
  const file = new File([content], name, { type });
  Object.defineProperty(file, 'size', { value: size });
  return file;
}

describe('convertFilesToUploads', () => {
  afterEach(() => {
    globalThis.FileReader = originalFileReader;
  });

  it('converts small supported files (including zip) to dataUrl and base64Data', async () => {
    const { readFiles } = installStubFileReader();
    const note = new File(['hello world'], 'notes.txt', { type: 'text/plain' });
    const archive = new File(['PK\x03\x04'], 'bundle.zip', { type: 'application/zip' });

    const result = await convertFilesToUploads([note, archive]);

    assert.equal(result.rejectedTooLarge.length, 0);
    assert.equal(result.uploads.length, 2);
    assert.equal(readFiles.length, 2);

    assert.equal(result.uploads[0].filename, 'notes.txt');
    assert.equal(result.uploads[0].mediaType, 'text/plain');
    assert.equal(
      result.uploads[0].base64Data,
      Buffer.from('hello world').toString('base64'),
    );
    assert.equal(
      result.uploads[0].dataUrl,
      `data:text/plain;base64,${result.uploads[0].base64Data}`,
    );

    assert.equal(result.uploads[1].filename, 'bundle.zip');
    assert.equal(result.uploads[1].mediaType, 'application/zip');
  });

  it('rejects files over MAX_AI_CHAT_ATTACHMENT_BYTES without calling FileReader.readAsDataURL', async () => {
    const { readFiles } = installStubFileReader();
    const oversized = createFileWithStubbedSize(
      'x',
      'installer.zip',
      'application/zip',
      MAX_AI_CHAT_ATTACHMENT_BYTES + 1,
    );

    const result = await convertFilesToUploads([oversized]);

    assert.equal(result.uploads.length, 0);
    assert.equal(readFiles.length, 0);
    assert.deepEqual(result.rejectedTooLarge, [
      {
        filename: 'installer.zip',
        size: MAX_AI_CHAT_ATTACHMENT_BYTES + 1,
      },
    ]);
  });

  it('accepts files at the exact MAX_AI_CHAT_ATTACHMENT_BYTES limit', async () => {
    const { readFiles } = installStubFileReader();
    const atLimit = createFileWithStubbedSize(
      'ok',
      'exact.bin',
      'application/octet-stream',
      MAX_AI_CHAT_ATTACHMENT_BYTES,
    );

    const result = await convertFilesToUploads([atLimit]);

    assert.equal(result.rejectedTooLarge.length, 0);
    assert.equal(result.uploads.length, 1);
    assert.equal(readFiles.length, 1);
    assert.equal(result.uploads[0].filename, 'exact.bin');
  });

  it('keeps valid files while skipping oversized ones in the same batch', async () => {
    const { readFiles } = installStubFileReader();
    const small = new File(['small'], 'small.txt', { type: 'text/plain' });
    const huge = createFileWithStubbedSize(
      'x',
      'huge.zip',
      'application/zip',
      300 * 1024 * 1024,
    );

    const result = await convertFilesToUploads([small, huge]);

    assert.equal(result.uploads.length, 1);
    assert.equal(result.uploads[0].filename, 'small.txt');
    assert.equal(readFiles.length, 1);
    assert.equal(readFiles[0], small);
    assert.deepEqual(result.rejectedTooLarge, [
      {
        filename: 'huge.zip',
        size: 300 * 1024 * 1024,
      },
    ]);
  });
});
