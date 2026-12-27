// e2e: the real Aux debug build searching the fake Spotify for songs: typing, the results, playing
// one from its album, and what it says when Spotify has none, fails or has been asked too often.
// Not covered: the clipboard, which the test desktop shares with the user's, and input methods.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { CTRL, ID, ROLE, VK, regValue, until } from '../lib/app.mjs';
import { albums } from '../lib/fake-spotify.mjs';
import { suite } from '../lib/suite.mjs';

const t = suite();
const SEARCH = '/v1/search';
const asked = () => t.fake.find('GET', SEARCH).map(r => r.query.q);
const lastPlay = () => JSON.parse(t.fake.find('PUT', '/v1/me/player/play').at(-1).body);
const box = async app => (await app.waitFor(ID.searchBox)).value ?? ''; // Windows gives an empty text as none
const songs = async app => (await app.names()).filter(n => / by /.test(n));
const pause = ms => new Promise(r => setTimeout(r, ms));
/// Longer than typing has to pause before Aux searches.
const SETTLED = 900;

async function start(opts = {}) {
  t.fake.state.albums = albums(['Harbour', 'Meadow', 'Harbour Lights']);
  const app = await t.start({ signedIn: true, ...opts });
  await app.waitFor('Playlist 1, 5 songs');
  await until(() => t.fake.device, 'the player to register its device with Spotify');
  return app;
}
async function open(opts) {
  const app = await start(opts);
  await app.press('Search');
  await app.waitFor(ID.searchBox);
  return app;
}

test('songs are found once the typing pauses, with one request, and play from their album', async () => {
  const app = await open();
  assert.equal((await app.tree()).name, 'Aux search');
  assert.equal((await app.control(ID.searchBox)).role, ROLE.text);
  for (const c of 'meadow') await app.type(c);
  assert.equal(await box(app), 'meadow');
  await app.waitFor('Meadow 2 by Band 2');
  // The words are in the address, which the web player's disk cache would keep.
  assert.equal(t.fake.find('GET', SEARCH)[0].headers['cache-control'], 'no-cache', 'asked for without being cached');
  await app.waitStatus('3 songs found');
  assert.deepEqual(asked(), ['meadow']);

  await app.press('Meadow 2 by Band 2');
  await app.waitFor('Meadow 2 by Band 2, playing');
  await until(() => t.fake.playback?.list === 'spotify:album:al1' && t.fake.playback.index === 1, 'the song to play from its album');
  assert.deepEqual([lastPlay().context_uri, lastPlay().offset.uri], ['spotify:album:al1', 'spotify:track:al1x1']);
  // The album goes on, and none of the user's playlists is offered for the song.
  await app.press(ID.next);
  await app.waitFor('Meadow 3 by Band 2, playing');
  assert.equal(await app.control(ID.addSong), null, 'no plus');
  assert.equal(await box(app), 'meadow', 'the search stays open');
});

test('play-again keeps the playlist after a found song has played', async () => {
  const app = await start();
  await app.press('Playlist 1, 5 songs');
  await app.press('Song 1.2 by Artist 2');
  await until(() => regValue('LastTrack') === 'spotify:track:t0x1', 'the playlist to be remembered');
  await app.press(ID.back);
  await app.press('Search');
  await app.type('meadow');
  await app.press('Meadow 1 by Band 2');
  await app.waitFor('Meadow 1 by Band 2, playing');
  await until(() => t.fake.playback.list === 'spotify:album:al1', 'the album to play');
  await pause(300);
  assert.deepEqual([regValue('LastPlaylist'), regValue('LastTrack')], ['spotify:playlist:pl0000', 'spotify:track:t0x1']);
});

test('one character, and going back to the same words, ask Spotify nothing', async () => {
  const app = await open();
  await app.type('m');
  await pause(SETTLED);
  assert.deepEqual(asked(), []);
  await app.waitStatus(/^Any song on Spotify/);
  await app.type('eadow');
  await app.waitFor('Meadow 1 by Band 2');
  await app.type(' ');
  await app.type('x');
  await app.type('\b');
  await pause(SETTLED);
  assert.deepEqual(asked(), ['meadow']);
  // Down to one character: the results go.
  await app.type('\b'.repeat(6));
  assert.equal(await box(app), 'm');
  await until(async () => (await songs(app)).length === 0, 'the results to go');
});

test('a late answer to an earlier search is not shown', async () => {
  const app = await open();
  const release = t.fake.hold('GET', SEARCH);
  await app.type('harbour');
  await until(() => asked().length === 1, 'the first search');
  await app.waitStatus('Searching');
  await app.type(CTRL.a + 'meadow');
  await app.waitFor('Meadow 1 by Band 2');
  release();
  await pause(400);
  assert.deepEqual(await songs(app), ['Meadow 1 by Band 2', 'Meadow 2 by Band 2', 'Meadow 3 by Band 2']);
});

test('no songs, and a failure that Enter tries again', async () => {
  const app = await open();
  await app.type('zzz');
  await app.waitStatus('No songs found.');
  t.fake.fail('GET', SEARCH, 500);
  await app.type(CTRL.a + 'meadow');
  await app.waitStatus('Couldn\u2019t search. Press Enter to try again.');
  assert.equal(await box(app), 'meadow');
  await app.key(VK.enter);
  await app.waitFor('Meadow 1 by Band 2');
  assert.deepEqual(asked(), ['zzz', 'meadow', 'meadow']);
});

test('once Spotify says it is asked too often, nothing more is asked until its time is up', async () => {
  const app = await open();
  t.fake.fail('GET', SEARCH, 429, { headers: { 'Retry-After': '3', 'Access-Control-Expose-Headers': 'Retry-After' }, body: { error: { status: 429, message: 'API rate limit exceeded' } } });
  await app.type('meadow');
  await app.waitStatus(/^Spotify is limiting searches/);
  await app.key(VK.enter);
  await pause(300);
  await app.waitStatus(/^Spotify is limiting searches/);
  assert.equal(asked().length, 1, 'asked once');
  await pause(3000);
  await app.key(VK.enter);
  await app.waitFor('Meadow 1 by Band 2');
  assert.equal(asked().length, 2);
});

test('nothing typed or found is left after Back or closing the flyout', async () => {
  const app = await open();
  await app.type('meadow');
  await app.waitFor('Meadow 1 by Band 2');
  await app.press(ID.back);
  await app.press('Search');
  assert.equal(await box(app), '');
  assert.deepEqual(await songs(app), []);
  await app.type('meadow');
  await app.waitFor('Meadow 1 by Band 2');
  await app.hide();
  assert.equal((await app.tree()).name, 'Aux', 'it opens on the playlists');
  await app.press('Search');
  assert.equal(await box(app), '');
  assert.deepEqual(await songs(app), []);
  // Closed before the pause is over, it doesn't ask either.
  const before = asked().length;
  await app.type('harbour');
  await app.hide();
  await pause(SETTLED);
  assert.equal(asked().length, before);
  assert.ok(!app.log.some(l => /meadow|harbour/i.test(l)), 'what was typed is not logged');
});

test('typing on the playlists opens the search, and the keyboard does the rest', async () => {
  const app = await start();
  await app.type(' ');
  assert.equal((await app.tree()).name, 'Aux', 'Space alone doesn\u2019t');
  await app.type('harbour l');
  assert.equal(await box(app), 'harbour l');
  await app.waitFor('Harbour Lights 1 by Band 3');
  await app.key(VK.down);
  await app.key(VK.down);
  await app.key(VK.enter);
  await app.waitFor('Harbour Lights 2 by Band 3, playing');
  // Up from the first song is the box again; so is typing on a song.
  await app.key(VK.up);
  await app.key(VK.up);
  await app.type('i');
  assert.equal(await box(app), 'harbour li');
  await app.key(VK.down);
  await app.type('g');
  assert.equal(await box(app), 'harbour lig');
  // Escape empties the box, then goes back, then closes.
  await app.key(VK.escape);
  assert.equal(await box(app), '');
  await app.key(VK.escape);
  assert.equal((await app.tree()).name, 'Aux');
  await app.key(VK.escape);
  assert.equal((await t.driver.cmd('tree')).visible, false);
});

test('the box edits like any other: caret, selection, words, emoji, and the mouse', async () => {
  const app = await open();
  await app.type('ac');
  await app.key(VK.left);
  await app.type('b');
  assert.equal(await box(app), 'abc');
  await app.key(VK.home);
  await app.key(VK.delete);
  await app.key(VK.end);
  await app.type('d two words');
  assert.equal(await box(app), 'bcd two words');
  await app.type(CTRL.backspace);
  assert.equal(await box(app), 'bcd two ');
  await app.type('\u{1F3B5}');
  await app.type('é');
  assert.equal(await box(app), 'bcd two \u{1F3B5}é');
  await app.type('\b\b');
  assert.equal(await box(app), 'bcd two ', 'an emoji goes in one press');
  // A click left of the text puts the caret at its start; a drag over it all selects it.
  await app.mouse([50, 24]);
  await app.type('X');
  assert.equal(await box(app), 'Xbcd two ');
  await app.mouse([50, 24], [150, 24], [260, 24]);
  await app.type('new');
  assert.equal(await box(app), 'new');
  await app.press('Clear search');
  assert.equal(await box(app), '');
  assert.equal(await app.control('Clear search'), null);
  // No more than fits a search.
  await app.type('a'.repeat(150));
  assert.equal((await box(app)).length, 100);
});

test('a song that can’t play here is shown but can’t be picked', async () => {
  const app = await start();
  t.fake.state.albums[1].tracks[0].is_playable = false;
  await app.press('Search');
  await app.type('meadow');
  await app.waitFor('Meadow 2 by Band 2');
  assert.deepEqual(await songs(app), ['Meadow 2 by Band 2', 'Meadow 3 by Band 2']);
  await app.waitStatus('3 songs found');
});

test('selecting or copying a one-character search keeps its songs', async () => {
  const app = await open();
  await app.type('w');
  await app.key(VK.enter);
  await app.waitFor('Meadow 1 by Band 2');
  await app.type(CTRL.a);
  await pause(300);
  assert.equal((await songs(app)).length, 3);
  await app.type(CTRL.backspace);
  await until(async () => !(await songs(app)).length, 'the songs to go with the text');
});

test('signed out there is no search', async () => {
  const app = await t.start();
  await app.waitFor(/Connect|Sign in/);
  assert.equal(await app.control('Search'), null);
  await app.type('meadow');
  assert.equal(await app.control(ID.searchBox), null);
});
