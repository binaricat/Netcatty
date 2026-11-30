const GZIP_MAGIC_0 = 0x1f;
const GZIP_MAGIC_1 = 0x8b;
const GZIP_MIN_BYTES = 256;

function isGzipBytes(bytes: Uint8Array): boolean {
  return bytes.length >= 2 && bytes[0] === GZIP_MAGIC_0 && bytes[1] === GZIP_MAGIC_1;
}

async function readAllChunks(stream: ReadableStream<Uint8Array>): Promise<Uint8Array> {
  const reader = stream.getReader();
  const chunks: Uint8Array[] = [];
  let total = 0;
  try {
    while (true) {
      const { done, value } = await reader.read();
      if (done) break;
      if (value && value.byteLength > 0) {
        chunks.push(value);
        total += value.byteLength;
      }
    }
  } finally {
    reader.releaseLock();
  }
  const merged = new Uint8Array(total);
  let offset = 0;
  for (const chunk of chunks) {
    merged.set(chunk, offset);
    offset += chunk.byteLength;
  }
  return merged;
}

async function maybeCompressUtf8(data: Uint8Array): Promise<Uint8Array> {
  if (data.byteLength < GZIP_MIN_BYTES || typeof CompressionStream !== 'function') {
    return data;
  }
  try {
    const cs = new CompressionStream('gzip');
    const writer = cs.writable.getWriter();
    const readPromise = readAllChunks(cs.readable);
    await writer.write(new Uint8Array(data));
    await writer.close();
    const compressed = await readPromise;
    return compressed.byteLength < data.byteLength ? compressed : data;
  } catch {
    return data;
  }
}

async function maybeDecompressUtf8(data: Uint8Array): Promise<Uint8Array> {
  if (!isGzipBytes(data)) return data;
  if (typeof DecompressionStream !== 'function') {
    throw new Error('Compressed sync record cannot be read: DecompressionStream is unavailable');
  }
  const ds = new DecompressionStream('gzip');
  const writer = ds.writable.getWriter();
  const readPromise = readAllChunks(ds.readable);
  await writer.write(new Uint8Array(data));
  await writer.close();
  return readPromise;
}

function toArrayBuffer(bytes: Uint8Array): ArrayBuffer {
  return bytes.buffer.slice(bytes.byteOffset, bytes.byteOffset + bytes.byteLength) as ArrayBuffer;
}

export async function encryptSyncRecordBytes(
  value: unknown,
  key: CryptoKey,
): Promise<Uint8Array> {
  const raw = new TextEncoder().encode(JSON.stringify(value));
  const plaintext = await maybeCompressUtf8(raw);
  const iv = crypto.getRandomValues(new Uint8Array(12));
  const encrypted = await crypto.subtle.encrypt(
    { name: 'AES-GCM', iv },
    key,
    toArrayBuffer(plaintext),
  );
  const combined = new Uint8Array(iv.length + encrypted.byteLength);
  combined.set(iv);
  combined.set(new Uint8Array(encrypted), iv.length);
  return combined;
}

export async function decryptSyncRecordBytes<T>(
  combined: Uint8Array,
  key: CryptoKey,
): Promise<T> {
  if (combined.length <= 12) throw new Error('Encrypted local sync record is truncated');
  const iv = combined.slice(0, 12);
  const ciphertext = combined.slice(12);
  const decrypted = await crypto.subtle.decrypt(
    { name: 'AES-GCM', iv },
    key,
    toArrayBuffer(ciphertext),
  );
  const plaintext = await maybeDecompressUtf8(new Uint8Array(decrypted));
  return JSON.parse(new TextDecoder().decode(plaintext)) as T;
}

export async function encryptLocalStorageValue(value: unknown, key: CryptoKey): Promise<string> {
  const combined = await encryptSyncRecordBytes(value, key);
  let binary = '';
  const chunkSize = 8192;
  for (let offset = 0; offset < combined.length; offset += chunkSize) {
    binary += String.fromCharCode(...combined.subarray(offset, offset + chunkSize));
  }
  return btoa(binary);
}

export async function decryptLocalStorageValue<T>(
  encoded: string | Uint8Array,
  key: CryptoKey,
): Promise<T> {
  const combined = typeof encoded === 'string'
    ? Uint8Array.from(atob(encoded), (character) => character.charCodeAt(0))
    : encoded;
  return decryptSyncRecordBytes<T>(combined, key);
}
