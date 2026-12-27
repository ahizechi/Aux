// e2e: the real Aux debug build, signed in, playing through a local fake of Spotify's Web API
// and Web Playback SDK (Spotify Connect state kept by the fake; no audio).
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { existsSync, readFileSync, rmSync } from 'node:fs';
import { ID, PLAYBACK_LOG, ROLE, STATE_CHECKED, VK, regValue, until } from '../lib/app.mjs';
import { library } from '../lib/fake-spotify.mjs';
import { suite } from '../lib/suite.mjs';

const t = suite();
const play = () => t.fake.playback;
const lastPlay = () => {
  const r = t.fake.find('PUT', '/v1/me/player/play').at(-1);
  return r && { device: r.query.device_id, ...JSON.parse(r.body) };
};
const waitPlayback = (check, what) => until(() => { const p = play(); return p && check(p) && p; }, what);

async function signedInWithDevice(settings = {}) {
  const app = await t.start({ signedIn: true, settings });
  await app.waitFor('Playlist 1, 5 songs');
  await until(() => t.fake.device, 'the player to register its device with Spotify');
  return app;
}

test('Play on a playlist starts it from the first song on Aux’s own device, and the flyout follows', async () => {
  const app = await signedInWithDevice();
  await app.press('Playlist 1, 5 songs');
  await app.waitFor('Song 1.5 by Artist 5');
  await app.press(ID.playAll);
  await waitPlayback(p => !p.paused, 'playback to start');
  assert.deepEqual(lastPlay(), { device: t.fake.device.id, context_uri: 'spotify:playlist:pl0000', offset: { position: 0 } });
  await app.waitFor('Song 1.1 by Artist 1, playing');
  await app.waitName(ID.toggle, 'Pause');
  await app.press(ID.back);
  await app.waitFor('Playlist 1, 5 songs, playing');
  // The taskbar widget's play-again button remembers it.
  await until(() => regValue('LastPlaylist') === 'spotify:playlist:pl0000', 'LastPlaylist to be saved');
  assert.equal(regValue('LastTrack'), 'spotify:track:t0x0');
});

test('picking a song plays the playlist from that song', async () => {
  const app = await signedInWithDevice();
  await app.press('Playlist 1, 5 songs');
  await app.press('Song 1.3 by Artist 3');
  await waitPlayback(p => p.index === 2, 'the third song to play');
  assert.deepEqual(lastPlay(), { device: t.fake.device.id, context_uri: 'spotify:playlist:pl0000', offset: { position: 2 } });
  await app.waitFor('Song 1.3 by Artist 3, playing');
});

test('Shuffle play starts on a random song each time, with shuffle on', async () => {
  t.fake.state.lib = library({ playlists: 1, songs: () => 200 });
  const app = await t.start({ signedIn: true });
  await app.press('Playlist 1, 200 songs');
  await app.waitFor('Song 1.1 by Artist 1');
  await until(() => t.fake.device, 'the player to register its device with Spotify');
  const starts = [];
  for (let i = 0; i < 4; i++) {
    const before = t.fake.find('PUT', '/v1/me/player/play').length;
    await app.press('Shuffle play');
    await until(() => t.fake.find('PUT', '/v1/me/player/play').length > before && play(), 'playback to start');
    starts.push(play().index);
    assert.equal(play().shuffle, true);
  }
  assert.ok(new Set(starts).size > 1, `started at songs ${starts}`);
  const shuffle = await until(async () => { const c = await app.control(ID.shuffle); return c && (c.state & STATE_CHECKED) && c; }, 'Shuffle to show as on');
  assert.equal(shuffle.role, ROLE.check);
});

test('Shuffle play turns shuffle on again when Spotify starts the playlist without it', async () => {
  const app = await signedInWithDevice();
  t.fake.state.losesShuffle = 1;
  await app.press('Playlist 1, 5 songs');
  await app.press('Shuffle play');
  await waitPlayback(p => p.shuffle, 'shuffle to be on');
  await until(async () => (await app.control(ID.shuffle)).state & STATE_CHECKED, 'Shuffle to show as on');
});

test('Shuffle play never starts on a song that can’t play', async () => {
  t.fake.state.lib = library({ playlists: 1, songs: () => 40 });
  t.fake.state.lib.tracks.pl0000.forEach((s, i) => { if (i !== 23) s.uri = ''; });
  const app = await t.start({ signedIn: true });
  await app.press('Playlist 1, 40 songs');
  await until(() => t.fake.device, 'the player to register its device with Spotify');
  await app.waitFor('Shuffle play');
  await until(() => t.fake.find('GET', '/v1/playlists/pl0000/items').length, 'the songs to load');
  await new Promise(r => setTimeout(r, 500));
  await app.press('Shuffle play');
  await waitPlayback(p => p.index === 23, 'the one song that can play');
});

test('Shuffle play moves off the first song of a playlist whose length Spotify doesn’t give', async () => {
  t.fake.state.lib.lists[1].total = null;
  const app = await signedInWithDevice();
  await app.press('Playlist 2');
  await app.press('Shuffle play');
  await waitPlayback(p => p.list === 'pl0001' && p.shuffle && p.index > 0, 'another song than the first');
});

test('pause, play, next, previous, shuffle and repeat reach Spotify and the flyout shows its state', async () => {
  const app = await signedInWithDevice();
  await app.press('Playlist 1, 5 songs');
  await app.press(ID.playAll);
  await waitPlayback(p => !p.paused, 'playback to start');

  await app.press(ID.toggle);
  await waitPlayback(p => p.paused, 'Spotify to pause');
  await app.waitFor('Play');
  await app.press(ID.playAll);
  await waitPlayback(p => !p.paused, 'Spotify to play again');
  await app.waitFor('Pause');

  await app.press(ID.next);
  await waitPlayback(p => p.index === 1, 'the next song');
  await app.waitFor('Song 1.2 by Artist 2, playing');
  await app.press(ID.prev);
  await waitPlayback(p => p.index === 0, 'the previous song');
  await app.waitFor('Song 1.1 by Artist 1, playing');

  await app.press(ID.shuffle);
  await waitPlayback(p => p.shuffle, 'Spotify to shuffle');
  await app.press(ID.shuffle);
  await waitPlayback(p => !p.shuffle, 'Spotify to stop shuffling');

  const values = [];
  for (const want of ['context', 'track', 'off']) {
    await app.press(ID.repeat);
    await waitPlayback(p => p.repeat === want, `repeat ${want}`);
    values.push((await app.control(ID.repeat)).value);
  }
  assert.deepEqual(values, ['Playlist', 'Song', 'Off']);
});

test('the position and volume sliders move with the keyboard and reach Spotify', async () => {
  const app = await signedInWithDevice({ Volume: 50 });
  // The slider is a loudness position: 50% is -30 dB, a gain of 0.0316.
  assert.ok(Math.abs(t.fake.device.volume - 0.0316) < 0.0005, `the player starts at 50% (gain ${t.fake.device.volume})`);
  await app.press('Playlist 1, 5 songs');
  await app.press(ID.playAll);
  await waitPlayback(p => !p.paused, 'playback to start');
  await app.press(ID.toggle);
  await waitPlayback(p => p.paused, 'Spotify to pause');

  const before = play().position;
  await app.key(VK.tab); // keyboard mode, as when a user tabs in
  await app.focus(ID.seek);
  await app.key(VK.right);
  await waitPlayback(p => p.index === 0 && p.paused && Math.abs(p.position - (before + 5000)) < 1500, 'a 5 s seek forward in the same, paused song');
  let seen;
  await until(async () => /^0:0[4-6] of 3:20$/.test(seen = (await app.control(ID.seek)).value), 'Position to read 0:05 of 3:20').catch(e => { throw new Error(e.message + ' (it reads ' + seen + ')'); });

  await app.press(ID.volumeMenu);
  const slider = await app.waitFor(ID.volume);
  assert.equal(slider.role, ROLE.slider);
  await app.key(VK.tab);
  await app.focus(slider.id);
  await app.key(VK.right);
  // 55% is -27 dB, a gain of 0.0447 (a linear slider would send 0.55).
  await until(() => Math.abs(t.fake.device.volume - 0.0447) < 0.0005, 'the player’s gain to be 0.0447 (55%)');
  assert.equal((await app.control(ID.volume)).value, '55%');
  await app.hide();
  await until(() => regValue('Volume') === 55, 'the volume to be saved');
});

test('a command Spotify refuses is shown and the flyout goes back to Spotify’s state', async () => {
  const app = await signedInWithDevice();
  await app.press('Playlist 1, 5 songs');
  await app.press(ID.playAll);
  await waitPlayback(p => !p.paused, 'playback to start');
  t.fake.fail('PUT', '/v1/me/player/shuffle', 500);
  await app.press(ID.shuffle);
  await app.waitStatus('Couldn’t change shuffle.');
  await until(async () => ((await app.control(ID.shuffle)).state & STATE_CHECKED) === 0, 'Shuffle to show as off again');
  assert.equal(play().shuffle, false);
});

test('shuffle pressed twice quickly ends as it began, even when the first change is slow to arrive', async () => {
  const app = await signedInWithDevice();
  await app.press('Playlist 1, 5 songs');
  await app.press(ID.playAll);
  await waitPlayback(p => !p.paused, 'playback to start');
  const arrive = t.fake.hold('PUT', '/v1/me/player/shuffle', { arrives: true });
  await app.press(ID.shuffle);
  await until(() => t.fake.find('PUT', '/v1/me/player/shuffle').length === 1, 'the first change to be sent');
  await app.press(ID.shuffle);
  await app.press(ID.toggle);
  await waitPlayback(p => p.paused, 'a later command to get through');
  arrive();
  // Repeat, pressed last, reaches Spotify after both.
  await app.press(ID.repeat);
  await waitPlayback(p => p.repeat === 'context', 'repeat to reach Spotify');
  assert.equal(play().shuffle, false);
  assert.equal((await app.control(ID.shuffle)).state & STATE_CHECKED, 0, 'Shuffle shows as off');
});

test('repeat pressed quickly ends on the last choice, and only that one follows a slow first change', async () => {
  const app = await signedInWithDevice();
  await app.press('Playlist 1, 5 songs');
  await app.press(ID.playAll);
  await waitPlayback(p => !p.paused, 'playback to start');
  const arrive = t.fake.hold('PUT', '/v1/me/player/repeat', { arrives: true });
  await app.press(ID.repeat);
  await until(() => t.fake.find('PUT', '/v1/me/player/repeat').length === 1, 'the first change to be sent');
  await app.press(ID.repeat);
  await app.press(ID.repeat);
  await app.press(ID.toggle);
  await waitPlayback(p => p.paused, 'a later command to get through');
  arrive();
  await app.press(ID.shuffle);
  await waitPlayback(p => p.shuffle, 'shuffle to reach Spotify');
  assert.equal(play().repeat, 'off');
  assert.equal((await app.control(ID.repeat)).value, 'Off');
  assert.deepEqual(t.fake.find('PUT', '/v1/me/player/repeat').map(r => r.query.state), ['context', 'off']);
});

// Spotify answers a shuffle or repeat change before its player has made it, and each change sets
// both, so one sent too soon after another can be undone by it.
test('shuffle pressed twice quickly ends as it began when the player is slow to make the first change', async () => {
  const app = await signedInWithDevice();
  await app.press('Playlist 1, 5 songs');
  await app.press(ID.playAll);
  await waitPlayback(p => !p.paused, 'playback to start');
  t.fake.lag(400, 20);
  await app.press(ID.shuffle);
  await app.press(ID.shuffle);
  await until(() => t.fake.find('PUT', '/v1/me/player/shuffle').length === 2, 'both changes to be sent');
  await new Promise(r => setTimeout(r, 700)); // both made
  assert.equal(play().shuffle, false);
  assert.equal((await app.control(ID.shuffle)).state & STATE_CHECKED, 0, 'Shuffle shows as off');
});

test('shuffle and repeat pressed together both stay, and neither flicks back on the way', async () => {
  const app = await signedInWithDevice();
  await app.press('Playlist 1, 5 songs');
  await app.press(ID.playAll);
  await waitPlayback(p => !p.paused, 'playback to start');
  t.fake.lag(400, 20, 300);
  await app.press(ID.shuffle);
  await app.press(ID.repeat);
  await app.press(ID.repeat);
  const seen = new Set();
  for (const end = Date.now() + 1500; Date.now() < end;) {
    const shuffle = (await app.control(ID.shuffle)).state & STATE_CHECKED;
    seen.add(`${shuffle ? 'on' : 'off'}, ${(await app.control(ID.repeat)).value}`);
  }
  assert.deepEqual({ shuffle: play().shuffle, repeat: play().repeat }, { shuffle: true, repeat: 'track' });
  assert.deepEqual([...seen], ['on, Song']);
});

test('play-again keeps to the playlist’s own songs when Spotify has gone on to others', async () => {
  t.fake.state.after = [{ name: 'Extra', uri: 'spotify:track:extra1', duration_ms: 180_000, artists: [{ name: 'Someone New' }], album: { name: 'Elsewhere', images: [] } }];
  const app = await signedInWithDevice();
  await app.press('Playlist 1, 5 songs');
  await app.press('Song 1.5 by Artist 5');
  await until(() => regValue('LastTrack') === 'spotify:track:t0x4', 'the last song to be remembered');
  await app.press(ID.next);
  await app.waitFor(ID.addSong);
  await new Promise(r => setTimeout(r, 300));
  assert.equal(regValue('LastTrack'), 'spotify:track:t0x4', 'a song that isn’t in the playlist isn’t remembered');
});

test('play-again starts the playlist from its first song when Spotify refuses the remembered one', async () => {
  const app = await signedInWithDevice({ LastPlaylist: 'spotify:playlist:pl0000', LastName: 'Playlist 1', LastTrack: 'spotify:track:gone' });
  await app.waitStatus(null);
  t.fake.fail('PUT', '/v1/me/player/play', 400);
  await app.mediaKey(VK.playPause);
  await waitPlayback(p => p.list === 'pl0000' && p.index === 0 && !p.paused, 'the playlist to play');
  assert.equal((await app.tree()).status, null, 'nothing is reported');
});

test('play-again keeps its song when Spotify itself is failing', async () => {
  const app = await signedInWithDevice({ LastPlaylist: 'spotify:playlist:pl0000', LastName: 'Playlist 1', LastTrack: 'spotify:track:t0x3' });
  await app.waitStatus(null);
  t.fake.fail('PUT', '/v1/me/player/play', 503);
  await app.mediaKey(VK.playPause);
  await app.waitStatus('Couldn’t start playback (HTTP 503).');
  assert.equal(t.fake.find('PUT', '/v1/me/player/play').length, 1, 'it isn’t started from the first song instead');
  await app.mediaKey(VK.playPause);
  await waitPlayback(p => p.list === 'pl0000' && p.index === 3 && !p.paused, 'the song to play');
});

test('the player signs in again when Spotify turns its sign-in down, even if renewing it fails at first', async () => {
  t.fake.fail('POST', '/e2e/register', 200, { body: { error: 'authentication' } });
  const app = await t.start({ signedIn: true });
  await app.waitFor('Playlist 1, 5 songs');
  await until(() => t.fake.find('POST', '/e2e/register').length, 'the refused attempt');
  t.fake.fail('POST', '/api/token', 503);
  await app.waitStatus('Connecting');
  await until(() => t.fake.device, 'the player to register its device with Spotify', { timeout: 20_000 });
  await app.waitStatus(null);
  await app.press('Playlist 1, 5 songs');
  await app.press(ID.playAll);
  await waitPlayback(p => !p.paused, 'playback to start');
});

test('a player Spotify keeps turning down says so and can be tried again', async () => {
  t.fake.fail('POST', '/e2e/register', 200, { body: { error: 'authentication' }, times: 4 });
  const app = await t.start({ signedIn: true });
  await app.waitStatus('Spotify won’t let the player sign in.', { timeout: 30_000 });
  await app.press('Try again');
  await until(() => t.fake.device, 'the player to register its device with Spotify', { timeout: 20_000 });
  await app.waitStatus(null);
});

test('a cover message whose size and picture don’t match is refused, and Aux carries on', async () => {
  // Spotify's script runs in the player page, so what the page sends can't be trusted. A picture this
  // wide has more bytes than a 32-bit number counts, which once passed for none.
  const app = await t.start({ signedIn: true });
  await until(() => t.fake.device, 'the player to register');
  await app.waitFor('Playlist 1, 5 songs');
  const key = 'https://i.scdn.co/image/c0';
  await until(() => t.fake.find('GET', new URL(key).pathname).length, 'the cover to be asked for');
  for (const [size, px] of [[32768, ''], [65536, ''], [32769, Buffer.alloc(262148).toString('base64')]]) t.fake.sendAsPage({ t: 'image', key, size, px });
  await app.press('Playlist 1, 5 songs');
  await app.press('Song 1.1 by Artist 1');
  await app.waitFor('Song 1.1 by Artist 1, playing');
});

const pause = ms => new Promise(r => setTimeout(r, ms));
const ops = op => t.fake.find('POST', '/e2e/op').filter(r => JSON.parse(r.body).op === op).length;
const starts = () => t.fake.find('PUT', '/v1/me/player/play').length;
async function playing(settings) {
  const app = await signedInWithDevice(settings);
  await app.press('Playlist 1, 5 songs');
  await app.press(ID.playAll);
  await app.waitFor('Song 1.1 by Artist 1, playing');
  return app;
}

test('a key held down skips one song, and pauses once', async () => {
  const app = await playing();
  await app.press(ID.shuffle); // nothing to merge the skips into
  await waitPlayback(p => p.shuffle, 'shuffle to be on');
  await app.combo(0, VK.right, 'hold');
  for (let i = 0; i < 10; i++) await app.combo(0, VK.right, 'repeat');
  await waitPlayback(p => p.index === 1, 'the next song');
  await app.combo(0, VK.space, 'hold');
  for (let i = 0; i < 10; i++) await app.combo(0, VK.space, 'repeat');
  await waitPlayback(p => p.paused, 'it to pause');
  await pause(500);
  assert.deepEqual([ops('next'), ops('toggle')], [1, 1]);
});

test('pausing straight after quick presses of Next stays paused, on the song Spotify is on', async () => {
  const app = await playing();
  for (let i = 0; i < 3; i++) await app.mediaKey(VK.next);
  await app.mediaKey(VK.playPause);
  await waitPlayback(p => p.paused, 'it to pause');
  await pause(800); // the jump the presses would have made is after 300 ms
  assert.deepEqual([starts(), play().paused, play().index], [1, true, 1]);
  await app.waitFor('Song 1.2 by Artist 2, playing');
});

test('a song picked straight after quick presses of Next is the one that plays', async () => {
  const app = await playing();
  const first = await app.waitFor('Song 1.1 by Artist 1, playing');
  for (let i = 0; i < 3; i++) await app.mediaKey(VK.next);
  await app.driver.cmd('press ' + first.id);
  await until(() => starts() === 2, 'the song to be asked for');
  await pause(800);
  assert.deepEqual([starts(), play().index], [2, 0]);
  await app.waitFor('Song 1.1 by Artist 1, playing');
});

test('quick presses of Next go on from the right copy of a song that is in the playlist twice', async () => {
  const songs = t.fake.state.lib.tracks.pl0000;
  songs[3] = { ...songs[1] }; // 1 2 3 2 5
  const app = await signedInWithDevice();
  await app.press('Playlist 1, 5 songs');
  await app.press('Song 1.3 by Artist 3');
  await waitPlayback(p => p.index === 2, 'the third song to play');
  await app.waitFor('Song 1.3 by Artist 3, playing');
  for (let i = 0; i < 2; i++) await app.mediaKey(VK.next);
  await waitPlayback(p => p.index === 4, 'the fifth song');
  await pause(800);
  assert.equal(play().index, 4);
  await app.waitFor('Song 1.5 by Artist 5, playing');
});

test('quick presses of Next that end on the second copy of a song play that one', async () => {
  const songs = t.fake.state.lib.tracks.pl0000;
  songs[4] = { ...songs[0] }; // 1 2 3 4 1
  const app = await signedInWithDevice();
  await app.press('Playlist 1, 5 songs');
  await app.press('Song 1.2 by Artist 2');
  await app.waitFor('Song 1.2 by Artist 2, playing');
  for (let i = 0; i < 3; i++) await app.mediaKey(VK.next);
  await waitPlayback(p => p.index === 4, 'the last song');
  await pause(800);
  assert.equal(play().index, 4);
});

test('quick presses of Next pass over a song that can’t play', async () => {
  t.fake.state.lib.tracks.pl0000[2].uri = '';
  const app = await playing();
  for (let i = 0; i < 2; i++) await app.mediaKey(VK.next);
  await waitPlayback(p => p.index === 3, 'the fourth song');
  await pause(800);
  assert.equal(play().index, 3);
  await app.waitFor('Song 1.4 by Artist 4, playing');
});

test('a song Spotify made wait doesn’t start over one picked since', async () => {
  const app = await playing();
  t.fake.fail('PUT', '/v1/me/player/play', 429, { headers: { 'Retry-After': '2', 'Access-Control-Expose-Headers': 'Retry-After' } });
  await app.press('Song 1.4 by Artist 4');
  await until(() => starts() === 2, 'the first pick to be sent');
  await app.press('Song 1.2 by Artist 2');
  await waitPlayback(p => p.index === 1, 'the second pick to play');
  await pause(2800);
  assert.deepEqual([starts(), play().index], [3, 1]);
  assert.equal((await app.tree()).status, null, 'nothing is reported');
});

test('a song Spotify made wait still plays when nothing else was asked for', async () => {
  const app = await playing();
  t.fake.fail('PUT', '/v1/me/player/play', 429, { headers: { 'Retry-After': '1', 'Access-Control-Expose-Headers': 'Retry-After' } });
  await app.press('Song 1.4 by Artist 4');
  await waitPlayback(p => p.index === 3, 'the song to play');
});

test('Next while Shuffle play is finding a first song skips once', async () => {
  t.fake.state.lib.lists[1].total = null;
  const app = await signedInWithDevice();
  t.fake.state.losesShuffle = 1;
  await app.press('Playlist 2');
  await app.waitFor('Shuffle play');
  t.fake.lag(1000);
  await app.press('Shuffle play');
  await waitPlayback(p => p.list === 'pl0001', 'the playlist to start');
  await until(() => t.fake.find('PUT', '/v1/me/player/shuffle').length === 2, 'shuffle to be set again');
  await app.mediaKey(VK.next);
  await waitPlayback(p => p.shuffle, 'shuffle to be on');
  await pause(500);
  assert.equal(ops('next'), 1);
});

test('a song Spotify can’t play is explained and noted on this PC until sign-out', async () => {
  rmSync(PLAYBACK_LOG, { force: true });
  const app = await playing();
  t.fake.failSong();
  await app.waitStatus('Spotify couldn’t play a song, so it skipped it.');
  await app.waitFor('Song 1.2 by Artist 2, playing');
  const line = await until(() => existsSync(PLAYBACK_LOG) && readFileSync(PLAYBACK_LOG, 'utf8'), 'the note');
  assert.match(line, /^\d+ aux [\d.]+ Playback error: spotify:track:t0x0, then spotify:track:t0x1; .*HTTP 403 from spclient\.wg\.spotify\.com\/widevine-license\/v1 \d+ s before\r?\n$/);
  assert.ok(!line.includes('secret'), 'only the start of an address is kept');
  t.fake.failSong({ skips: false });
  await app.waitStatus('Spotify couldn’t play that song.');
  await app.press(ID.back);
  await app.press(ID.settings);
  await app.press(ID.signOut);
  await until(() => !existsSync(PLAYBACK_LOG), 'the notes to be gone');
});
