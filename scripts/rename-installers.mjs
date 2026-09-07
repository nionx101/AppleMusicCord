// Renames freshly built installers from the three-part version Tauri needs
// internally (AppleMusicCord_2.0.0_x64-setup.exe) to the short version people
// see (AppleMusicCord_2.0_x64-setup.exe). Runs after `tauri build`.
import { readdirSync, renameSync, statSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const target = join(dirname(fileURLToPath(import.meta.url)), "..", "src-tauri", "target");
const installer = /\.(exe|msi|dmg|AppImage|deb|rpm)$/i;
const shortVersion = /_(\d+\.\d+)\.0_/;

function bundleDirs(dir, depth = 0) {
  let found = [];
  let entries = [];
  try {
    entries = readdirSync(dir, { withFileTypes: true });
  } catch {
    return found;
  }
  for (const entry of entries) {
    if (!entry.isDirectory()) continue;
    const path = join(dir, entry.name);
    if (entry.name === "bundle") found.push(path);
    else if (depth < 2) found = found.concat(bundleDirs(path, depth + 1));
  }
  return found;
}

let renamed = 0;
for (const bundle of bundleDirs(target)) {
  for (const kind of readdirSync(bundle)) {
    const dir = join(bundle, kind);
    if (!statSync(dir).isDirectory()) continue;
    for (const file of readdirSync(dir)) {
      if (!installer.test(file) || !shortVersion.test(file)) continue;
      const next = file.replace(shortVersion, "_$1_");
      renameSync(join(dir, file), join(dir, next));
      console.log(`${join(dir, next)}`);
      renamed++;
    }
  }
}
if (renamed === 0) console.log("No installers to rename.");
