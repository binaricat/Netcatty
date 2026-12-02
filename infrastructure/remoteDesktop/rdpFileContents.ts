// IronRDP's submit_file_contents extension expects snake_case fields,
// unlike its camelCase callbacks into JavaScript.
export function buildRdpFileContentsResponse(
  streamId: number,
  isError: boolean,
  data: Uint8Array,
) {
  return { stream_id: streamId, is_error: isError, data };
}
