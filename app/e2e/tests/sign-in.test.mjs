// e2e: the real Aux debug build as a new user, its browser setup page in a real (headless)
// Chromium, and a local fake of Spotify's accounts service and Web API.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { CLIENT_ID, CREDENTIAL, regValue } from '../lib/app.mjs';
import { suite } from '../lib/suite.mjs';

const t = suite({ browser: true });

/// Presses Sign in and opens the setup page the app would open in the browser.
async function openSetup(app) {
  await app.press('Sign in');
  const line = await app.waitLog(/setup page http:\/\/127\.0\.0\.1:8989\/setup\?k=/);
  const page = await (await t.browser.newContext({ ignoreHTTPSErrors: true })).newPage();
  await page.goto(line.split('setup page ')[1]);
  return page;
}

async function submitId(page, id) {
  await page.getByPlaceholder('Client ID').fill(id);
  await page.getByRole('button', { name: 'Continue' }).click();
}

const storedToken = async () => (await t.driver.cmd('credread ' + CREDENTIAL)).value;

test('a new user signs in through the setup page, sees their playlists, and stays signed in after a restart', async () => {
  let app = await t.start();
  await app.waitStatus('Signed out');

  const page = await openSetup(app);
  // A mistyped ID is refused on the page, which stays usable.
  await submitId(page, 'not-a-client-id');
  await page.getByRole('alert').filter({ hasText: 'isn’t a Client ID' }).waitFor();

  // Upper case is accepted and stored lower-cased; Continue must go on to Spotify (0.2.0's form
  // policy cancelled that redirect, so nothing happened) and come back signed in.
  await submitId(page, CLIENT_ID.toUpperCase());
  await page.waitForURL(u => u.href.startsWith('http://127.0.0.1:8989/login'), { timeout: 15_000 });
  await page.getByRole('heading', { name: 'You’re signed in' }).waitFor();
  await page.context().close();

  const authorize = t.fake.find('GET', '/authorize').at(-1);
  assert.equal(authorize.query.client_id, CLIENT_ID);
  for (const scope of ['streaming', 'user-modify-playback-state', 'playlist-read-private']) {
    assert.ok(authorize.query.scope.split(' ').includes(scope), `scope ${scope} is asked for`);
  }
  // The fake only issues tokens for a matching PKCE verifier, so a token here proves it.
  await app.waitFor('Playlist 1, 5 songs');
  assert.equal((await app.tree()).status, null, 'no status once ready');
  assert.deepEqual((await app.names()).filter(n => n.startsWith('Playlist ')), ['Playlist 1, 5 songs', 'Playlist 2, 5 songs', 'Playlist 3, 5 songs']);
  const token = await storedToken();
  assert.ok(t.fake.state.refresh.has(token), 'the refresh token Spotify issued is in Credential Manager');
  assert.equal(regValue('ClientId'), CLIENT_ID);

  // Started again: no browser, the stored sign-in is used.
  t.fake.state.requests.length = 0;
  app = await t.restart();
  await app.waitFor('Playlist 1, 5 songs');
  const refresh = t.fake.find('POST', '/api/token').map(r => Object.fromEntries(new URLSearchParams(r.body)));
  assert.deepEqual(refresh.map(r => [r.grant_type, r.refresh_token, r.client_id]), [['refresh_token', token, CLIENT_ID]]);
});

test('cancelling on Spotify’s page says so in the browser and in Aux', async () => {
  const app = await t.start();
  t.fake.state.authorize = 'deny';
  const page = await openSetup(app);
  await submitId(page, CLIENT_ID);
  await page.getByRole('heading', { name: 'Sign-in was cancelled' }).waitFor();
  await page.context().close();
  await app.waitStatus('Sign-in was cancelled.');
  await app.waitFor('Sign in');
  assert.equal(await storedToken(), null);
});

test('a sign-in Spotify has revoked asks the user to sign in again and is forgotten', async () => {
  let app = await t.start({ signedIn: true });
  await app.waitFor('Playlist 1, 5 songs');
  t.fake.revokeAll();
  app = await t.restart();
  await app.waitStatus('Your Spotify sign-in expired. Sign in again.');
  await app.waitFor('Sign in');
  assert.equal(await storedToken(), null);
});

test('signing out forgets the sign-in but keeps the Client ID for next time', async () => {
  const app = await t.start({ signedIn: true });
  await app.waitFor('Playlist 1, 5 songs');
  await app.press('Settings');
  await app.press('Sign out');
  await app.waitFor('Sign in');
  assert.equal(await storedToken(), null);
  assert.equal(regValue('ClientId'), CLIENT_ID);
});
