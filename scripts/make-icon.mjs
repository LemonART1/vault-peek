import { writeFileSync } from "node:fs";
const dimensions = [16, 24, 32, 48, 256];
const directory = Buffer.alloc(6 + dimensions.length * 16);
directory.writeUInt16LE(1, 2);
directory.writeUInt16LE(dimensions.length, 4);
let offset = directory.length;
const images = dimensions.map((side, index) => {
  const maskStride = Math.ceil(side / 32) * 4;
  const bitmap = Buffer.alloc(40 + side * side * 4 + side * maskStride);
  bitmap.writeUInt32LE(40, 0);
  bitmap.writeInt32LE(side, 4);
  bitmap.writeInt32LE(side * 2, 8);
  bitmap.writeUInt16LE(1, 12);
  bitmap.writeUInt16LE(32, 14);
  bitmap.writeUInt32LE(side * side * 4, 20);
  const sample = (x, y) => {
    const radius = .21;
    const corner = Math.hypot(Math.max(0, Math.abs(x) - .83 + radius), Math.max(0, Math.abs(y) - .83 + radius));
    if (corner > radius) return [0, 0, 0, 0];
    const eye = Math.abs(y) - .33 * (1 - (x / .58) ** 2);
    if ((Math.abs(x) <= .59 && Math.abs(eye) < .044) || (Math.abs(x) < .047 && Math.abs(y) < .15)) return [245, 197, 66, 255];
    if (corner > radius - .05) return [72, 72, 76, 255];
    return [20, 20, 21, 255];
  };
  for (let y = 0; y < side; y++) {
    for (let x = 0; x < side; x++) {
      const channels = [0, 0, 0, 0];
      for (const sx of [.125, .375, .625, .875]) for (const sy of [.125, .375, .625, .875]) {
        const rgba = sample((x + sx) / side * 2 - 1, (y + sy) / side * 2 - 1);
        rgba.forEach((value, c) => { channels[c] += value; });
      }
      const pixel = 40 + (y * side + x) * 4;
      const [r,g,b,a] = channels.map((channel) => Math.round(channel / 16));
      bitmap.set([b,g,r,a], pixel);
      if (a === 0) bitmap[40 + side * side * 4 + y * maskStride + (x >> 3)] |= 128 >> (x % 8);
    }
  }
  const entry = 6 + index * 16;
  directory[entry] = directory[entry + 1] = side % 256;
  directory.writeUInt16LE(1, entry + 4);
  directory.writeUInt16LE(32, entry + 6);
  directory.writeUInt32LE(bitmap.length, entry + 8);
  directory.writeUInt32LE(offset, entry + 12);
  offset += bitmap.length;
  return bitmap;
});
writeFileSync(new URL("../assets/icon.ico", import.meta.url), Buffer.concat([directory, ...images]));
