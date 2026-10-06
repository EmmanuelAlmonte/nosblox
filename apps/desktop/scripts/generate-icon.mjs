// Authored nosblox violet/copper seam. No downloaded icon or game art.
import { mkdirSync, writeFileSync } from 'node:fs';
const size = 32;
const header = Buffer.alloc(22);
header.writeUInt16LE(1, 2); header.writeUInt16LE(1, 4);
header[6] = size; header[7] = size;
header.writeUInt16LE(1, 10); header.writeUInt16LE(32, 12);
const bitmap = Buffer.alloc(40 + size * size * 4 + size * 4);
bitmap.writeUInt32LE(40); bitmap.writeInt32LE(size, 4); bitmap.writeInt32LE(size * 2, 8);
bitmap.writeUInt16LE(1, 12); bitmap.writeUInt16LE(32, 14); bitmap.writeUInt32LE(size * size * 4, 20);
for (let y = 0; y < size; y++) for (let x = 0; x < size; x++) {
  const offset = 40 + ((size - y - 1) * size + x) * 4;
  const copper = x + y > size;
  const rgb = copper ? [224, 129, 74] : [163, 123, 255];
  bitmap[offset] = rgb[2]; bitmap[offset + 1] = rgb[1]; bitmap[offset + 2] = rgb[0]; bitmap[offset + 3] = 255;
}
header.writeUInt32LE(bitmap.length, 14); header.writeUInt32LE(header.length, 18);
mkdirSync(new URL('../src-tauri/icons/', import.meta.url), { recursive: true });
writeFileSync(new URL('../src-tauri/icons/icon.ico', import.meta.url), Buffer.concat([header, bitmap]));
