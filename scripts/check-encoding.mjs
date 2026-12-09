// Fails when a source file contains UTF-8 text that was decoded as Windows-1252 and saved again
// ("âœ”" instead of "✔"), which happens when an editor or script reads UTF-8 as the ANSI code page.
import { readFileSync, readdirSync, statSync } from "node:fs";
import { join } from "node:path";

const MOJIBAKE = /[Â-ô][\u0080-¿ŒœŠšŸŽžƒˆ˜–—‘-„†-•…‰‹›€™]/;
const roots = process.argv.slice(2).length ? process.argv.slice(2) : ["src", "index.html", "README.md"];
const files = (p) => (statSync(p).isDirectory() ? readdirSync(p).flatMap((f) => files(join(p, f))) : [p]);
let bad = 0;
for (const f of roots.flatMap(files)) {
  readFileSync(f, "utf8")
    .split("\n")
    .forEach((line, i) => {
      if (MOJIBAKE.test(line)) {
        console.error(`${f}:${i + 1}: garbled characters: ${line.trim().slice(0, 80)}`);
        bad++;
      }
    });
}
if (bad) process.exit(1);
