// Rechtsklick-Menü der Spielkarten: Welche Einträge erscheinen in welchem Zustand?
// Läuft ohne Abhängigkeiten direkt mit Node: `npm run test:ui`.
import assert from 'node:assert/strict';
import { test } from 'node:test';
import { gameMenuEntries } from '../src/gameMenu.ts';

const stats = { totalSeconds: 0, sessions: 0, firstPlayedAt: null, lastPlayedAt: null };
const base = {
  id: 'g1',
  title: 'Ashen Crown',
  description: '',
  exePath: 'C:/Spiele/ashen/ashen.exe',
  args: '',
  workingDir: 'C:/Spiele/ashen',
  coverPath: null,
  addedAt: '2026-12-01T10:00:00Z',
  stats,
  history: [],
  repo: { owner: 'Trobikus', name: 'ashen-crown' },
  install: { tag: 'v1.0.0', assetName: 'ashen.zip', installedAt: '2026-12-01T10:00:00Z' },
};
const idle = {
  game: base,
  isRunning: false,
  otherRunning: false,
  stopPhase: 'idle',
  download: null,
  verifying: false,
  verifyBusyElsewhere: false,
  updateTag: null,
};
const download = (state, extra = {}) => ({
  gameId: 'g1',
  state,
  downloaded: 10,
  total: 100,
  speedBps: 0,
  etaSeconds: null,
  tag: 'v1.1.0',
  error: null,
  isUpdate: false,
  isRepair: false,
  ...extra,
});

const menu = (ctx) => gameMenuEntries({ ...idle, ...ctx });
const actions = (ctx) => menu(ctx).map((e) => (e === 'separator' ? '-' : e.action));
const item = (ctx, action) => menu(ctx).find((e) => e !== 'separator' && e.action === action);

test('installiertes Spiel: Spielen, Details, Verwalten, Löschen', () => {
  assert.deepEqual(actions({}), ['play', 'details', '-', 'openFolder', 'verify', 'edit', '-', 'uninstall', 'remove']);
  assert.equal(item({}, 'play').disabled, undefined);
  assert.equal(item({}, 'remove').danger, true);
});

test('Update verfügbar: eigener Eintrag mit Versionsnummer', () => {
  assert.deepEqual(actions({ updateTag: 'v1.1.0' }).slice(0, 3), ['play', 'update', 'details']);
  assert.equal(item({ updateTag: 'v1.1.0' }, 'update').label, 'Auf v1.1.0 aktualisieren');
});

test('laufendes Spiel: beenden statt spielen, nichts Löschendes wählbar', () => {
  const ctx = { isRunning: true };
  assert.deepEqual(actions(ctx), ['stop', 'details', '-', 'openFolder', 'verify', '-', 'uninstall', 'remove']);
  assert.equal(item(ctx, 'stop').label, 'Spiel beenden');
  for (const action of ['verify', 'uninstall', 'remove']) {
    assert.equal(item(ctx, action).disabled, true, action);
    assert.equal(item(ctx, action).reason, 'Beende das Spiel zuerst.', action);
  }
});

test('Beenden angefragt und Spiel reagiert nicht', () => {
  const requested = item({ isRunning: true, stopPhase: 'requested' }, 'stop');
  assert.equal(requested.label, 'Wird beendet…');
  assert.equal(requested.disabled, true);

  const stuck = { isRunning: true, stopPhase: 'unresponsive' };
  assert.deepEqual(actions(stuck).slice(0, 3), ['stopAgain', 'forceStop', 'details']);
  assert.equal(item(stuck, 'forceStop').danger, true);
});

test('ein anderes Spiel läuft: Spielen gesperrt, Verwalten weiter möglich', () => {
  const ctx = { otherRunning: true };
  assert.equal(item(ctx, 'play').disabled, true);
  assert.equal(item(ctx, 'play').reason, 'Es läuft bereits ein anderes Spiel.');
  assert.equal(item(ctx, 'uninstall').disabled, undefined);
});

test('nicht installiert: Installieren, kein Prüfen oder Deinstallieren', () => {
  const game = { ...base, exePath: '', install: null };
  assert.deepEqual(actions({ game }), ['install', 'details', '-', 'edit', '-', 'remove']);
  assert.deepEqual(actions({ game, download: download('downloading') }).slice(0, 2), ['showDownload', 'details']);
  assert.deepEqual(actions({ game, download: download('paused') }).slice(0, 2), ['showDownload', 'details']);
  assert.deepEqual(actions({ game, download: download('failed', { error: 'x' }) }).slice(0, 2), ['retry', 'details']);
  // Ein aktiver Download muss zuerst abgebrochen werden, ein pausierter oder gescheiterter nicht.
  assert.equal(item({ game, download: download('downloading') }, 'remove').disabled, true);
  assert.equal(item({ game, download: download('paused') }, 'remove').disabled, undefined);
});

test('Update wird geladen oder installiert', () => {
  const loading = { download: download('downloading', { isUpdate: true }), updateTag: 'v1.1.0' };
  assert.deepEqual(actions(loading).slice(0, 3), ['play', 'showDownload', 'details']);
  assert.equal(item(loading, 'play').disabled, undefined);
  assert.equal(item(loading, 'uninstall').disabled, true);

  const swapping = { download: download('installing', { isUpdate: true }) };
  assert.equal(item(swapping, 'play').reason, 'Das Spiel wird gerade aktualisiert.');
  assert.equal(item(swapping, 'verify').reason, 'Das Spiel wird gerade installiert.');

  const failed = { download: download('failed', { isUpdate: true, error: 'x' }), updateTag: 'v1.1.0' };
  assert.deepEqual(actions(failed).slice(0, 3), ['play', 'retry', 'details']);
  assert.equal(item(failed, 'uninstall').disabled, undefined);
});

test('Dateiprüfung läuft: abbrechen statt prüfen, Spielen und Löschen gesperrt', () => {
  const ctx = { verifying: true };
  assert.deepEqual(actions(ctx), ['play', 'details', '-', 'openFolder', 'cancelVerify', 'edit', '-', 'uninstall', 'remove']);
  assert.equal(item(ctx, 'play').disabled, true);
  assert.equal(item(ctx, 'uninstall').disabled, true);
  assert.equal(item({ verifyBusyElsewhere: true }, 'verify').reason, 'Es wird gerade ein anderes Spiel geprüft.');
});

test('von Hand hinzugefügtes Spiel (ohne Repo): kein Prüfen, kein Deinstallieren', () => {
  const game = { ...base, repo: null, install: null };
  assert.deepEqual(actions({ game }), ['play', 'details', '-', 'openFolder', 'edit', '-', 'remove']);
});

test('kein Menü beginnt oder endet mit einer Trennlinie, keine doppelten Trennlinien', () => {
  const games = [base, { ...base, exePath: '', install: null }, { ...base, repo: null, install: null }];
  for (const game of games) {
    for (const isRunning of [false, true]) {
      const list = actions({ game, isRunning });
      assert.notEqual(list[0], '-');
      assert.notEqual(list.at(-1), '-');
      assert.equal(list.join(' ').includes('- -'), false);
    }
  }
});
