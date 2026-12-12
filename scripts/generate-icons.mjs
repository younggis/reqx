// 生成 ApiForge 应用图标：多尺寸 PNG + 多尺寸 ICO（无第三方依赖）。
// 用法: node scripts/generate-icons.mjs apps/desktop/src-tauri/icons
import fs from "node:fs";
import path from "node:path";
import zlib from "node:zlib";

const outDir = process.argv[2] ?? "apps/desktop/src-tauri/icons";
fs.mkdirSync(outDir, { recursive: true });

function crc32(buf) {
  let c, crc = 0xffffffff;
  for (let n = 0; n < buf.length; n++) {
    c = (crc ^ buf[n]) & 0xff;
    for (let k = 0; k < 8; k++) c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1;
    crc = c ^ (crc >>> 8);
  }
  return (crc ^ 0xffffffff) >>> 0;
}

function chunk(type, data) {
  const len = Buffer.alloc(4);
  len.writeUInt32BE(data.length, 0);
  const t = Buffer.from(type, "ascii");
  const crc = Buffer.alloc(4);
  crc.writeUInt32BE(crc32(Buffer.concat([t, data])), 0);
  return Buffer.concat([len, t, data, crc]);
}

function encodePng(size, rgba) {
  const raw = Buffer.alloc((size * 4 + 1) * size);
  for (let y = 0; y < size; y++) {
    raw[y * (size * 4 + 1)] = 0;
    rgba.copy(raw, y * (size * 4 + 1) + 1, y * size * 4, (y + 1) * size * 4);
  }
  const ihdr = Buffer.alloc(13);
  ihdr.writeUInt32BE(size, 0);
  ihdr.writeUInt32BE(size, 4);
  ihdr[8] = 8;
  ihdr[9] = 6;
  return Buffer.concat([
    Buffer.from([137, 80, 78, 71, 13, 10, 26, 10]),
    chunk("IHDR", ihdr),
    chunk("IDAT", zlib.deflateSync(raw, { level: 9 })),
    chunk("IEND", Buffer.alloc(0)),
  ]);
}

function distToSegment(px, py, ax, ay, bx, by) {
  const dx = bx - ax;
  const dy = by - ay;
  const len2 = dx * dx + dy * dy;
  let t = len2 === 0 ? 0 : ((px - ax) * dx + (py - ay) * dy) / len2;
  t = Math.max(0, Math.min(1, t));
  const cx = ax + t * dx;
  const cy = ay + t * dy;
  return Math.hypot(px - cx, py - cy);
}

function roundedRectSdf(x, y, half, radius) {
  const qx = Math.abs(x - half) - (half - radius);
  const qy = Math.abs(y - half) - (half - radius);
  return Math.hypot(Math.max(qx, 0), Math.max(qy, 0)) + Math.min(Math.max(qx, qy), 0) - radius;
}

function renderIcon(size) {
  const rgba = Buffer.alloc(size * size * 4);
  const s = size;
  const inset = s * 0.045;
  const half = s / 2;
  const radius = s * 0.235;
  const stroke = s * 0.098;
  const bar = s * 0.078;
  // "A" 几何（相对尺寸）
  const apex = [s * 0.5, s * 0.215];
  const left = [s * 0.255, s * 0.79];
  const right = [s * 0.745, s * 0.79];
  const t1 = 0.30;
  const t2 = 0.70;
  const barY = s * 0.61;
  const lerp = (a, b, t) => [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t];
  const crossLeft = lerp(apex, left, (barY - apex[1]) / (left[1] - apex[1]));
  const crossRight = lerp(apex, right, (barY - apex[1]) / (right[1] - apex[1]));
  void t1;
  void t2;

  for (let y = 0; y < s; y++) {
    for (let x = 0; x < s; x++) {
      const px = x + 0.5;
      const py = y + 0.5;
      const sdf = roundedRectSdf(px, py, half, radius) - inset;
      const bgAlpha = Math.max(0, Math.min(1, 0.5 - sdf));
      if (bgAlpha <= 0) continue;

      const t = (px + py) / (2 * s);
      const r = Math.round(47 + (92 - 47) * t);
      const g = Math.round(127 + (192 - 127) * t);
      const b = Math.round(209 + (255 - 209) * t);

      const d = Math.min(
        distToSegment(px, py, apex[0], apex[1], left[0], left[1]),
        distToSegment(px, py, apex[0], apex[1], right[0], right[1]),
        distToSegment(px, py, crossLeft[0], crossLeft[1], crossRight[0], crossRight[1]),
      );
      const limit = d === distToSegment(px, py, crossLeft[0], crossLeft[1], crossRight[0], crossRight[1]) ? bar : stroke;
      const glyphAlpha = Math.max(0, Math.min(1, 0.5 + (limit / 2 - d)));

      const outR = Math.round(r * (1 - glyphAlpha) + 255 * glyphAlpha);
      const outG = Math.round(g * (1 - glyphAlpha) + 255 * glyphAlpha);
      const outB = Math.round(b * (1 - glyphAlpha) + 255 * glyphAlpha);
      const idx = (y * s + x) * 4;
      rgba[idx] = outR;
      rgba[idx + 1] = outG;
      rgba[idx + 2] = outB;
      rgba[idx + 3] = Math.round(bgAlpha * 255);
    }
  }
  return encodePng(size, rgba);
}

function buildIco(pngs) {
  const header = Buffer.alloc(6);
  header.writeUInt16LE(0, 0);
  header.writeUInt16LE(1, 2);
  header.writeUInt16LE(pngs.length, 4);
  const entries = [];
  let offset = 6 + 16 * pngs.length;
  for (const { size, data } of pngs) {
    const entry = Buffer.alloc(16);
    entry[0] = size >= 256 ? 0 : size;
    entry[1] = size >= 256 ? 0 : size;
    entry.writeUInt16LE(1, 4);
    entry.writeUInt16LE(32, 6);
    entry.writeUInt32LE(data.length, 8);
    entry.writeUInt32LE(offset, 12);
    offset += data.length;
    entries.push(entry);
  }
  return Buffer.concat([header, ...entries, ...pngs.map((p) => p.data)]);
}

const pngSizes = [16, 24, 32, 48, 64, 128, 256, 512];
const rendered = new Map(pngSizes.map((size) => [size, renderIcon(size)]));

fs.writeFileSync(path.join(outDir, "32x32.png"), rendered.get(32));
fs.writeFileSync(path.join(outDir, "128x128.png"), rendered.get(128));
fs.writeFileSync(path.join(outDir, "128x128@2x.png"), rendered.get(256));
fs.writeFileSync(path.join(outDir, "256x256.png"), rendered.get(256));
fs.writeFileSync(path.join(outDir, "icon.png"), rendered.get(512));

const icoSizes = [16, 24, 32, 48, 64, 128, 256];
fs.writeFileSync(
  path.join(outDir, "icon.ico"),
  buildIco(icoSizes.map((size) => ({ size, data: rendered.get(size) }))),
);

console.log(`icons written to ${outDir}`);
