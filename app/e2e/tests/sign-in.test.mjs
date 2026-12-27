// e2e: the real Aux debug build as a new user, its browser setup page in a real (headless)
// Chromium, and a local fake of Spotify's accounts service and Web API.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { CLIENT_ID, CREDENTIAL, ID, regValue, until } from '../lib/app.mjs';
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
  for (const scope of ['streaming', 'user-modify-playback-state', 'playlist-read-private', 'playlist-modify-public', 'playlist-modify-private', 'user-library-read']) {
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

test('an address for the browser that would add headers to the reply is refused', async () => {
  // Spotify's script runs in the player page, so an address from there can't be trusted. It ends up in a
  // reply's header and is handed to the browser.
  const app = await t.start({ signedIn: true });
  await until(() => t.fake.device, 'the player to register');
  await app.waitFor('Playlist 1, 5 songs');
  const send = tail => t.fake.sendAsPage({ t: 'authUrl', more: 'liked', url: 'https://accounts.spotify.com/authorize?state=' + tail });
  for (const tail of ['bad1\r\nSet-Cookie: planted=1', 'bad2" --planted', 'bad3 planted', 'bad4\\planted']) send(tail);
  // The plain one after them is taken, so the others had arrived and were refused.
  send('good');
  await app.waitLog(/setup page https:\/\/accounts\.spotify\.com\/authorize\?state=good/);
  assert.ok(!app.log.some(l => /state=bad/.test(l)), 'none of the others reached the browser');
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

test('signing out holds when Spotify answers an earlier request afterwards', async () => {
  const app = await t.start({ signedIn: true });
  await app.waitFor('Playlist 1, 5 songs');
  // The access token runs out, and Spotify is slow to answer with a new sign-in.
  t.fake.state.access.clear();
  t.fake.fail('POST', '/api/token', 200, { body: { access_token: 'late', token_type: 'Bearer', expires_in: 3600, refresh_token: 'late-refresh' } });
  const release = t.fake.hold('POST', '/api/token');
  const asked = t.fake.find('POST', '/api/token').length;
  await app.press('Playlist 1, 5 songs');
  await until(() => t.fake.find('POST', '/api/token').length > asked, 'Aux to ask for a new token');
  await app.press(ID.back);
  await app.press(ID.settings);
  await app.press(ID.signOut);
  await app.waitFor('Sign in');
  release();
  await new Promise(r => setTimeout(r, 1500));
  assert.equal((await t.driver.cmd('credread ' + CREDENTIAL)).value ?? null, null, 'no sign-in is stored');
  assert.ok(await app.control('Sign in'));
});

test('signing out keeps the Client ID, so signing in again only takes Continue', async () => {
  const app = await t.start({ signedIn: true, settings: { Theme: 1 } });
  await app.waitFor('Playlist 1, 5 songs');
  await app.press('Settings');
  await app.press('Sign out');
  await app.waitFor('Sign in');
  assert.equal(await storedToken(), null);
  assert.equal(regValue('ClientId'), CLIENT_ID);

  const page = await openSetup(app);
  assert.equal(await page.getByRole('textbox', { name: 'Client ID' }).inputValue(), CLIENT_ID);
  // The page looks like the flyout: light, as Settings has it here.
  assert.equal(await page.evaluate(() => getComputedStyle(document.body).backgroundColor), 'rgb(250, 250, 250)');
  // Making a Spotify app is out of the way, but still there for using another one.
  const create = page.getByText('Create app');
  assert.equal(await create.isVisible(), false);
  await page.getByText('Use another Spotify app').click();
  assert.equal(await create.isVisible(), true);
  await page.getByRole('button', { name: 'Continue' }).click();
  await page.getByRole('heading', { name: 'You’re signed in' }).waitFor();
  await page.context().close();
  await app.waitFor('Playlist 1, 5 songs');
});
