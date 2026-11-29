import assert from 'node:assert/strict';
import test from 'node:test';
import { buildRdpFileContentsResponse } from './rdpFileContents';

for (const { name, streamId, isError, data } of [
  { name: 'size', streamId: 1, isError: false, data: new Uint8Array([0, 16, 0, 0, 0, 0, 0, 0]) },
  { name: 'data', streamId: 0xffffffff, isError: false, data: new Uint8Array([1, 2, 3]) },
  { name: 'error', streamId: 42, isError: true, data: new Uint8Array(0) },
]) {
  test(`FileContents ${name} reply uses IronRDP extension field names`, () => {
    const payload = buildRdpFileContentsResponse(streamId, isError, data);

    assert.deepEqual(payload, { stream_id: streamId, is_error: isError, data });
    assert.equal(payload.data, data);
  });
}
