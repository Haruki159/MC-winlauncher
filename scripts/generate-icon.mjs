/**
 * Generates a 1024x1024 launcher icon (grass block) as a PNG without dependencies.
 * Run: node scripts/generate-icon.mjs
 * Then: npx tauri icon src-tauri/icon-source.png
 */
import { deflateSync } from "node:zlib";
import { mkdirSync, writeFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const W = 1024;
const H = 1024;
const RADIUS = 210;
const PIXELS = Buffer.alloc(W * H * 4);

const clamp = (value, min, max) => Math.min(Math.max(value, min), max);

function hash(x, y) {
  let h = Math.imul(x, 374761393) + Math.imul(y, 668265263);
  h = Math.imul(h ^ (h >>> 13), 1274126177);
  return ((h ^ (h >>> 16)) >>> 0) / 4294967295;
}

const GREENS = [
  [111, 174, 62],
  [124, 194, 74],
  [97, 156, 53],
  [134, 204, 82],
];
const DIRTS = [
  [138, 90, 53],
  [122, 78, 44],
  [150, 99, 59],
  [108, 68, 37],
];

function roundedRectAlpha(x, y) {
  const dx = Math.max(Math.abs(x - W / 2) - (W / 2 - RADIUS), 0);
  const dy = Math.max(Math.abs(y - H / 2) - (H / 2 - RADIUS), 0);
  const distance = Math.hypot(dx, dy) - RADIUS;
  return clamp(0.5 - distance, 0, 1);
}

for (let y = 0; y < H; y += 1) {
  for (let x = 0; x < W; x += 1) {
    const blockX = Math.floor(x / 128);
    const blockY = Math.floor(y / 128);
    const noise = hash(blockX, blockY);
    const grassDepth = 330 + hash(blockX, 17) * 90;

    let color;
    if (y < grassDepth) {
      color = GREENS[Math.floor(noise * GREENS.length)];
    } else if (y < grassDepth + 24) {
      color = GREENS[2];
    } else {
      color = DIRTS[Math.floor(noise * DIRTS.length)];
    }

    // Soft vertical lighting plus a corner sheen.
    const light = 0.9 + 0.14 * (1 - y / H);
    const sheen = clamp((x / W) * 0.1 + (1 - y / H) * 0.08, 0, 0.12);
    const edge = Math.min(x, y, W - 1 - x, H - 1 - y);
    const vignette = edge < 10 ? 0.72 : 1;

    const alpha = roundedRectAlpha(x, y);
    const index = (y * W + x) * 4;

    PIXELS[index] = clamp(Math.round(color[0] * light * vignette + 255 * sheen), 0, 255);
    PIXELS[index + 1] = clamp(Math.round(color[1] * light * vignette + 255 * sheen), 0, 255);
    PIXELS[index + 2] = clamp(Math.round(color[2] * light * vignette + 255 * sheen), 0, 255);
    PIXELS[index + 3] = Math.round(alpha * 255);
  }
}

// --- Minimal PNG encoder ---------------------------------------------------
const CRC_TABLE = (() => {
  const table = new Uint32Array(256);
  for (let n = 0; n < 256; n += 1) {
    let c = n;
    for (let k = 0; k < 8; k += 1) {
      c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1;
    }
    table[n] = c >>> 0;
  }
  return table;
})();

function crc32(buffer) {
  let crc = 0xffffffff;
  for (const byte of buffer) {
    crc = CRC_TABLE[(crc ^ byte) & 0xff] ^ (crc >>> 8);
  }
  return (crc ^ 0xffffffff) >>> 0;
}

function chunk(type, data) {
  const length = Buffer.alloc(4);
  length.writeUInt32BE(data.length, 0);
  const typeBuffer = Buffer.from(type, "ascii");
  const crc = Buffer.alloc(4);
  crc.writeUInt32BE(crc32(Buffer.concat([typeBuffer, data])), 0);
  return Buffer.concat([length, typeBuffer, data, crc]);
}

const signature = Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]);
const header = Buffer.alloc(13);
header.writeUInt32BE(W, 0);
header.writeUInt32BE(H, 4);
header[8] = 8; // bit depth
header[9] = 6; // RGBA
header[10] = 0;
header[11] = 0;
header[12] = 0;

const raw = Buffer.alloc((W * 4 + 1) * H);
for (let y = 0; y < H; y += 1) {
  const rowStart = y * (W * 4 + 1);
  raw[rowStart] = 0;
  PIXELS.copy(raw, rowStart + 1, y * W * 4, (y + 1) * W * 4);
}

const png = Buffer.concat([
  signature,
  chunk("IHDR", header),
  chunk("IDAT", deflateSync(raw, { level: 9 })),
  chunk("IEND", Buffer.alloc(0)),
]);

const root = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const output = resolve(root, "src-tauri/icon-source.png");
mkdirSync(dirname(output), { recursive: true });
writeFileSync(output, png);
console.log(`Icon written to ${output} (${png.length} bytes)`);
