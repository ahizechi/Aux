// e2e: the user's own keyboard shortcuts in the real Aux debug build, recorded in its flyout, held as
// real Windows hot keys and reaching the fake Spotify. Hot keys may be shared by every program of this
// Windows session, so only Ctrl+Alt+Shift+F13 to F24 are ever registered. Windows sends real key
// presses only to the desktop on screen, so the driver sends what Windows would send Aux.
import { afterEach, test } from 'node:test';
import assert from 'node:assert/strict';
import { ID, MOD, ROLE, VK, regValue, until } from '../lib/app.mjs';
import { suite } from '../lib/suite.mjs';

const t = suite();
const ALL = MOD.ctrl | MOD.alt | MOD.shift;
const F = n => 0x6F + n;
const named = n => `Ctrl+Alt+Shift+F${n}`;
const stored = n => ALL << 8 | F(n);
const CLEAR = 410, VK_ALT = 0x12;
const NONE = 'None', WAITING = 'Press keys';
/// Each shortcut's row (its name, control id, hot key id and registry value), with the key the tests give it.
const [PLAY, NEXT, PREVIOUS, UP, DOWN] = [
  ['Play or pause', 'ShortcutPlay'], ['Next', 'ShortcutNext'], ['Previous', 'ShortcutPrevious'],
  ['Volume up', 'ShortcutVolumeUp'], ['Volume down', 'ShortcutVolumeDown'],
].map(([name, value], i) => ({ name, value, hotkey: i, id: 400 + i, n: 13 + i }));
const ROWS = [PLAY, NEXT, PREVIOUS, UP, DOWN];
const SAVED = Object.fromEntries(ROWS.map(r => [r.value, stored(r.n)]));

/// Whether nobody has Ctrl+Alt+Shift+F`n` now, Aux included.
const free = async n => (await t.driver.cmd(`hotkey-free ${ALL} ${F(n)}`)).free;
const press = (app, row, n = row.n) => app.driver.cmd(`hotkey ${row.hotkey} ${ALL} ${F(n)}`);
const shows = (app, row, value) => until(async () => (await app.control(row.id))?.value === value, `${row.name} to show ${value}`);
const play = () => t.fake.playback;
const waitPlayback = (check, what) => until(() => { const p = play(); return p && check(p) && p; }, what);

async function open(app) {
  await app.press(ID.settings);
  await app.press(ID.shortcuts);
  await app.waitFor(PLAY.id);
}
async function record(app, row, n = row.n) {
  await app.press(row.id);
  await shows(app, row, WAITING);
  await app.combo(ALL, F(n));
}
async function signedIn(settings = {}) {
  const app = await t.start({ signedIn: true, settings });
  await app.waitFor('Playlist 1, 5 songs');
  await until(() => t.fake.device, 'the player to register its device with Spotify');
  return app;
}
async function playing(app) {
  await app.press('Playlist 1, 5 songs');
  await app.press(ID.playAll);
  await waitPlayback(p => !p.paused, 'playback to start');
  await app.waitName(ID.toggle, 'Pause');
  await app.press(ID.back);
}

// A test that fails while it holds one leaves none behind for the next.
afterEach(async () => { for (let n = 13; n <= 24; n++) await t.driver.cmd(`hotkey-drop ${ALL} ${F(n)}`); });

test('no shortcut is set until the user picks one, and a screen reader reads each', async () => {
  const app = await signedIn();
  await open(app);
  const tree = await app.tree();
  assert.equal(tree.name, 'Aux keyboard shortcuts');
  const rows = tree.controls.filter(c => c.id >= 400);
  assert.deepEqual(rows.map(c => [c.id, c.name, c.value, c.role]), ROWS.map(r => [r.id, r.name, NONE, ROLE.button]));
  assert.equal(new Set(tree.controls.map(c => c.id)).size, tree.controls.length, 'every control has its own id');
  assert.match(tree.status, /^These work in any program/);
  for (const r of ROWS) {
    assert.equal(regValue(r.value), null, `${r.value} isn't stored`);
    assert.equal(await free(r.n), true, 'nothing is registered');
  }
  // A message nobody registered for does nothing.
  await press(app, PLAY);
  await press(app, UP);
  assert.equal(t.fake.find('PUT', '/v1/me/player/play').length, 0);
  // Back goes to Settings, then to the playlists.
  await app.press(ID.back);
  await app.waitFor('Media keys');
  await app.press(ID.back);
  await app.waitFor('Playlist 1, 5 songs');
});

test('each shortcut is recorded in the flyout, held as a hot key and reaches Spotify, and stays after a restart', async () => {
  let app = await signedIn({ Volume: 50 });
  await playing(app);
  await open(app);
  for (const r of ROWS) {
    await record(app, r);
    await shows(app, r, named(r.n));
    assert.equal(regValue(r.value), stored(r.n));
    assert.equal(await free(r.n), false, `Windows has ${r.name}'s keys for Aux`);
  }
  await app.hide();

  const check = async () => {
    await press(app, PLAY);
    await waitPlayback(p => p.paused, 'Spotify to pause');
    await press(app, PLAY);
    await waitPlayback(p => !p.paused, 'Spotify to play again');
    await press(app, NEXT);
    await waitPlayback(p => p.index === 1, 'the next song');
    await until(() => regValue('LastTrack') === 'spotify:track:t0x1', 'Aux to follow');
    await press(app, PREVIOUS);
    await waitPlayback(p => p.index === 0, 'the previous song');
    // Two steps of 5% up and one down, saved with the flyout closed, and shown when it opens.
    const gain = t.fake.device.volume;
    await press(app, UP);
    await press(app, UP);
    await until(() => t.fake.device.volume > gain * 1.9, 'the volume to go up by two steps');
    assert.equal(regValue('Volume'), 60);
    await press(app, DOWN);
    await until(() => t.fake.device.volume < gain * 1.9, 'the volume to go down');
    assert.equal(regValue('Volume'), 55);
    assert.equal((await app.control(ID.volumeMenu)).value, '55%');
  };
  await check();

  t.fake.state.play = null;
  t.fake.state.devices.clear();
  app = await t.restart({ settings: { Volume: 50 } });
  await until(() => t.fake.device, 'the player to register its device again');
  await until(async () => !(await free(PLAY.n)), 'the shortcuts to be registered again');
  await open(app);
  for (const r of ROWS) await shows(app, r, named(r.n));
  await app.press(ID.back);
  await app.press(ID.back);
  // With nothing playing, play starts the last playlist again, as the media key does.
  await until(async () => (await app.tree()).status === null, 'the player to be ready');
  await press(app, PLAY);
  await waitPlayback(p => p.list === 'pl0000' && !p.paused, 'the last playlist to play');
  await app.waitName(ID.toggle, 'Pause');
  await app.hide();
  await check();
});

test('keys pressed while recording are only recorded, those of a shortcut included', async () => {
  const app = await signedIn(SAVED);
  await playing(app);
  await open(app);
  await until(async () => !(await free(PLAY.n)), 'the shortcuts to be registered');
  // By keyboard: Enter on the row, and the same Enter still held.
  await app.focus(NEXT.id);
  await app.key(VK.tab);
  await app.key(VK.enter);
  await shows(app, PREVIOUS, WAITING);
  await app.combo(0, VK.enter, 'repeat');
  assert.match((await app.tree()).status, /^Backspace clears it and Esc cancels/);
  for (const r of ROWS) assert.equal(await free(r.n), true, 'the shortcuts are off meanwhile');
  await press(app, PLAY); // one that was on its way
  const before = t.fake.state.requests.length;
  for (const vk of [32, VK.right, VK.left, VK.tab, VK.enter, VK.home]) await app.key(vk);
  await app.type('a ');
  await shows(app, PREVIOUS, WAITING);
  await new Promise(r => setTimeout(r, 500));
  assert.equal(play().paused, false, 'Space and the shortcut did not pause');
  assert.equal(play().index, 0, 'the arrows did not skip');
  assert.equal(t.fake.state.requests.slice(before).filter(r => /player|search/.test(r.path || r.url || '')).length, 0);
  assert.equal((await app.tree()).name, 'Aux keyboard shortcuts', 'and the screen stayed');
  // Its own keys, as Alt and F10 send them, are simply recorded again; still held, they do nothing.
  await app.combo(ALL, F(PREVIOUS.n), 'sys');
  await shows(app, PREVIOUS, named(PREVIOUS.n));
  for (const r of ROWS) assert.equal(await free(r.n), false, `${r.name} is back`);
});

test('Esc, closing the flyout and losing the focus cancel; Backspace and Delete clear', async () => {
  const app = await signedIn(SAVED);
  await open(app);
  const kept = async what => {
    await shows(app, PLAY, named(PLAY.n));
    assert.equal(regValue(PLAY.value), stored(PLAY.n), `${what} keeps what is saved`);
    assert.equal(await free(PLAY.n), false, `${what} gives Windows the shortcuts back`);
  };
  await app.press(PLAY.id);
  await shows(app, PLAY, WAITING);
  await app.key(VK.escape);
  await kept('Esc');
  await app.combo(0, VK.escape, 'repeat');
  assert.equal((await app.tree()).name, 'Aux keyboard shortcuts', 'Esc still held goes no further');

  await app.press(PLAY.id);
  await shows(app, PLAY, WAITING);
  await t.driver.cmd('killfocus');
  await kept('losing the focus');

  await app.press(PLAY.id);
  await shows(app, PLAY, WAITING);
  await app.hide();
  assert.equal(await free(PLAY.n), false, 'closing gives Windows the shortcuts back');
  await open(app);
  await kept('closing');

  for (const [row, vk] of [[PLAY, 8], [NEXT, VK.delete]]) {
    await app.press(row.id);
    await shows(app, row, WAITING);
    await app.key(vk);
    await shows(app, row, NONE);
    assert.equal(await free(row.n), true, `${row.name}'s keys are let go`);
  }
  await t.restart();
  await until(async () => !(await free(UP.n)), 'the other shortcuts to be registered');
  assert.equal(await free(PLAY.n), true, 'the cleared one stays cleared');
  await open(t.app);
  await shows(t.app, PLAY, NONE);
  await shows(t.app, UP, named(UP.n));
});

test('while recording, the row shows the modifiers held and has a button that clears it', async () => {
  const app = await signedIn(SAVED);
  await open(app);
  const clear = async () => (await app.tree()).controls.filter(c => c.id >= 410);
  assert.deepEqual(await clear(), [], 'only while recording');
  await app.press(NEXT.id);
  await shows(app, NEXT, WAITING);
  assert.deepEqual((await clear()).map(c => [c.id, c.name, c.role]), [[CLEAR + NEXT.hotkey, 'Clear next', ROLE.button]]);
  await app.combo(MOD.ctrl | MOD.alt, VK_ALT, 'sys hold');
  await shows(app, NEXT, 'Ctrl+Alt+…');
  await app.combo(0, VK_ALT, 'sys');
  await shows(app, NEXT, WAITING);
  assert.equal(regValue(NEXT.value), stored(NEXT.n), 'modifiers alone change nothing');

  // With the pointer: the press must not end the recording before the button gets it.
  await app.mouse([270, 115]);
  await shows(app, NEXT, NONE);
  assert.equal(regValue(NEXT.value), 0);
  assert.equal(await free(NEXT.n), true, 'its keys are let go');
  assert.equal(await free(PLAY.n), false, 'the others are back');
  assert.deepEqual(await clear(), []);

  // One without keys has nothing to clear.
  await app.press(NEXT.id);
  await shows(app, NEXT, WAITING);
  assert.deepEqual(await clear(), []);
  assert.match((await app.tree()).status, /^Esc cancels\. If nothing happens/);
});

test('a letter, Shift with a letter, F12 and another action’s keys are refused, saying why', async () => {
  const app = await signedIn({ [PLAY.value]: stored(PLAY.n) });
  await open(app);
  await app.press(NEXT.id);
  await shows(app, NEXT, WAITING);
  const refused = async (why, ...combo) => {
    await app.combo(...combo);
    await app.waitStatus(why);
    assert.equal((await app.control(NEXT.id)).value, WAITING, 'it goes on waiting');
    assert.equal(regValue(NEXT.value), null);
  };
  const more = 'Use Ctrl, Alt or Win with another key, or one of F1 to F24 by itself.';
  await refused(more, 0, 0x50);
  await refused(`Play or pause already uses ${named(PLAY.n)}.`, ALL, F(PLAY.n));
  await refused(more, MOD.shift, 0x50);
  await refused('Windows keeps F12 for itself. Add Ctrl, Alt or Win.', 0, F(12), 'sys');
  await app.combo(ALL, F(NEXT.n));
  await shows(app, NEXT, named(NEXT.n));
  await app.waitStatus(/^These work in any program/);
  await shows(app, PLAY, named(PLAY.n));
});

test('keys another program has are refused and the old ones kept; saved ones it has are tried again', async () => {
  const app = await signedIn({ [PLAY.value]: stored(PLAY.n) });
  await open(app);
  await t.driver.cmd(`hotkey-hold ${ALL} ${F(20)}`);
  await record(app, PLAY, 20);
  await app.waitStatus(`Another program is using ${named(20)}.`);
  assert.equal(regValue(PLAY.value), stored(PLAY.n));
  await app.key(VK.escape);
  await shows(app, PLAY, named(PLAY.n));
  assert.equal(await free(PLAY.n), false, 'the old one still works');

  // Saved, but another program had it first when Aux started.
  await app.stop();
  await t.driver.cmd(`hotkey-hold ${ALL} ${F(PLAY.n)}`);
  const again = await signedIn();
  await open(again);
  await shows(again, PLAY, `${named(PLAY.n)}, unavailable`);
  await again.waitStatus('Another program is using the keys for play or pause.');
  assert.equal(regValue(PLAY.value), stored(PLAY.n), 'it stays saved');
  await t.driver.cmd(`hotkey-drop ${ALL} ${F(PLAY.n)}`);
  await again.press(ID.back);
  await again.press(ID.shortcuts);
  await shows(again, PLAY, named(PLAY.n));
  assert.equal(await free(PLAY.n), false, 'opening the screen took it');
});

test('shortcuts are Aux’s only while it is signed in, and a stored value that makes no sense is none', async () => {
  // Media keys off, as in every test here: the two don't depend on each other.
  const nonsense = { [NEXT.value]: 0x50, [PREVIOUS.value]: 0xFFFFFFFF, [UP.value]: 0x0711, [DOWN.value]: 0x10000 | stored(17) };
  let app = await signedIn({ [PLAY.value]: stored(PLAY.n), ...nonsense });
  await until(async () => !(await free(PLAY.n)), 'the shortcut to be registered');
  await open(app);
  for (const r of [NEXT, PREVIOUS, UP, DOWN]) assert.equal((await app.control(r.id)).value, NONE);
  await app.press(ID.back);
  await app.press('Sign out');
  await app.waitFor('Sign in');
  await until(() => free(PLAY.n), 'signing out to let go of the shortcut');
  // Still there to change, but Windows gets it only once signed in.
  await open(app);
  await shows(app, PLAY, named(PLAY.n));
  await record(app, PLAY, 21);
  await shows(app, PLAY, named(21));
  assert.equal(await free(21), true);
  await app.stop();

  app = await signedIn();
  await until(async () => !(await free(21)), 'signing in to register it');
  await app.stop();
  assert.equal(await free(21), true, 'quitting lets go of it');
});
