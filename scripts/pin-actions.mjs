#!/usr/bin/env node
// Pinnt alle `uses: owner/repo@tag` in .github/workflows auf feste Commit-SHAs (Lieferketten-Schutz).
// Voraussetzung: eingeloggtes `gh` mit Lesezugriff auf die Action-Repositories (öffentlich).
//   node scripts/pin-actions.mjs          # schreibt die Workflows um
//   node scripts/pin-actions.mjs --check  # beendet mit Fehler, wenn noch ungepinnte Actions existieren
// Das ursprüngliche Tag bleibt als Kommentar erhalten (`# v4`), damit Updates nachvollziehbar sind.
// Hinweis: `dtolnay/rust-toolchain` braucht beim Pinnen zusätzlich `with: toolchain: stable`.
import { execFileSync } from 'node:child_process';
import { readdirSync, readFileSync, writeFileSync } from 'node:fs';

const dir = '.github/workflows';
const check = process.argv.includes('--check');
const gh = (path) => JSON.parse(execFileSync('gh', ['api', path], { encoding: 'utf8' }));
const sha = /^[0-9a-f]{40}$/;
let unpinned = 0;

for (const file of readdirSync(dir).filter((f) => /\.ya?ml$/.test(f))) {
  const path = `${dir}/${file}`;
  const text = readFileSync(path, 'utf8');
  const out = text.replace(/^(\s*-?\s*uses:\s*)([\w.-]+\/[\w./-]+)@([^\s#]+)(.*)$/gm, (line, pre, repo, ref, rest) => {
    if (sha.test(ref)) return line;
    unpinned++;
    if (check) return line;
    const [owner, name] = repo.split('/');
    let obj;
    try { obj = gh(`repos/${owner}/${name}/git/ref/tags/${ref}`).object; }
    catch { obj = gh(`repos/${owner}/${name}/git/ref/heads/${ref}`).object; }
    if (obj.type === 'tag') obj = gh(`repos/${owner}/${name}/git/tags/${obj.sha}`).object;
    return `${pre}${repo}@${obj.sha} # ${ref}`;
  });
  if (!check && out !== text) writeFileSync(path, out);
}
if (check && unpinned) {
  console.error(`${unpinned} Action(s) sind nicht auf einen Commit-SHA gepinnt.`);
  process.exit(1);
}
console.log(check ? 'Alle Actions sind gepinnt.' : `${unpinned} Action(s) verarbeitet.`);
