/** Just enough PNG: reading an image's size, and writing the icon new plugins start with. */

import { crc32, deflateSync } from "node:zlib";

const SIGNATURE = Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]);

/** Width and height of a PNG, or `null` when the bytes are not one. */
export function pngSize(bytes: Uint8Array): { width: number; height: number } | null {
  const buffer = Buffer.from(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  if (buffer.length < 24 || !buffer.subarray(0, 8).equals(SIGNATURE)) return null;
  if (buffer.toString("latin1", 12, 16) !== "IHDR") return null;
  return { width: buffer.readUInt32BE(16), height: buffer.readUInt32BE(20) };
}

function chunk(type: string, data: Buffer): Buffer {
  const head = Buffer.alloc(8);
  head.writeUInt32BE(data.length, 0);
  head.write(type, 4, "latin1");
  const crc = Buffer.alloc(4);
  crc.writeUInt32BE(crc32(Buffer.concat([head.subarray(4), data])), 0);
  return Buffer.concat([head, data, crc]);
}

/** Encodes RGBA pixels, row by row, as a PNG. */
export function encodePng(width: number, height: number, rgba: Uint8Array): Buffer {
  const header = Buffer.alloc(13);
  header.writeUInt32BE(width, 0);
  header.writeUInt32BE(height, 4);
  header[8] = 8; // bits per channel
  header[9] = 6; // RGBA
  const rows = Buffer.alloc((width * 4 + 1) * height);
  for (let y = 0; y < height; y++) {
    rows[y * (width * 4 + 1)] = 0; // no filter
    Buffer.from(rgba.buffer, rgba.byteOffset + y * width * 4, width * 4).copy(
      rows,
      y * (width * 4 + 1) + 1,
    );
  }
  return Buffer.concat([
    SIGNATURE,
    chunk("IHDR", header),
    chunk("IDAT", deflateSync(rows, { level: 9 })),
    chunk("IEND", Buffer.alloc(0)),
  ]);
}

/** Parses `#rrggbb`. */
function rgb(hex: string): [number, number, number] {
  const value = Number.parseInt(hex.slice(1), 16);
  return [(value >> 16) & 255, (value >> 8) & 255, value & 255];
}

/**
 * A 512×512 icon: a rounded square with a diagonal gradient between two colours and a
 * lighter ring, so a new plugin is recognisable in the bar until it gets a real icon.
 */
export function placeholderIcon(from: string, to: string, size = 512): Buffer {
  const [r1, g1, b1] = rgb(from);
  const [r2, g2, b2] = rgb(to);
  const pixels = new Uint8Array(size * size * 4);
  const radius = size * 0.22;
  const inset = size * 0.06;
  const coverage = (x: number, y: number): number => {
    // Signed distance to a rounded square, for an anti-aliased edge.
    const half = size / 2 - inset;
    const dx = Math.max(Math.abs(x - size / 2) - (half - radius), 0);
    const dy = Math.max(Math.abs(y - size / 2) - (half - radius), 0);
    const distance = Math.hypot(dx, dy) - radius;
    return Math.min(Math.max(0.5 - distance, 0), 1);
  };
  for (let y = 0; y < size; y++) {
    for (let x = 0; x < size; x++) {
      const alpha = coverage(x + 0.5, y + 0.5);
      if (alpha === 0) continue;
      const t = (x + y) / (2 * size);
      let r = r1 + (r2 - r1) * t;
      let g = g1 + (g2 - g1) * t;
      let b = b1 + (b2 - b1) * t;
      const ring = Math.abs(Math.hypot(x - size / 2, y - size / 2) - size * 0.2);
      const light = Math.min(Math.max(size * 0.035 - ring, 0), 1);
      r += (255 - r) * light * 0.85;
      g += (255 - g) * light * 0.85;
      b += (255 - b) * light * 0.85;
      const at = (y * size + x) * 4;
      pixels[at] = Math.round(r);
      pixels[at + 1] = Math.round(g);
      pixels[at + 2] = Math.round(b);
      pixels[at + 3] = Math.round(alpha * 255);
    }
  }
  return encodePng(size, size, pixels);
}
