// e2e: the real Aux debug build searching for songs: in the user's own playlists, in the one open and
// in the fake Spotify. Typing, the results, what a song found plays from, and what it says when there
// are none, a request fails or Spotify has been asked too often.
// Not covered: the clipboard, which the test desktop shares with the user's, and input methods.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { CTRL, ID, ROLE, STATE_FOCUSED, VK, regValue, until } from '../lib/app.mjs';
import { albums, library, likedSongs } from '../lib/fake-spotify.mjs';
import { suite } from '../lib/suite.mjs';

const t = suite();
const SEARCH = '/v1/search';
const asked = () => t.fake.find('GET', SEARCH).map(r => r.query.q);
const lastPlay = () => JSON.parse(t.fake.find('PUT', '/v1/me/player/play').at(-1).body);
const box = async app => (await app.waitFor(ID.searchBox)).value ?? ''; // Windows gives an empty text as none
const songs = async app => (await app.names()).filter(n => / by /.test(n));
/// The name of the control the keyboard is on.
const focused = async app => (await app.tree()).controls.find(c => c.state & STATE_FOCUSED)?.name;
const pause = ms => new Promise(r => setTimeout(r, ms));
/// Longer than typing has to pause before Aux searches.
const SETTLED = 900;

async function start({ first = 'Playlist 1, 5 songs', ...opts } = {}) {
  t.fake.state.albums = albums(['Harbour', 'Meadow', 'Harbour Lights']);
  const app = await t.start({ signedIn: true, ...opts });
  await app.waitFor(first);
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
  await app.waitStatus(/^Songs in your playlists/);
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

// ---- The user's own playlists -------------------------------------------------------------------

/// Which playlists' songs were asked for, in order.
const read = () => t.fake.requests.filter(r => r.method === 'GET' && /^\/v1\/playlists\/[^/]+\/items$/.test(r.path)).map(r => r.path.split('/')[3]);
const own = async app => (await app.names()).filter(n => /, in /.test(n));
/// Five playlists of five songs, the user's own being 1, 3 and 5, and some names worth looking for.
function names() {
  const lib = t.fake.state.lib = library({ playlists: 5 });
  lib.tracks.pl0000[3].name = 'Déjà Vu';
  lib.tracks.pl0002[1].name = 'Vu at Night';
  lib.tracks.pl0004[4].name = 'Meadow Vu';
  lib.tracks.pl0001[0].name = 'Not Yours Vu';
  return lib;
}

test('songs in the user’s own playlists come first, and the playlist goes on from there', async () => {
  names();
  t.fake.state.liked = likedSongs(3);
  t.fake.state.liked[1].name = 'Vu, Liked';
  const app = await open();
  await app.type('vu');
  // Best first: names that start with it, in the playlists' order.
  await until(async () => (await own(app)).length === 3, 'three of the four songs');
  assert.deepEqual(await own(app), ['Vu, Liked by Singer 2, in Liked Songs', 'Vu at Night by Artist 2, in Playlist 3', 'Déjà Vu by Artist 4, in Playlist 1']);
  await app.waitStatus(/^4 in your playlists\. /);
  assert.deepEqual(read(), ['pl0000', 'pl0002', 'pl0004'], 'only the playlists Spotify lists songs for, once each');

  await app.press('Vu at Night by Artist 2, in Playlist 3');
  await app.waitFor('Vu at Night by Artist 2, in Playlist 3, playing');
  await until(() => t.fake.playback?.list === 'pl0002' && t.fake.playback.index === 1, 'the song to play from its playlist');
  assert.deepEqual([lastPlay().context_uri, lastPlay().offset.position], ['spotify:playlist:pl0002', 1]);
  assert.equal(await box(app), 'vu', 'the search stays open');
  await app.press(ID.next);
  await until(() => t.fake.playback.index === 2, 'the playlist to go on');
  await until(() => regValue('LastPlaylist') === 'spotify:playlist:pl0002', 'the playlist to be remembered');

  // The rest show when asked for.
  await app.press('Show all 4 in your playlists');
  await app.waitFor('Meadow Vu by Artist 5, in Playlist 5');
  assert.equal(await app.control(ID.allOwn), null);
  // A liked song plays by itself, wherever it has moved to.
  await app.press('Vu, Liked by Singer 2, in Liked Songs');
  await until(() => t.fake.playback.list === 'liked' && t.fake.playback.index === 1, 'the liked song to play');
});

test('the playlists are read once, and none while the search is shut', async () => {
  names();
  const app = await start();
  await pause(300);
  assert.deepEqual(read(), []);
  await app.press('Search');
  await until(() => read().length === 3, 'the playlists to be read');
  await app.type('meadow vu');
  await app.waitFor('Meadow Vu by Artist 5, in Playlist 5');
  await app.hide();
  await app.press('Search');
  await app.type('meadow vu');
  await app.waitFor('Meadow Vu by Artist 5, in Playlist 5');
  assert.equal(read().length, 3);
  assert.ok(!app.log.some(l => /meadow/i.test(l)), 'what was typed is not logged');
});

test('songs show as their playlist arrives, and one that fails is tried again next time', async () => {
  names();
  const app = await start();
  const release = t.fake.hold('GET', '/v1/playlists/pl0002/items');
  t.fake.fail('GET', '/v1/playlists/pl0004/items', 500);
  await app.press('Search');
  await app.type('vu');
  await app.waitFor('Déjà Vu by Artist 4, in Playlist 1');
  assert.deepEqual(read(), ['pl0000', 'pl0002'], 'one at a time');
  await app.key(VK.down);
  assert.equal(await focused(app), 'Déjà Vu by Artist 4, in Playlist 1');
  release();
  await app.waitFor('Vu at Night by Artist 2, in Playlist 3');
  assert.equal(await focused(app), 'Déjà Vu by Artist 4, in Playlist 1', 'the focus stays on its song');
  await until(() => read().length === 3, 'the last playlist to be asked for');
  await app.press(ID.back);
  await app.press('Search');
  await app.type('meadow vu');
  await app.waitFor('Meadow Vu by Artist 5, in Playlist 5');
});

test('Spotify failing leaves the user’s own songs', async () => {
  names();
  const app = await open();
  t.fake.fail('GET', SEARCH, 500);
  await app.type('vu');
  await app.waitStatus(/^3 in your playlists\. Couldn’t search/);
  assert.equal((await own(app)).length, 3);
});

test('Spotify’s answer leaves the user’s own songs where they are', async () => {
  const lib = t.fake.state.lib = library({ songs: i => i ? 5 : 60 });
  lib.tracks.pl0000.forEach((tr, j) => { tr.name = `Harbour ${j + 1}`; });
  const app = await start({ first: 'Playlist 1, 60 songs' });
  const release = t.fake.hold('GET', SEARCH);
  await app.press('Search');
  await app.type('harbour');
  await app.press('Show all 60 in your playlists');
  await until(() => asked().length === 1, 'Spotify to be asked');
  await app.mouse([290, 162]);
  const before = await own(app);
  assert.ok(!before.includes('Harbour 1 by Artist 1, in Playlist 1'), 'scrolled down');
  release();
  await app.waitStatus(/^60 in your playlists\. \d+ songs found/);
  assert.deepEqual(await own(app), before);
});

test('a playlist refused for asking too often stops the reading', async () => {
  names();
  const app = await start();
  t.fake.fail('GET', '/v1/playlists/pl0000/items', 429, { body: { error: { status: 429, message: 'QUOTA_EXCEEDED' } } });
  await app.press('Search');
  await until(() => read().length === 1, 'the first playlist to be asked for');
  await pause(500);
  await app.press(ID.back);
  await app.press('Search');
  await pause(500);
  assert.deepEqual(read(), ['pl0000'], 'nothing more is asked');
});

// ---- The playlist open --------------------------------------------------------------------------

test('a playlist is searched for its songs, and goes on from the one picked', async () => {
  const lib = t.fake.state.lib = library({ songs: i => i ? 5 : 240 });
  lib.tracks.pl0000[199].name = 'Beyoncé’s Tide';
  const app = await start({ first: 'Playlist 1, 240 songs' });
  await app.press('Playlist 1, 240 songs');
  await app.press('Search this playlist');
  assert.equal(await box(app), '');
  assert.ok((await songs(app)).includes('Song 1.1 by Artist 1'), 'all of it until something is typed');
  const before = t.fake.requests.length;
  await app.type("tide beyonce's");
  await app.waitStatus('1 song found');
  assert.deepEqual(await songs(app), ['Beyoncé’s Tide by Artist 200'], 'words in any order, without accents');
  await app.press('Beyoncé’s Tide by Artist 200');
  await until(() => t.fake.playback?.list === 'pl0000' && t.fake.playback.index === 199, 'it to play from its place');
  assert.deepEqual([lastPlay().context_uri, lastPlay().offset.position], ['spotify:playlist:pl0000', 199]);
  await app.press(ID.next);
  await until(() => t.fake.playback.index === 200, 'the playlist to go on');
  assert.ok(!t.fake.requests.slice(before).some(r => r.path === SEARCH), 'Spotify isn’t asked');

  await app.focus(ID.searchBox);
  await app.type(CTRL.a + 'artist 17');
  await app.waitStatus('13 songs found'); // 17, 117, 217 and 170 to 179
  await app.type(CTRL.a + 'zzz');
  await app.waitStatus('No songs found.');
  // Escape empties the box, then shows the whole playlist, then goes back.
  await app.key(VK.escape);
  assert.equal(await box(app), '');
  await app.key(VK.escape);
  assert.equal(await app.control(ID.searchBox), null);
  assert.equal((await app.tree()).name, 'Aux playlist');
  await app.key(VK.escape);
  assert.equal((await app.tree()).name, 'Aux');
  await app.press('Search');
  assert.equal(await box(app), '', 'nothing typed is left');
});

test('typing in a playlist searches it, and the keyboard picks', async () => {
  const app = await start();
  await app.press('Playlist 1, 5 songs');
  await app.waitFor('Song 1.1 by Artist 1');
  await app.type('artist 4');
  assert.equal(await box(app), 'artist 4');
  await app.waitStatus('1 song found');
  await app.key(VK.enter);
  assert.equal(t.fake.find('PUT', '/v1/me/player/play').length, 0, 'Enter in the box plays nothing');
  await app.key(VK.down);
  await app.key(VK.enter);
  await until(() => t.fake.playback?.index === 3, 'the fourth song to play');
  await app.key(VK.up);
  await app.type('4');
  assert.equal(await box(app), 'artist 44');
  await app.press(ID.back);
  assert.equal((await songs(app)).length, 5, 'Back shows the playlist again');
});

test('a playlist Spotify won’t list has nothing to search', async () => {
  const app = await start();
  await app.press('Playlist 2, 5 songs');
  await app.waitStatus(/^Spotify only lists/);
  assert.equal(await app.control(ID.search), null);
  await app.type('song');
  assert.equal(await app.control(ID.searchBox), null);
});

test('Liked Songs still loading says it is searching', async () => {
  t.fake.state.liked = likedSongs(120);
  const app = await start();
  const rest = t.fake.hold('GET', '/v1/me/tracks', { offset: 50 });
  await app.press('Liked Songs, 120 songs');
  await app.waitFor('Liked 1 by Singer 1');
  await app.type('liked 117');
  await app.waitStatus('Searching');
  rest();
  await app.waitFor('Liked 117 by Singer 117');
  await app.waitStatus('1 song found');
});

test('a list still gliding from the wheel starts its results at the top', async () => {
  t.fake.state.lib = library({ songs: i => i ? 5 : 240 });
  const app = await start({ first: 'Playlist 1, 240 songs' });
  await app.press('Playlist 1, 240 songs');
  await app.waitFor('Song 1.1 by Artist 1');
  await Promise.all([app.wheel(-30), app.type('song')]);
  await app.waitStatus('240 songs found');
  await pause(500);
  assert.ok((await songs(app)).includes('Song 1.1 by Artist 1'));
});

// ---- The scroll bar -----------------------------------------------------------------------------

test('the scroll bar drags and jumps, and lets go', async () => {
  t.fake.state.lib = library({ songs: i => i ? 5 : 240 });
  const app = await start({ first: 'Playlist 1, 240 songs' });
  await app.press('Playlist 1, 240 songs');
  await app.waitFor('Song 1.1 by Artist 1');
  // Held at the top and dragged past the end of the list.
  await app.mouse([290, 60], [290, 150], [290, 400]);
  await app.waitFor('Song 1.240 by Artist 240');
  assert.equal(t.fake.find('PUT', '/v1/me/player/play').length, 0, 'the song under it isn’t played');
  // Let go: moving does nothing more, and the rows answer again.
  await app.mouse([290, 60]);
  await app.waitFor('Song 1.1 by Artist 1');
  // Pressed halfway down, it goes there.
  await app.mouse([290, 162]);
  const at = Number(/^Song 1\.(\d+)/.exec((await songs(app))[0])[1]);
  assert.ok(at > 100 && at < 135, `halfway, at song ${at}`);
});
