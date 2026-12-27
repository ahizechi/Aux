// e2e: the real Aux debug build's Settings, as a separate profile (its own registry key and
// Startup entry); signed out, so its media-key hook never takes the keys from an installed copy.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { EXE, RUN_KEY, RUN_NAME, STATE_CHECKED, regValue, until } from '../lib/app.mjs';
import { suite } from '../lib/suite.mjs';

const t = suite();
// A press is handled on the app's own thread; the registry is read once it has been.
const saved = (name, want, key) => until(() => regValue(name, key) === want, `${name} to be ${want}`);
const checked = async (app, name) => ((await app.waitFor(name)).state & STATE_CHECKED) !== 0;

test('settings are saved, survive a restart, and Startup starts this copy', async () => {
  let app = await t.start();
  await app.press('Settings');
  assert.equal(await checked(app, 'System theme'), true, 'follows Windows by default');
  const songTitle = await checked(app, 'Song title');
  assert.equal(await checked(app, 'Cover colour'), false, 'off until asked for');
  assert.equal(await checked(app, 'Glass'), false, 'off until asked for');

  await app.press('Dark theme');
  await app.press('Teal accent');
  await app.press('Cover colour');
  await app.press('Glass');
  await app.press('Song title');
  await app.press('Media keys');
  await app.press('Startup');
  await saved('Theme', 2);
  await saved('Accent', 2);
  await saved('CoverColour', 1);
  await saved('Glass', 1);
  await saved('BandText', songTitle ? 0 : 1);
  await saved('MediaKeys', 1);
  await saved(RUN_NAME, `"${EXE}"`, RUN_KEY);

  app = await t.restart();
  await app.press('Settings');
  assert.equal(await checked(app, 'Dark theme'), true);
  assert.equal(await checked(app, 'System theme'), false);
  assert.equal(await checked(app, 'Teal accent'), true);
  assert.equal(await checked(app, 'Cover colour'), true);
  assert.equal(await checked(app, 'Glass'), true);
  assert.equal(await checked(app, 'Song title'), !songTitle);
  assert.equal(await checked(app, 'Media keys'), true);
  assert.equal(await checked(app, 'Startup'), true);

  await app.press('Startup');
  await saved(RUN_NAME, null, RUN_KEY);
});
