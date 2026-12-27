// e2e: pinning playlists and putting them in an order of the user's own, by the mouse, the keyboard
// and a screen reader, and what is kept of it.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { ID, STATE_CHECKED, VK, regValue, until } from '../lib/app.mjs';
import { library, likedSongs } from '../lib/fake-spotify.mjs';
import { suite } from '../lib/suite.mjs';

const t = suite();
const PLAYLIST = 100_000;
/// The middle of the `i`th row, in layout units.
const row = i => [120, 55 + i * 40 + 20];
/// The playlists in view, by number, top to bottom ("liked" for Liked Songs).
const order = async app => (await app.tree()).controls.filter(c => c.id >= PLAYLIST && c.id < 2 * PLAYLIST)
  .map(c => /^Liked/.test(c.name) ? 'liked' : Number(/^Playlist (\d+)/.exec(c.name)[1]));
const waitOrder = async (app, want) => {
  let seen;
  try { await until(async () => String(seen = await order(app)) === String(want), `the order ${want}`, { timeout: 5000 }); }
  catch { assert.deepEqual(seen, want); }
};
const start = async (n = 5, liked = 0) => {
  t.fake.state.lib = library({ playlists: n });
  t.fake.state.liked = likedSongs(liked);
  const app = await t.start({ signedIn: true });
  await app.waitFor('Playlist 1, 5 songs');
  return app;
};

test('pinned playlists come first, after Liked Songs, and stay pinned after a restart', async () => {
  let app = await start(4, 2);
  await waitOrder(app, ['liked', 1, 2, 3, 4]);
  assert.equal(await app.control('Pin Liked Songs'), null, 'Liked Songs is always first');
  assert.equal((await app.waitFor('Pin Playlist 3')).state & STATE_CHECKED, 0);
  await app.press('Pin Playlist 3');
  await waitOrder(app, ['liked', 3, 1, 2, 4]);
  assert.ok((await app.control('Pin Playlist 3')).state & STATE_CHECKED, 'ticked for a screen reader');
  await app.press('Pin Playlist 2');
  await waitOrder(app, ['liked', 3, 2, 1, 4]);
  app = await t.restart({ signedIn: true });
  await app.waitFor('Playlist 1, 5 songs');
  await waitOrder(app, ['liked', 3, 2, 1, 4]);
  await app.press('Pin Playlist 3');
  await waitOrder(app, ['liked', 2, 1, 3, 4]);
});

test('the pin beside a playlist pins it without opening it', async () => {
  const app = await start();
  await app.mouse([276, row(2)[1]]);
  await waitOrder(app, [3, 1, 2, 4, 5]);
  await app.press('Playlist 3, 5 songs');
  await app.waitFor('Song 3.1 by Artist 1');
});

test('a playlist is dragged to a new place, kept after a restart', async () => {
  let app = await start();
  await app.mouse(row(0), row(1), row(2));
  await waitOrder(app, [2, 3, 1, 4, 5]);
  await app.mouse(row(4), row(0));
  await waitOrder(app, [5, 2, 3, 1, 4]);
  assert.equal(await app.control(ID.back), null, 'letting go opened nothing');
  app = await t.restart({ signedIn: true });
  await app.waitFor('Playlist 1, 5 songs');
  await waitOrder(app, [5, 2, 3, 1, 4]);
});

test('a small slip of the mouse still opens the playlist', async () => {
  const app = await start();
  const [x, y] = row(1);
  await app.mouse([x, y], [x + 2, y + 3]);
  await app.waitFor(ID.playAll);
  assert.equal(regValue('PlaylistOrder'), null);
});

test('pinned playlists are arranged among themselves, and Liked Songs stays first', async () => {
  const app = await start(4, 2);
  await app.press('Pin Playlist 3');
  await app.press('Pin Playlist 4');
  await waitOrder(app, ['liked', 3, 4, 1, 2]);
  await app.mouse(row(1), row(4));
  await waitOrder(app, ['liked', 4, 3, 1, 2]);
  await app.mouse(row(4), row(0));
  await waitOrder(app, ['liked', 4, 3, 2, 1]);
  await app.mouse(row(0), row(3));
  await waitOrder(app, ['liked', 4, 3, 2, 1]);
  // Unpinned, they go back among the others where they were.
  await app.press('Pin Playlist 4');
  await app.press('Pin Playlist 3');
  await waitOrder(app, ['liked', 2, 1, 3, 4]);
});

test('Alt with the arrow keys moves the playlist the focus is on, and Tab reaches its pin', async () => {
  const app = await start();
  await app.focus(PLAYLIST + 1);
  await app.altKey(VK.down);
  await waitOrder(app, [1, 3, 2, 4, 5]);
  await app.altKey(VK.up);
  await app.altKey(VK.up);
  await app.altKey(VK.up); // already first
  await waitOrder(app, [2, 1, 3, 4, 5]);
  await app.key(VK.down);
  await app.key(VK.tab);
  await app.key(VK.enter);
  await waitOrder(app, [1, 2, 3, 4, 5]);
  assert.ok((await app.control('Pin Playlist 1')).state & STATE_CHECKED);
});

test('Settings sorts by recent, Spotify’s order, or by the user’s own', async () => {
  const app = await start();
  await app.press(ID.settings);
  assert.ok((await app.waitFor(ID.sortRecent)).state & STATE_CHECKED, 'recent until something is moved');
  await app.press(ID.sortCustom);
  await app.press(ID.back);
  await waitOrder(app, [1, 2, 3, 4, 5]); // the same until something is moved
  await app.mouse(row(0), row(2));
  await waitOrder(app, [2, 3, 1, 4, 5]);
  for (const [sort, want] of [[ID.sortRecent, [1, 2, 3, 4, 5]], [ID.sortCustom, [2, 3, 1, 4, 5]]]) {
    await app.press(ID.settings);
    await app.press(sort);
    assert.ok((await app.control(sort)).state & STATE_CHECKED);
    await app.press(ID.back);
    await waitOrder(app, want);
  }
});

test('a new playlist shows above the user’s own order', async () => {
  let app = await start(3);
  await app.mouse(row(0), row(2));
  await waitOrder(app, [2, 3, 1]);
  await app.stop();
  t.fake.state.lib = library({ playlists: 4 });
  app = await t.start({ signedIn: true });
  await app.waitFor('Playlist 4, 5 songs');
  await waitOrder(app, [4, 2, 3, 1]);
});

test('a long library’s order is kept whole', async () => {
  let app = await start(200);
  await app.mouse(row(0), row(1));
  await until(() => regValue('PlaylistOrder')?.split(' ').length === 200, 'the whole order to be kept');
  app = await t.restart({ signedIn: true });
  await app.waitFor('Playlist 1, 5 songs');
  assert.deepEqual((await order(app)).slice(0, 3), [2, 1, 3]);
  await app.wheel(-200);
  await app.waitFor('Playlist 200, 5 songs');
  assert.equal((await order(app)).at(-1), 200);
});

test('signing out forgets the pins and the order', async () => {
  const app = await start();
  await app.press('Pin Playlist 3');
  await app.mouse(row(3), row(4));
  await until(() => regValue('PlaylistOrder') && regValue('PinnedPlaylists'), 'both to be kept');
  await app.press(ID.settings);
  await app.press(ID.signOut);
  await until(() => regValue('PlaylistOrder') === null && regValue('PinnedPlaylists') === null, 'both to be forgotten');
});
