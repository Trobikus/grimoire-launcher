// Automatische Updates: Wann stößt der Launcher von selbst ein Update an, wann lässt er die Finger davon?
// Läuft ohne Abhängigkeiten direkt mit Node: `npm run test:ui`.
import assert from 'node:assert/strict';
import { test } from 'node:test';
import { attemptKey, autoUpdateActions, autoUpdateNote } from '../src/autoUpdate.ts';

const stats = { totalSeconds: 0, sessions: 0, firstPlayedAt: null, lastPlayedAt: null };
const game = (id, extra = {}) => ({
  id,
  title: id,
  description: '',
  exePath: `C:/Spiele/${id}/${id}.exe`,
  args: '',
  workingDir: `C:/Spiele/${id}`,
  coverPath: null,
  addedAt: '2026-12-01T10:00:00Z',
  stats,
  history: [],
  repo: { owner: 'Trobikus', name: id },
  install: { tag: 'v1.0.0', assetName: `${id}.zip`, installedAt: '2026-12-01T10:00:00Z' },
  autoUpdate: true,
  ...extra,
});
const download = (gameId, state, extra = {}) => ({
  gameId,
  state,
  downloaded: 10,
  total: 100,
  speedBps: 0,
  etaSeconds: null,
  tag: 'v1.1.0',
  error: null,
  isUpdate: true,
  isRepair: false,
  isAuto: false,
  waitsForGame: false,
  ...extra,
});
const ctx = (extra = {}) => ({
  games: [game('ashen')],
  latestTags: { ashen: 'v1.1.0' },
  downloads: [],
  runningId: null,
  attempted: new Set(),
  resumeBlocked: new Set(),
  ...extra,
});

test('eine neuere Version wird von selbst in die Warteschlange gestellt', () => {
  assert.deepEqual(autoUpdateActions(ctx()), [{ kind: 'start', gameId: 'ashen', tag: 'v1.1.0' }]);
});

test('ohne neuere Version passiert nichts', () => {
  assert.deepEqual(autoUpdateActions(ctx({ latestTags: {} })), []);
  assert.deepEqual(autoUpdateActions(ctx({ latestTags: { ashen: 'v1.0.0' } })), []);
  assert.deepEqual(autoUpdateActions(ctx({ latestTags: { ashen: 'v0.9.0' } })), [], 'nie zurück auf eine ältere Version');
});

test('ausgeschaltet, nicht installiert oder ohne Repo: kein automatisches Update', () => {
  for (const extra of [{ autoUpdate: false }, { install: null }, { repo: null }]) {
    assert.deepEqual(autoUpdateActions(ctx({ games: [game('ashen', extra)] })), [], JSON.stringify(extra));
  }
});

test('nie, während das Spiel läuft; danach sofort', () => {
  assert.deepEqual(autoUpdateActions(ctx({ runningId: 'ashen' })), []);
  assert.deepEqual(autoUpdateActions(ctx({ runningId: null })), [{ kind: 'start', gameId: 'ashen', tag: 'v1.1.0' }]);
});

test('ein anderes laufendes Spiel hält das Update nicht auf', () => {
  const games = [game('ashen'), game('archiv')];
  const actions = autoUpdateActions(ctx({ games, latestTags: { ashen: 'v1.1.0', archiv: 'v2.0.0' }, runningId: 'archiv' }));
  assert.deepEqual(actions, [{ kind: 'start', gameId: 'ashen', tag: 'v1.1.0' }]);
});

test('jede Version wird pro Sitzung nur einmal angestoßen', () => {
  const attempted = new Set([attemptKey('ashen', 'v1.1.0')]);
  assert.deepEqual(autoUpdateActions(ctx({ attempted })), [], 'abgebrochen oder gescheitert: kein neuer Anlauf');
  assert.deepEqual(autoUpdateActions(ctx({ attempted, latestTags: { ashen: 'v1.2.0' } })), [{ kind: 'start', gameId: 'ashen', tag: 'v1.2.0' }]);
});

test('ein vorhandener Eintrag des Nutzers wird nicht angefasst', () => {
  for (const state of ['queued', 'preparing', 'downloading', 'paused', 'verifying', 'installing', 'failed']) {
    assert.deepEqual(autoUpdateActions(ctx({ downloads: [download('ashen', state)] })), [], state);
  }
  // Auch ein gescheitertes automatisches Update bleibt liegen: Der Fehler soll sichtbar bleiben.
  assert.deepEqual(autoUpdateActions(ctx({ downloads: [download('ashen', 'failed', { isAuto: true, error: 'Netz weg' })] })), []);
});

test('ein unterbrochenes automatisches Update wird fortgesetzt', () => {
  const paused = download('ashen', 'paused', { isAuto: true });
  assert.deepEqual(autoUpdateActions(ctx({ downloads: [paused] })), [{ kind: 'resume', gameId: 'ashen' }]);
  // Auch ohne bekannte neueste Version (z. B. offline nach dem Neustart).
  assert.deepEqual(autoUpdateActions(ctx({ downloads: [paused], latestTags: {} })), [{ kind: 'resume', gameId: 'ashen' }]);
});

test('ein wartendes Update läuft erst weiter, wenn das Spiel beendet ist', () => {
  const waiting = download('ashen', 'paused', { isAuto: true, waitsForGame: true });
  assert.deepEqual(autoUpdateActions(ctx({ downloads: [waiting], runningId: 'ashen' })), []);
  assert.deepEqual(autoUpdateActions(ctx({ downloads: [waiting] })), [{ kind: 'resume', gameId: 'ashen' }]);
  assert.deepEqual(autoUpdateActions(ctx({ downloads: [waiting], resumeBlocked: new Set(['ashen']) })), [], 'keine Endlosschleife');
});

test('wird der Schalter ausgeschaltet, setzt nichts mehr von selbst fort', () => {
  const games = [game('ashen', { autoUpdate: false })];
  assert.deepEqual(autoUpdateActions(ctx({ games, downloads: [download('ashen', 'paused', { isAuto: true })] })), []);
});

test('der Hinweis in der Spielansicht sagt, worauf das Update wartet', () => {
  const g = game('ashen');
  assert.equal(autoUpdateNote(g, 'v1.1.0', null, false), null, 'nichts Besonderes: das Update startet gleich');
  assert.match(autoUpdateNote(g, 'v1.1.0', null, true), /Version v1\.1\.0 wird geladen, sobald du das Spiel beendest/);
  assert.equal(autoUpdateNote(g, 'v1.0.0', null, true), null, 'aktuell: kein Hinweis');
  const waiting = download('ashen', 'paused', { isAuto: true, waitsForGame: true });
  assert.match(autoUpdateNote(g, 'v1.1.0', waiting, true), /Version v1\.1\.0 ist geladen und wird installiert/);
  assert.match(autoUpdateNote(g, null, { ...waiting, tag: null }, true), /^Die neue Version ist geladen/);
  assert.equal(autoUpdateNote(g, 'v1.1.0', download('ashen', 'downloading', { isAuto: true }), false), null, 'der Download zeigt sich selbst');
  assert.equal(autoUpdateNote(game('ashen', { autoUpdate: false }), 'v1.1.0', null, true), null);
});
