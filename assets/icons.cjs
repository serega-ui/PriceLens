// Optional artwork update only. Cargo builds use the checked-in ICO files.
const fs = require('node:fs')
const path = require('node:path')
const sharp = require('sharp')

async function writeIcon(suffix, sizes) {
  const source = path.join(__dirname, 'icons/c' + suffix)
  const directory = Buffer.alloc(6 + sizes.length * 16)
  directory.writeUInt16LE(1, 2) // ICO
  directory.writeUInt16LE(sizes.length, 4)
  const parts = [directory]
  let offset = directory.length
  for (const [index, size] of sizes.entries()) {
    // The 16-DIP tray icon reaches 32 physical pixels at 200%.
    const small = size <= 32
    const base = source + (small ? '-16' : '')
    const png = size === 16 || size === 256
      ? fs.readFileSync(base + '.png')
      : await sharp(base + '.svg', { density: 72 * size / (small ? 16 : 128) })
          .resize(size, size).png().toBuffer()
    const entry = 6 + index * 16
    directory[entry] = directory[entry + 1] = size % 256
    directory.writeUInt16LE(1, entry + 4)
    directory.writeUInt16LE(32, entry + 6)
    directory.writeUInt32LE(png.length, entry + 8)
    directory.writeUInt32LE(offset, entry + 12)
    parts.push(png)
    offset += png.length
  }
  fs.writeFileSync(path.join(__dirname, 'pricelens' + suffix + '.ico'), Buffer.concat(parts))
}

writeIcon('', [16, 20, 24, 28, 32, 40, 48, 56, 64, 96, 120, 128, 144, 168, 192, 256])
writeIcon('-pause', [16, 20, 24, 28, 32, 40, 48, 64])
