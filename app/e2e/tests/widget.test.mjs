// e2e: the real Aux debug build's taskbar widget, inside the driver's stand-in taskbar: a window
// of Explorer's class Shell_TrayWnd on the test desktop, with buttons, a notification area and
// Windows 11's full-width content layer. Explorer's real taskbar is never touched. The mouse is
// sent to the widget as window messages; whether a real pointer would reach it is read from the
// window stacking and hit testing that decide where a click goes.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { ID, VK, regValue, until } from '../lib/app.mjs';
import { suite } from '../lib/suite.mjs';

const t = suite({ taskbar: true });

// Where the widget's buttons are, in layout units from its right edge (band.rs: a 4-unit margin,
// 4 units of padding, then three 28-unit buttons).
const NEXT = -22, TOGGLE = -50, PREV = -78, RESUME = -22;

const overlaps = (a, b) => a[0] < b[1] && b[0] < a[1];
const width = b => b.right - b.left;

/// Waits until the widget is in the taskbar, the taskbar's front window at its centre, and every
/// point across it reaches it (what a real pointer needs to click or drag it).
const reachable = (app, when, timeout = 8000) =>
  until(async () => { const b = await app.band(); return b.inTaskbar && b.visible && b.top && b.hits === 16 && b; },
    `the widget to be in the taskbar and reachable by the pointer ${when}`, { timeout });

const lastPlay = () => {
  const r = t.fake.find('PUT', '/v1/me/player/play').at(-1);
  return r && JSON.parse(r.body);
};
const waitPlayback = (check, what) => until(() => { const p = t.fake.playback; return p && check(p) && p; }, what);

test('the widget sits in the taskbar clear of its buttons and notification area, and clicks reach all of it', async () => {
  const app = await t.start();
  const b = await reachable(app, 'at start');
  const { buttons, notify } = t.taskbar;
  for (const button of buttons) assert.ok(!overlaps([b.left, b.right], button), `the widget [${b.left}, ${b.right}] covers a taskbar button [${button}]`);
  assert.ok(b.right <= notify[0], `the widget [${b.left}, ${b.right}] covers the notification area [${notify}]`);
  assert.ok(notify[0] - b.right < 40, `the widget [${b.left}, ${b.right}] should sit just left of the notification area [${notify}]`);
});

test('a click on the widget opens the flyout', async () => {
  const app = await t.start();
  await app.placed();
  await app.clickBand(20);
  await until(async () => (await t.driver.cmd('tree')).visible, 'the flyout to open');
});

test('the widget can be dragged, stays where it was dropped after a restart, and can be dragged again', async () => {
  let app = await t.start();
  const before = await app.placed();
  // Into the free stretch left of the taskbar's buttons.
  const moved = await app.drag(100 - before.left);
  assert.ok(Math.abs(moved.left - 100) <= 1, `dropped at 100, the widget is at ${moved.left}`);
  await until(() => regValue('BandX') !== null, 'the place to be saved');

  app = await t.restart();
  const again = await reachable(app, 'after a restart');
  assert.ok(Math.abs(again.left - 100) <= 1, `after a restart the widget is at ${again.left}, not where it was dropped`);
  const second = await app.drag(150);
  assert.ok(Math.abs(second.left - 250) <= 1, `dragged again to 250, the widget is at ${second.left}`);
});

test('a drag onto the taskbar’s buttons ends in the nearest free place instead', async () => {
  const app = await t.start();
  const before = await app.placed();
  const [first] = t.taskbar.buttons;
  const moved = await app.drag(first[0] + 10 - before.left);
  for (const button of t.taskbar.buttons) assert.ok(!overlaps([moved.left, moved.right], button), `the widget [${moved.left}, ${moved.right}] was left on a taskbar button [${button}]`);
  await reachable(app, 'after the drag');
});

test('while it is dragged the widget only shows where it can stay, so letting go never moves it', async () => {
  const app = await t.start();
  const before = await app.placed();
  const w = width(before), taken = [...t.taskbar.buttons, t.taskbar.notify];
  // From beside the notification area, across all the buttons, to the far left.
  const moved = await app.drag(60 - before.left);
  for (const left of moved.path) for (const span of taken) assert.ok(!overlaps([left, left + w], span), `dragged to ${left}, the widget covers [${span}]`);
  assert.equal(moved.left, moved.path.at(-1), 'letting go moved the widget');
  // Let go over the buttons: it stays where it was showing, and that is the place remembered.
  const [first] = t.taskbar.buttons;
  const over = await app.drag(first[0] + 20 - moved.left);
  assert.equal(over.left, over.path.at(-1), 'letting go moved the widget');
  const scale = w / 180; // (the idle widget is 180 units wide)
  await until(() => Math.abs(Number(regValue('BandX')) * scale - over.left) <= 1, 'the place it shows at to be saved');
});

test('dragging the widget closes the flyout instead of leaving it behind', async () => {
  const app = await t.start();
  await app.placed();
  await app.clickBand(20);
  await until(async () => (await t.driver.cmd('tree')).visible, 'the flyout to open');
  const moved = await app.drag(-60);
  assert.equal((await t.driver.cmd('tree')).visible, false, 'the flyout is still open where the widget was');
  assert.ok(moved.held, 'closing the flyout let go of the widget');
});

test('each time the taskbar’s content layer comes in front of the widget, the widget comes back to the front and can be dragged', async () => {
  const app = await t.start();
  await reachable(app, 'at start');
  // Twice: just after start the widget is redrawn (and so raised) for reasons of its own; the
  // second time it is idle, as it is most of the time.
  for (const when of ['the first time', 'the second time']) {
    await t.driver.cmd('cover');
    const covered = await app.band();
    assert.ok(!covered.top && covered.hits === 0, `the stand-in layer should now be in front of the widget (${when})`);
    await reachable(app, `after the taskbar’s content came in front of it ${when}`);
  }
  const back = await app.band();
  const moved = await app.drag(100 - back.left);
  assert.ok(Math.abs(moved.left - 100) <= 1, `dropped at 100, the widget is at ${moved.left}`);
});

test('taken out of the taskbar, the widget goes back in rather than staying at the top of the screen', async () => {
  const app = await t.start();
  await app.placed();
  await t.driver.cmd('detach ' + app.pid);
  assert.equal((await app.band()).inTaskbar, false, 'the widget should be out of the taskbar now');
  await reachable(app, 'after it was taken out');
});

test('when Explorer makes the taskbar again, the widget goes into the new one', async () => {
  const app = await t.start();
  await app.placed();
  t.taskbar = await t.driver.cmd('taskbar-restart');
  await reachable(app, 'in the new taskbar', 10_000);
});

test('the widget’s previous, play/pause and next buttons reach Spotify', async () => {
  const app = await t.start({ signedIn: true });
  await app.waitFor('Playlist 1, 5 songs');
  await until(() => t.fake.device, 'the player to register its device with Spotify');
  const idle = await app.placed();
  await app.press('Playlist 1, 5 songs');
  await app.press(ID.playAll);
  await waitPlayback(p => !p.paused, 'playback to start');
  await app.hide();
  // With a song playing the widget is wider: it has its three buttons.
  await until(async () => { const b = await app.band(); return b.visible && width(b) !== width(idle); }, 'the widget to show the song');

  await app.clickBand(TOGGLE);
  await waitPlayback(p => p.paused, 'Spotify to pause');
  await app.clickBand(TOGGLE);
  await waitPlayback(p => !p.paused, 'Spotify to play again');
  await app.clickBand(NEXT);
  await waitPlayback(p => p.index === 1, 'the next song');
  await app.clickBand(PREV);
  await waitPlayback(p => p.index === 0, 'the previous song');
});

test('with nothing playing, the widget’s play button plays the last playlist again from the song it was on', async () => {
  const app = await t.start({
    signedIn: true,
    settings: { LastPlaylist: 'spotify:playlist:pl0000', LastName: 'Playlist 1', LastImage: '', LastTrack: 'spotify:track:t0x2' },
  });
  await app.waitFor('Playlist 1, 5 songs');
  await until(() => t.fake.device, 'the player to register its device with Spotify');
  await app.placed();
  await app.clickBand(RESUME);
  await waitPlayback(p => !p.paused, 'playback to start');
  assert.deepEqual(lastPlay(), { context_uri: 'spotify:playlist:pl0000', offset: { uri: 'spotify:track:t0x2' } });
});

test('with nothing playing, the Play key plays the last playlist again, like the widget', async () => {
  const app = await t.start({ signedIn: true, settings: { LastPlaylist: 'spotify:playlist:pl0000', LastName: 'Playlist 1', LastTrack: 'spotify:track:t0x2' } });
  await app.waitFor('Playlist 1, 5 songs');
  await until(() => t.fake.device, 'the player to register its device with Spotify');
  await app.waitStatus(null);
  await app.mediaKey(VK.playPause);
  await until(() => t.fake.playback?.index === 2 && !t.fake.playback.paused, 'the last song to play');
  await app.waitName(ID.toggle, 'Pause');
  await app.mediaKey(VK.playPause);
  await until(() => t.fake.playback.paused, 'the key to pause it');
});

test('right-clicking the widget offers only Quit Aux, which quits', async () => {
  const app = await t.start();
  await app.placed();
  const menu = await t.driver.cmd('rclick ' + app.pid);
  assert.deepEqual(menu.items, ['Quit Aux']);
  await t.driver.cmd('menu-pick');
  await until(() => app.proc.exitCode !== null, 'Aux to quit');
  assert.equal(app.proc.exitCode, 0);
});
