// Patchnotizen: Aus dem Markdown-Text eines Releases werden einfache, sichere Bausteine.
// Läuft ohne Abhängigkeiten direkt mit Node: `npm run test:ui`.
import assert from 'node:assert/strict';
import { test } from 'node:test';
import { parseInline, parsePatchNotes, sameVersionTag } from '../src/patchNotes.ts';

const text = (inlines) => inlines.map((i) => i.text).join('');

test('Überschriften, Absätze und Listen werden erkannt', () => {
  const blocks = parsePatchNotes('## Neu\n\nDie Schmiede ist da.\nSie steht in Emberford.\n\n- Erz schmelzen\n- Klingen härten\n\n#### Behoben\n1. Absturz beim Laden\n2) Ton knackt nicht mehr');
  assert.deepEqual(blocks.map((b) => b.kind), ['heading', 'paragraph', 'list', 'heading', 'list']);
  assert.equal(blocks[0].level, 2);
  assert.equal(text(blocks[1].inlines), 'Die Schmiede ist da.\nSie steht in Emberford.', 'Zeilenumbrüche bleiben wie auf GitHub');
  assert.deepEqual(blocks[2].items.map((i) => text(i.inlines)), ['Erz schmelzen', 'Klingen härten']);
  assert.equal(blocks[2].ordered, false);
  assert.equal(blocks[3].level, 3, 'tiefere Überschriften werden zur kleinsten Stufe');
  assert.equal(blocks[4].ordered, true);
  assert.deepEqual(blocks[4].items.map((i) => text(i.inlines)), ['Absturz beim Laden', 'Ton knackt nicht mehr']);
});

test('verschachtelte Listen, Folgezeilen und Aufgabenlisten', () => {
  const blocks = parsePatchNotes('* Kampf\n  * Schild blockt wieder\n    ganz zuverlässig\n      * tief\n\n* Welt\n- [x] Karte\n- [ ] Wetter');
  assert.equal(blocks.length, 1);
  assert.deepEqual(
    blocks[0].items.map((i) => [i.depth, text(i.inlines)]),
    [[0, 'Kampf'], [1, 'Schild blockt wieder\nganz zuverlässig'], [3, 'tief'], [0, 'Welt'], [0, '☑ Karte'], [0, '☐ Wetter']],
  );
});

test('Fett, Kursiv und Code', () => {
  assert.deepEqual(parseInline('**Neu:** der *große* `Amboss` und __mehr__ _davon_'), [
    { text: 'Neu:', bold: true },
    { text: ' der ' },
    { text: 'große', italic: true },
    { text: ' ' },
    { text: 'Amboss', code: true },
    { text: ' und ' },
    { text: 'mehr', bold: true },
    { text: ' ' },
    { text: 'davon', italic: true },
  ]);
  assert.deepEqual(parseInline('**fett mit *kursiv* darin**'), [
    { text: 'fett mit ', bold: true },
    { text: 'kursiv', bold: true, italic: true },
    { text: ' darin', bold: true },
  ]);
  // Unterstriche in Namen und einzelne Sterne sind keine Formatierung.
  assert.deepEqual(parseInline('save_game_v2 kostet 3 * 4 Gold'), [{ text: 'save_game_v2 kostet 3 * 4 Gold' }]);
  assert.deepEqual(parseInline('`a * b` und \\*kein\\* Kursiv'), [{ text: 'a * b', code: true }, { text: ' und *kein* Kursiv' }]);
});

test('Links, Bilder und HTML werden zu reinem Text', () => {
  assert.equal(text(parseInline('Siehe [CHANGELOG.md](https://github.com/x/y/blob/main/CHANGELOG.md) für die Änderungen.')), 'Siehe CHANGELOG.md für die Änderungen.');
  assert.equal(text(parseInline('![Banner](https://boese.example/x.png) Hallo <b>Welt</b><br>neu')), 'Banner Hallo Welt\nneu');
  assert.equal(text(parseInline('<script>alert(1)</script><img src=x onerror=alert(1)>ok')), 'alert(1)ok', 'Tags verschwinden, es entsteht nie HTML');
  assert.equal(text(parseInline('Mehr unter <https://grimoire-interactive.de> und [Doku][1]')), 'Mehr unter https://grimoire-interactive.de und Doku');
  assert.equal(text(parseInline('~~alt~~ neu, 2 < 3 und a<b')), 'alt neu, 2 < 3 und a<b');
  // In Code bleibt alles wörtlich.
  assert.deepEqual(parseInline('`<b>[x](y)</b>`'), [{ text: '<b>[x](y)</b>', code: true }]);
});

test('Codeblöcke, Zitate, Trennlinien und Tabellen', () => {
  const blocks = parsePatchNotes('---\nText\n\n```powershell\n.\\Deinstallieren.cmd\n**kein fett**\n```\n> Hinweis\n> zweite Zeile\n\n***\n| Taste | Aktion |\n|---|---|\n| F5 | Speichern |\n\n---');
  assert.deepEqual(blocks.map((b) => b.kind), ['paragraph', 'code', 'quote', 'rule', 'paragraph']);
  assert.equal(blocks[1].text, '.\\Deinstallieren.cmd\n**kein fett**');
  assert.equal(text(blocks[2].inlines), 'Hinweis\nzweite Zeile');
  assert.equal(text(blocks[4].inlines), 'Taste · Aktion\nF5 · Speichern');
});

test('Kommentare und der automatische Vergleichslink verschwinden', () => {
  const blocks = parsePatchNotes('<!-- Release notes generated -->\n## What\'s Changed\n* Fix von @trobikus\n\n**Full Changelog**: https://github.com/x/y/compare/v1...v2\n');
  assert.deepEqual(blocks.map((b) => b.kind), ['heading', 'list']);
});

test('leerer oder nur aus Unsichtbarem bestehender Text ergibt nichts', () => {
  for (const empty of ['', '   \n\n', '<!-- nichts -->', '![](https://x/y.png)', '---', '```\n```']) {
    assert.deepEqual(parsePatchNotes(empty), [], JSON.stringify(empty));
  }
});

test('ein nicht geschlossener Codeblock verschluckt nichts', () => {
  const blocks = parsePatchNotes('Vorher\n```\noffen\nbis zum Ende');
  assert.deepEqual(blocks.map((b) => b.kind), ['paragraph', 'code']);
  assert.equal(blocks[1].text, 'offen\nbis zum Ende');
});

test('echte Notizen von Archiv des Vergessens bleiben lesbar', () => {
  const body =
    '## Archiv des Vergessens v0.5.0-alpha\r\n\r\n### Installation\r\n1. Lade **`ArchivDesVergessens2-Launcher.exe`** herunter und starte sie.\r\n2. Wähle den Speicherort.\r\n\r\nv2 nutzt eigene Pfade (`%APPDATA%\\ArchivDesVergessens2\\`) und berührt die v1-Installation nicht.';
  const blocks = parsePatchNotes(body);
  assert.deepEqual(blocks.map((b) => b.kind), ['heading', 'heading', 'list', 'paragraph']);
  assert.deepEqual(blocks[2].items[0].inlines, [
    { text: 'Lade ' },
    { text: 'ArchivDesVergessens2-Launcher.exe', bold: true, code: true },
    { text: ' herunter und starte sie.' },
  ]);
  assert.equal(blocks[3].inlines[1].text, '%APPDATA%\\ArchivDesVergessens2\\');
});

test('installierte Version wird an ihrem Tag erkannt', () => {
  assert.ok(sameVersionTag('v1.2.0', '1.2.0'));
  assert.ok(sameVersionTag(' V1.2.0 ', 'v1.2.0'));
  assert.ok(!sameVersionTag('v1.2.0', 'v1.2.1'));
  assert.ok(!sameVersionTag('v1.2.0', null));
  assert.ok(!sameVersionTag('version-1', 'ersion-1'), 'nur ein „v“ vor einer Ziffer zählt als Vorsatz');
});
