// e2e: the real Aux debug build, playing past the end of a playlist into songs Spotify picks (from
// a local fake of Spotify), and adding one of those to the playlist with the player's plus.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { CREDENTIAL, ID, until } from '../lib/app.mjs';
import { OLD_SCOPE } from '../lib/fake-spotify.mjs';
import { suite } from '../lib/suite.mjs';

const t = suite({ browser: true });
const extra = (n, more = {}) => ({ name: `Extra ${n}`, uri: `spotify:track:extra${n}`, duration_ms: 180_000, artists: [{ name: 'Someone New' }],
  album: { name: 'Elsewhere', images: [{ url: 'https://i.scdn.co/image/c9', width: 300, height: 300 }] }, ...more });
const ITEMS = '/v1/playlists/pl0000/items';
const added = () => t.fake.find('POST', ITEMS).map(r => JSON.parse(r.body));
const inPlaylist = () => t.fake.state.lib.tracks.pl0000.map(s => s.uri);
const plus = app => app.control(ID.addSong);
const storedToken = async () => (await t.driver.cmd('credread ' + CREDENTIAL)).value;

/// Waits for a row at the end of the open song list, which is below the ones that fit.
const lastRow = (app, name) => until(async () => { await app.wheel(-20); return app.control(name); }, `the row ${name}`);

/// Plays the last song of playlist `row`, then goes on to what Spotify picks after it.
async function playPastTheEnd(row = 'Playlist 1, 5 songs', id = 'pl0000') {
  const app = await t.start({ signedIn: true });
  await app.waitFor(row);
  await until(() => t.fake.device, 'the player to register its device with Spotify');
  await app.press(row);
  if (id === 'pl0000') await app.press('Song 1.5 by Artist 5');
  else {
    await app.press(ID.playAll);
    await until(() => t.fake.playback?.list === id, 'the playlist to play');
    for (let i = 1; i < 5; i++) { await app.press(ID.next); await until(() => t.fake.playback.index === i, `song ${i + 1}`); }
  }
  await until(() => t.fake.playback?.list === id && t.fake.playback.index === 4, 'the last song to play');
  await app.waitName(ID.toggle, 'Pause');
  assert.equal(await plus(app), null, 'no plus for a song that is in the playlist');
  await app.press(ID.next);
  await until(() => t.fake.playback.extra, 'Spotify to go on to a song of its own');
  return app;
}

test('a song Spotify plays after a playlist is added to it with one press, once', async () => {
  t.fake.state.after = [extra(1), extra(2)];
  const app = await playPastTheEnd();
  assert.equal((await app.waitFor(ID.addSong)).name, 'Add to Playlist 1');
  await app.press(ID.addSong);
  await app.waitStatus('Added to Playlist 1');
  assert.deepEqual(added(), [{ uris: ['spotify:track:extra1'] }]);
  assert.equal(inPlaylist().at(-1), 'spotify:track:extra1');
  // It is in the open song list and the count, and the plus is gone.
  await lastRow(app, 'Extra 1 by Someone New, playing');
  assert.equal(await plus(app), null, 'no plus once it is in the playlist');
  await app.press(ID.back);
  await app.waitFor('Playlist 1, 6 songs, playing');
  // The next one can be added too.
  await app.press(ID.next);
  await app.waitFor(ID.addSong);
});

test('the plus still knows the playlist once Spotify no longer names it', async () => {
  t.fake.state.after = [extra(1)];
  t.fake.state.afterNamesPlaylist = false;
  const app = await playPastTheEnd();
  await app.press('Add to Playlist 1');
  await app.waitStatus('Added to Playlist 1');
  assert.deepEqual(added(), [{ uris: ['spotify:track:extra1'] }]);
  await until(async () => !(await plus(app)), 'the plus to go');
});

test('no plus after someone else’s playlist, or for a song the playlist has from another album or region', async () => {
  // Playlist 2 isn't the user's.
  t.fake.state.after = [extra(1)];
  let app = await playPastTheEnd('Playlist 2, 5 songs', 'pl0001');
  await new Promise(r => setTimeout(r, 700));
  assert.equal(await plus(app), null, 'after someone else\u2019s playlist');
  await app.stop();

  // Song 1.2 again from another album, a stand-in for song 1.3 here, then a new one.
  t.fake.state.play = null;
  t.fake.state.after = [extra(1, { name: 'Song 1.2', artists: [{ name: 'Artist 2' }] }), extra(2, { linked_from: { uri: 'spotify:track:t0x2' } }), extra(3)];
  app = await playPastTheEnd();
  await new Promise(r => setTimeout(r, 700));
  assert.equal(await plus(app), null, 'the same song from another album');
  await app.press(ID.next);
  await until(() => t.fake.playback.extra.name === 'Extra 2', 'the stand-in to play');
  await new Promise(r => setTimeout(r, 700));
  assert.equal(await plus(app), null, 'a regional stand-in for a song it has');
  await app.press(ID.next);
  await app.waitFor(ID.addSong);
});

test('no plus for music from outside the library, or for what Spotify plays after that', async () => {
  t.fake.state.after = [extra(1)];
  const app = await playPastTheEnd();
  await app.waitFor(ID.addSong);
  t.fake.playElsewhere('spotify:album:elsewhere', extra(7));
  await until(async () => !(await plus(app)), 'the plus to go when an album plays');
  t.fake.playElsewhere(null, extra(8));
  await new Promise(r => setTimeout(r, 700));
  assert.equal(await plus(app), null, 'after the album');
  // Back to the playlist, and past its end again: there it is.
  await app.press('Song 1.5 by Artist 5');
  await until(() => t.fake.playback.index === 4 && !t.fake.playback.extra, 'the playlist to play again');
  await app.waitFor('Song 1.5 by Artist 5, playing');
  await app.press(ID.next);
  await app.waitFor(ID.addSong);
});

/// Presses + with an older sign-in and allows adding in the browser, which loads the playlists
/// again beside the add itself. `meanwhile` runs while the browser is asking.
async function allowAdding(app, meanwhile) {
  await app.waitFor(ID.addSong);
  await app.press(ID.addSong);
  const url = (await app.waitLog(/setup page https:/)).split('setup page ')[1];
  await meanwhile?.();
  const context = await t.browser.newContext({ ignoreHTTPSErrors: true });
  await (await context.newPage()).goto(url);
  await context.close();
}

test('an added song is counted once when the playlists load again with it before Spotify answers the add', async () => {
  t.fake.state.scope = OLD_SCOPE;
  t.fake.state.after = [extra(1)];
  const app = await playPastTheEnd();
  await app.press(ID.back);
  const list = t.fake.hold('GET', '/v1/me/playlists', { arrives: true }), answer = t.fake.hold('POST', ITEMS);
  await allowAdding(app);
  await until(() => inPlaylist().length === 6, 'Spotify to have the song');
  list();
  await app.waitFor('Playlist 1, 6 songs, playing');
  answer();
  await app.waitStatus('Added to Playlist 1');
  assert.ok(await app.control('Playlist 1, 6 songs, playing'), 'still 6');
});

test('an added song stays counted when a playlist list from before it arrives late', async () => {
  t.fake.state.scope = OLD_SCOPE;
  t.fake.state.after = [extra(1)];
  const app = await playPastTheEnd();
  await app.press(ID.back);
  const list = t.fake.hold('GET', '/v1/me/playlists');
  await allowAdding(app);
  await app.waitStatus('Added to Playlist 1');
  list();
  await new Promise(r => setTimeout(r, 1000));
  assert.ok(await app.control('Playlist 1, 6 songs, playing'), 'still 6');
});

test('songs still loading when adding is allowed show once they arrive', async () => {
  t.fake.state.scope = OLD_SCOPE;
  t.fake.state.after = [extra(1)];
  const app = await playPastTheEnd();
  await app.press(ID.back);
  const songs = t.fake.hold('GET', '/v1/playlists/pl0002/items');
  await allowAdding(app, async () => {
    await app.press('Playlist 3, 5 songs');
    await until(() => t.fake.find('GET', '/v1/playlists/pl0002/items').length, 'the songs to be asked for');
  });
  await app.waitStatus('Added to Playlist 1');
  songs();
  await app.waitFor('Song 3.1 by Artist 1');
});

test('allowing it while Spotify has lost the player doesn’t say the player is ready', async () => {
  t.fake.state.scope = OLD_SCOPE;
  t.fake.state.after = [extra(1)];
  const app = await playPastTheEnd();
  await allowAdding(app, async () => { t.fake.dropDevice(); await until(async () => (await app.tree()).status !== null, 'the player to be lost'); });
  await until(() => added().length === 1, 'the song to be added');
  await app.waitStatus('Connecting');
});

test('songs asked for before signing out don’t get in the way of the plus after signing in again', async () => {
  const app = await t.start({ signedIn: true });
  await app.waitFor('Playlist 1, 5 songs');
  t.fake.fail('GET', ITEMS, 500);
  const songs = t.fake.hold('GET', ITEMS);
  await app.press('Playlist 1, 5 songs');
  await until(() => t.fake.find('GET', ITEMS).length, 'the songs to be asked for');
  await app.press(ID.back);
  await app.press(ID.settings);
  await app.press(ID.signOut);
  await app.waitFor('Sign in');
  songs();
  await new Promise(r => setTimeout(r, 700));
  await app.press('Sign in');
  const context = await t.browser.newContext({ ignoreHTTPSErrors: true });
  const page = await context.newPage();
  await page.goto((await app.waitLog(/setup page http:/)).split('setup page ')[1]);
  await page.getByRole('button', { name: 'Continue' }).click();
  await page.getByRole('heading', { name: 'You’re signed in' }).waitFor();
  await context.close();
  await app.press('Playlist 3, 5 songs');
  await until(() => t.fake.device, 'the player to register its device with Spotify');
  await app.press(ID.playAll);
  await until(() => t.fake.playback?.list === 'pl0002', 'the playlist to play');
  t.fake.playElsewhere('spotify:playlist:pl0000', extra(1));
  assert.equal((await app.waitFor(ID.addSong)).name, 'Add to Playlist 1');
});

test('signing out while a song is being added doesn’t ask to sign in again when Spotify refuses it', async () => {
  t.fake.state.after = [extra(1)];
  const app = await playPastTheEnd();
  await app.waitFor(ID.addSong);
  t.fake.fail('POST', ITEMS, 403, { body: { error: { status: 403, message: 'Insufficient client scope' } } });
  const answer = t.fake.hold('POST', ITEMS);
  await app.press(ID.addSong);
  await until(() => t.fake.find('POST', ITEMS).length, 'the add to be sent');
  await app.press(ID.back);
  await app.press(ID.settings);
  await app.press(ID.signOut);
  await app.waitFor('Sign in');
  answer();
  await new Promise(r => setTimeout(r, 1000));
  assert.equal(app.log.some(l => l.includes('setup page ')), false, 'no browser page');
});

test('a song Spotify refuses to add says so and can be tried again', async () => {
  t.fake.state.after = [extra(1)];
  const app = await playPastTheEnd();
  t.fake.fail('POST', ITEMS, 500);
  await app.press(ID.addSong);
  await app.waitStatus('Couldn’t add that song. Try again.');
  assert.equal(inPlaylist().length, 5);
  await app.press(ID.addSong);
  await app.waitStatus('Added to Playlist 1');
  assert.equal(inPlaylist().length, 6);
});

test('an older sign-in is asked once, in the browser, to allow adding, and music and sign-in carry on', async () => {
  t.fake.state.scope = OLD_SCOPE;
  t.fake.state.after = [extra(1), extra(2)];
  const app = await playPastTheEnd();
  const before = await storedToken();
  const pagesOpened = () => app.log.filter(l => l.includes('setup page ')).map(l => l.split('setup page ')[1]);
  const browser = await t.browser.newContext({ ignoreHTTPSErrors: true });
  const page = await browser.newPage();

  // Turned down: nothing changes, and Aux is still signed in and playing.
  t.fake.state.authorize = 'deny';
  await app.press(ID.addSong);
  await until(() => pagesOpened().length === 1, 'the browser to be asked');
  assert.match(pagesOpened()[0], /^https:\/\/accounts\.spotify\.com\/authorize\?/, 'straight to Spotify, without the setup page');
  await page.goto(pagesOpened()[0]);
  await page.getByRole('heading', { name: 'Nothing was changed' }).waitFor();
  await app.waitStatus('Sign-in was cancelled.');
  assert.equal(await storedToken(), before);
  assert.equal(added().length, 0);
  assert.equal(t.fake.playback.paused, false);

  // Allowed: the song that was asked for goes in without another press.
  t.fake.state.authorize = 'allow';
  await app.press(ID.addSong);
  await until(() => pagesOpened().length === 2, 'the browser to be asked again');
  await page.goto(pagesOpened()[1]);
  await page.getByRole('heading', { name: 'Aux can add songs now' }).waitFor();
  await browser.close();
  await until(() => added().length === 1, 'the song to be added');
  assert.deepEqual(added(), [{ uris: ['spotify:track:extra1'] }]);
  await lastRow(app, 'Extra 1 by Someone New, playing');
  assert.equal(t.fake.playback.paused, false, 'the music never stopped');
  assert.equal(t.fake.state.devices.size, 1, 'on the same player');
  const after = await storedToken();
  assert.ok(after !== before && t.fake.state.scopes.get(after).includes('playlist-modify-private'), 'the new sign-in is kept');

  // From now on it just adds.
  await app.press(ID.next);
  await app.press(ID.addSong);
  await until(() => added().length === 2, 'the next song to be added');
  assert.equal(pagesOpened().length, 2);
});

test('allowing it as another Spotify account changes nothing and says why', async () => {
  t.fake.state.scope = OLD_SCOPE;
  t.fake.state.after = [extra(1)];
  const app = await playPastTheEnd();
  const before = await storedToken();
  t.fake.state.browserUser = { id: 'someone-else', display_name: 'Someone Else', product: 'premium' };
  await allowAdding(app);
  await app.waitStatus('That was a different Spotify account. The song wasn’t added.');
  assert.equal(await storedToken(), before, 'the sign-in is the same');
  assert.equal(added().length, 0);
  assert.equal(t.fake.playback.paused, false);
  await app.press(ID.back);
  await app.waitFor('Playlist 1, 5 songs, playing');
});

test('a song added on another device is noticed: no plus for it', async () => {
  t.fake.state.after = [extra(1)];
  const app = await playPastTheEnd();
  await app.waitFor(ID.addSong);
  const list = t.fake.state.lib.lists[0];
  t.fake.state.lib.tracks.pl0000.push(extra(1));
  list.total++; list.version++;
  // The playlists load again when the flyout opens after a while, and after allowing Aux to add
  // songs, which is quicker here. (The add itself is made to fail: this is about the reload.)
  t.fake.fail('POST', ITEMS, 403, { body: { error: { status: 403, message: 'Insufficient client scope' } } });
  await app.press(ID.addSong);
  const url = (await app.waitLog(/setup page https:/)).split('setup page ')[1];
  t.fake.fail('POST', ITEMS, 500);
  const context = await t.browser.newContext({ ignoreHTTPSErrors: true });
  await (await context.newPage()).goto(url);
  await context.close();
  await lastRow(app, 'Extra 1 by Someone New, playing');
  assert.equal(await plus(app), null);
});
