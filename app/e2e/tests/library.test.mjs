// e2e: the real Aux debug build, signed in, loading its library from a local fake of Spotify's
// Web API, including paging, playlists it can't read, and failures Spotify really returns.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { ID, until } from '../lib/app.mjs';
import { library } from '../lib/fake-spotify.mjs';
import { suite } from '../lib/suite.mjs';

const t = suite();
const pages = path => t.fake.find('GET', path).map(r => Number(r.query.offset || 0));
const tokenGrants = () => t.fake.find('POST', '/api/token').length;

test('every playlist is listed when the library spans several pages', async () => {
  t.fake.state.lib = library({ playlists: 120 });
  const app = await t.start({ signedIn: true });
  await app.waitFor('Playlist 1, 5 songs');
  assert.deepEqual(pages('/v1/me/playlists'), [0, 50, 100]);
  await app.wheel(-200);
  await app.waitFor('Playlist 120, 5 songs');
});

test('every song is listed when a playlist spans several pages', async () => {
  t.fake.state.lib = library({ playlists: 1, songs: () => 230 });
  const app = await t.start({ signedIn: true });
  await app.press('Playlist 1, 230 songs');
  await app.waitFor('Song 1.1 by Artist 1');
  assert.deepEqual(pages('/v1/playlists/pl0000/items'), [0, 100, 200]);
  await app.wheel(-250);
  await app.waitFor('Song 1.230 by Artist 230');
});

test('a playlist the user doesn’t own lists no songs but still plays', async () => {
  const app = await t.start({ signedIn: true });
  await until(() => t.fake.device, 'the player to register');
  await app.press('Playlist 2, 5 songs');
  await until(() => t.fake.find('GET', '/v1/playlists/pl0001/items').length, 'the songs to be asked for');
  assert.equal((await app.waitFor('Play playlist')).id, ID.playAll, 'named apart from the player\u2019s Play');
  assert.equal((await app.tree()).controls.some(c => c.id >= 200_000), false, 'no song rows');
  await app.press(ID.playAll);
  await until(() => t.fake.playback?.list === 'pl0001', 'the playlist to play');
});

test('a library that failed to load says so, and loads when the flyout is opened again', async () => {
  t.fake.fail('GET', '/v1/me/playlists', 500, { times: 2 });
  const app = await t.start({ signedIn: true });
  await until(() => t.fake.find('GET', '/v1/me/playlists').length === 1, 'the first, failing load');
  await new Promise(r => setTimeout(r, 1000));
  assert.equal(t.fake.find('GET', '/v1/me/playlists').length, 1, 'no retry loop while the flyout is closed');
  // Opening asks again; that fails too, and a screen reader hears why the list is empty.
  await app.waitStatus('Could not load your playlists.');
  assert.equal(t.fake.find('GET', '/v1/me/playlists').length, 2, 'opening the flyout asked again');
  await app.hide();
  await app.waitFor('Playlist 1, 5 songs');
  assert.equal((await app.tree()).status, null, 'the note goes once the list is there');
});

test('an expired access token is refreshed and the request retried', async () => {
  const app = await t.start({ signedIn: true });
  await app.waitFor('Playlist 1, 5 songs');
  const before = tokenGrants();
  t.fake.fail('GET', '/v1/playlists/pl0000/items', 401);
  await app.press('Playlist 1, 5 songs');
  await app.waitFor('Song 1.1 by Artist 1');
  assert.equal(tokenGrants(), before + 1, 'one refresh');
});

test('rate limiting waits for Retry-After and then loads', async () => {
  t.fake.fail('GET', '/v1/me/playlists', 429, { headers: { 'Retry-After': '2' } });
  const app = await t.start({ signedIn: true });
  await app.waitFor('Playlist 1, 5 songs');
  const [first, second, more] = t.fake.find('GET', '/v1/me/playlists');
  assert.ok(second && !more, 'asked exactly twice');
  assert.ok(second.at - first.at >= 1900, `waited ${second.at - first.at} ms of the 2 s asked`);
});

test('an account without Premium is told Premium is needed', async () => {
  t.fake.state.user.product = 'free';
  const app = await t.start({ signedIn: true });
  await app.waitStatus('Spotify Premium is needed to play here.');
  await app.waitFor('Try again');
});
