// e2e: the real Aux debug build's taskbar widget, inside the driver's stand-in taskbar: a window
// of Explorer's class Shell_TrayWnd on the test desktop, with buttons, a notification area and
// Windows 11's full-width content layer. Explorer's real taskbar is never touched. The mouse is
// sent to the widget as window messages; whether a real pointer would reach it is read from the
// window stacking and hit testing that decide where a click goes.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { setTimeout as sleep } from 'node:timers/promises';
import { ID, ROLE, VK, regValue, until } from '../lib/app.mjs';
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

test('a drag follows the pointer exactly, pixel for pixel, over whatever is in the taskbar', async () => {
  const app = await t.start();
  const { left } = await app.placed();
  // From beside the notification area, across all the buttons, to the far left.
  const offsets = Array.from({ length: 60 }, (_, i) => Math.round((20 - left) * (i + 1) / 60));
  const moved = await app.dragPath(offsets);
  assert.deepEqual(moved.path, offsets.map(d => left + d));
  assert.equal(moved.left, 20, 'let go where the taskbar is free, it should stay there');
});

test('let go over the taskbar’s buttons, the widget settles beside them, and that place is saved', async () => {
  const app = await t.start();
  const before = await app.placed();
  const w = width(before), scale = w / 180; // (the idle widget is 180 units wide)
  const [first] = t.taskbar.buttons;
  const moved = await app.drag(first[0] + 20 - before.left);
  assert.ok(overlaps([moved.path.at(-1), moved.path.at(-1) + w], first), 'the drag should end over the button');
  assert.ok(Math.abs(moved.right + 6 * scale - first[0]) <= 1, `it should rest just left of the buttons [${first}], not at [${moved.left}, ${moved.right}]`);
  await until(() => Math.abs(Number(regValue('BandX')) * scale - moved.left) <= 1, 'the place it settled at to be saved');
  await new Promise(r => setTimeout(r, 1000));
  assert.equal((await app.band()).left, moved.left, 'it moved again after it had settled');
});

test('let go over the taskbar’s buttons, the widget glides into place, and can be caught on the way', async () => {
  const app = await t.start({ env: { AUX_ANIMATIONS: '1' } });
  const before = await app.placed();
  const [first] = t.taskbar.buttons;
  const drop = first[0] + 10;
  const slid = await app.glide(drop - before.left);
  const places = slid.glide.map(([, x]) => x);
  assert.ok(places.length >= 4, `it jumped rather than glided: ${JSON.stringify(slid.glide)}`);
  assert.ok(places.every((x, i) => i === 0 || x < places[i - 1]), `it didn't glide straight there: ${places}`);
  assert.ok(slid.glide.at(-1)[0] < 400, `it took too long: ${JSON.stringify(slid.glide)}`);
  assert.ok(!overlaps([slid.left, slid.right], first), `it settled on a button at ${slid.left}`);

  const caught = await app.glide(drop - slid.left, 'caught');
  const [at, held, moved] = caught.caught;
  assert.ok(at < drop && at > slid.left, `it should be caught between ${drop} and ${slid.left}, not at ${at}`);
  assert.equal(held, at, 'it kept gliding under the pointer');
  assert.equal(moved, at + 15, 'it didn’t follow the pointer after it was caught');
  assert.ok(!overlaps([caught.left, caught.right], first), `let go again, it stayed on a button at ${caught.left}`);
});

test('the widget can’t be dragged over the notification area', async () => {
  const app = await t.start();
  await app.placed();
  const moved = await app.dragPath([-100, 100, 400]);
  for (const left of moved.path) assert.ok(left + width(moved) <= t.taskbar.notify[0], `dragged to ${left}, it covers the notification area [${t.taskbar.notify}]`);
});

test('a release Windows never delivered doesn’t leave the widget stuck to the pointer', async () => {
  const app = await t.start();
  const b = await app.placed();
  const moved = await app.dragPath([-40, -80, -140], 'lost');
  assert.equal(moved.left, b.left - 80, 'the widget followed the pointer with no button down');
  assert.equal(moved.held, false, 'the widget kept the mouse from everything else');
  await until(() => regValue('BandX') !== null, 'the place to be saved');
});

test('a right-click during a drag neither opens the menu nor ends the drag', async () => {
  const app = await t.start();
  const { left } = await app.placed();
  const moved = await app.dragPath([-20, -40, -60, -80], 'rclick');
  assert.equal(moved.menu, false, 'the Quit menu opened in the middle of a drag');
  assert.equal(moved.held, true);
  assert.equal(moved.left, left - 80);
});

test('a click on the widget doesn’t take the keyboard from the program in use', async () => {
  const app = await t.start();
  await app.placed();
  assert.equal((await t.driver.cmd(`mouseactivate ${app.pid}`)).answer, 3, 'Windows would activate the taskbar');
});

test('another program’s widget dragged across Aux doesn’t push it away; left there, Aux makes room and comes back', async () => {
  const app = await t.start();
  const b = await reachable(app, 'at start');
  await t.driver.cmd('neighbour 20 60');
  await t.driver.cmd(`neighbour ${b.left + 30} 60 hold`);
  // Longer than Aux waits between looks at the taskbar (3 s).
  for (const end = Date.now() + 4000; Date.now() < end;) {
    assert.equal((await app.band()).left, b.left, 'Aux moved while the other widget was being dragged');
    await new Promise(r => setTimeout(r, 200));
  }
  // Let go, but still gliding into place.
  await t.driver.cmd(`neighbour ${b.left + 30} 60 moving`);
  for (const end = Date.now() + 4000; Date.now() < end;) {
    assert.equal((await app.band()).left, b.left, 'Aux moved before the other widget had settled');
    await new Promise(r => setTimeout(r, 200));
  }
  const dropped = await t.driver.cmd(`neighbour ${b.left + 30} 60`);
  await until(async () => { const n = await app.band(); return !overlaps([n.left, n.right], dropped.span); }, 'Aux to make room');
  assert.deepEqual((await t.driver.cmd('neighbour')).span, dropped.span, 'the other widget was moved');
  await t.driver.cmd('neighbour 20 60');
  await until(async () => (await app.band()).left === b.left, 'Aux to go back to its place');
});

test('dragged across another program’s widget and let go on it, Aux settles beside it, and doesn’t stay in front of it', async () => {
  const app = await t.start();
  const b = await reachable(app, 'at start');
  const other = await t.driver.cmd(`neighbour ${b.left - 200} 60`);
  const w = width(b);
  // Right across it, then back onto it.
  const onto = other.span[0] - b.left;
  const offsets = [...Array.from({ length: 80 }, (_, i) => -5 * (i + 1)), onto - 20, onto];
  const moved = await app.dragPath(offsets);
  assert.deepEqual(moved.path, offsets.map(d => b.left + d));
  assert.ok(!overlaps([moved.left, moved.left + w], other.span), `let go on the other widget [${other.span}], Aux stayed on it at ${moved.left}`);
  assert.deepEqual((await t.driver.cmd('neighbour')).span, other.span, 'the other widget was moved');
  await reachable(app, 'after the drag');
  await t.driver.cmd(`neighbour ${other.span[0]} 60`);
  await app.clickBand(20); // draws the widget again
  await until(async () => (await t.driver.cmd('tree')).visible, 'the flyout to open');
  assert.deepEqual(await t.driver.cmd('neighbour'), { span: other.span, front: true });
});

// ---- The taskbar on another display ("Show my taskbar on all displays") -------------------------

/// Makes that taskbar on this PC's second display. Without one there is nowhere to put it.
async function secondTaskbar(ctx) {
  const second = await t.driver.cmd('taskbar2');
  if (!second.display) ctx.skip('needs a second display');
  return second.display && { ...second, y: second.screen[3] - 24, at: x => second.screen[0] + x };
}
const mainY = b => (b.screen[1] + b.screen[3]) / 2;

test('dragged onto another display’s taskbar, the widget goes into it, stays there after a restart, and can be dragged back', async ctx => {
  const second = await secondTaskbar(ctx);
  if (!second) return;
  let app = await t.start();
  const before = await reachable(app, 'at start');
  const w = width(before);
  assert.equal(before.display, 1, 'it starts on the main taskbar');

  const over = await app.dragTo(second.at(300), second.y);
  assert.equal(over.display, 2, 'it should be in the other taskbar');
  assert.ok(over.held, 'it lost the mouse on the way');
  assert.ok(over.path.some(([d]) => d === 1) && over.path.at(-1)[0] === 2);
  // Near the taskbar's end the widget stops at the edge; from there on it is held where it was taken.
  const held = over.path.filter(([d]) => d === 2).map(([, at]) => at);
  assert.ok(held.every(at => at < 0.52) && Math.abs(held.at(-1) - 0.5) < 0.02, `the pointer slid along it: ${JSON.stringify(over.path)}`);
  assert.ok(Math.abs(over.left - (300 - w / 2)) <= 1, `dropped at ${300 - w / 2}, it is at ${over.left}`);
  await reachable(app, 'in the other taskbar');
  await until(() => regValue('BandDisplay'), 'the display to be saved');

  await app.clickBand(20);
  const open = await until(async () => { const p = await t.driver.cmd('panelrect'); return p.visible && p; }, 'the flyout to open');
  const [l, top, r, bottom] = second.screen;
  assert.ok(open.screen[0] >= l && open.screen[1] >= top && open.screen[2] <= r && open.screen[3] <= bottom, `the flyout opened at [${open.screen}], off the display [${second.screen}]`);

  app = await t.restart();
  const again = await reachable(app, 'after a restart');
  assert.deepEqual([again.display, again.left], [2, over.left], 'it forgot where it was');

  const back = await app.dragTo(second.at(200), second.y, 200, mainY(before));
  assert.equal(back.display, 1, 'it should be back in the main taskbar');
  assert.ok(back.held);
  assert.ok(Math.abs(back.left - (200 - w / 2)) <= 1, `dropped at ${200 - w / 2}, it is at ${back.left}`);
  await until(() => !regValue('BandDisplay'), 'the main taskbar to be saved');
});

test('let go over another taskbar’s buttons or its clock, the widget settles beside them', async ctx => {
  const second = await secondTaskbar(ctx);
  if (!second) return;
  const app = await t.start();
  await reachable(app, 'at start');
  const [first] = second.buttons, clock = second.buttons.at(-1);
  for (const target of [first[0] + 30, clock[0] + 30]) {
    const b = await app.dragTo(second.at(target), second.y);
    assert.equal(b.display, 2);
    for (const button of second.buttons) assert.ok(!overlaps([b.left, b.right], button), `[${b.left}, ${b.right}] covers [${button}]`);
    await reachable(app, 'beside them');
    await sleep(800);
    assert.equal((await app.band()).left, b.left, 'it moved again after it had settled');
    await until(() => Math.abs(Number(regValue('BandX')) * width(b) / 180 - b.left) <= 1, 'the place it settled at to be saved');
  }
});

test('when its display’s taskbar goes, the widget comes to the main one, and goes back when that returns', async ctx => {
  const second = await secondTaskbar(ctx);
  if (!second) return;
  const app = await t.start();
  await reachable(app, 'at start');
  const { left } = await app.dragTo(second.at(300), second.y);
  for (const round of ['once', 'twice']) {
    await t.driver.cmd('notaskbar2');
    const main = await reachable(app, `in the main taskbar ${round}`, 12_000);
    assert.equal(main.display, 1);
    for (const button of t.taskbar.buttons) assert.ok(!overlaps([main.left, main.right], button));
    assert.ok(regValue('BandDisplay'), 'it forgot the display it was left on');
    await t.driver.cmd('taskbar2');
    const back = await until(async () => { const b = await app.band(); return b.display === 2 && b.visible && b; }, `the widget to go back ${round}`, { timeout: 12_000 });
    assert.equal(back.left, left, 'not where it was');
  }
});

test('a pointer that strays a little over the display’s edge doesn’t take the widget to the other display', async ctx => {
  const second = await secondTaskbar(ctx);
  if (!second) return;
  const app = await t.start();
  const b = await reachable(app, 'at start');
  const [l, top, r, bottom] = second.screen;
  // Just over the edge the two displays share, away from the other taskbar.
  const main = t.taskbar.width;
  const p = l >= main ? [l + 20, top + 100] : r <= 0 ? [r - 20, top + 100] : top > 0 ? [l + 100, top + 20] : [l + 100, bottom - 20];
  const moved = await app.dragTo(...p, 200, mainY(b));
  assert.ok(moved.path.every(([d]) => d === 1), JSON.stringify(moved.path));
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

test('a screen reader finds the widget’s controls by name and can press them', async () => {
  const app = await t.start({ signedIn: true, settings: { LastPlaylist: 'spotify:playlist:pl0000', LastName: 'Playlist 1', LastTrack: 'spotify:track:t0x2' } });
  await app.waitFor('Playlist 1, 5 songs');
  await until(() => t.fake.device, 'the player to register its device with Spotify');
  await app.waitStatus(null);
  await app.hide();
  const hidden = Date.now();
  await app.placed();
  const names = async () => (await app.bandControls()).map(c => c.name);
  assert.deepEqual(await names(), ['Aux, last played Playlist 1', 'Play Playlist 1']);
  await app.bandPress('Play Playlist 1');
  await waitPlayback(p => p.index === 2 && !p.paused, 'the last song to play');
  await until(async () => (await names()).includes('Pause'), 'the widget to show the song');
  assert.deepEqual(await names(), ['Aux, Song 1.3 by Artist 3', 'Previous', 'Pause', 'Next']);
  assert.ok((await app.bandControls()).every(c => c.role === ROLE.button), 'they are buttons');
  await app.bandPress('Pause');
  await waitPlayback(p => p.paused, 'Spotify to pause');
  await app.bandPress('Next');
  await waitPlayback(p => p.index === 3, 'the next song');
  // It opens the flyout. When something in the taskbar changes, the widget (checking every 3 s) looks
  // for the taskbar's buttons again: its own aren't among them, so it stays put.
  const at = (await app.band()).left;
  // A press within 300 ms of closing is the click that closed it, and doesn't open it again.
  await until(() => Date.now() - hidden > 350, 'that to have passed');
  await app.bandPress('Aux, Song 1.4 by Artist 4');
  await until(async () => (await t.driver.cmd('tree')).visible, 'the flyout to open');
  await t.driver.cmd('neighbour 20 60');
  for (const end = Date.now() + 4500; Date.now() < end; await sleep(100)) assert.equal((await app.band()).left, at);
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

test('with no player to answer, a search says so, and showing the flyout again empties it', async () => {
  // WebView2 looks for its browser in this folder, and there is none.
  const app = await t.start({
    signedIn: true,
    settings: { Theme: 2, LastPlaylist: 'spotify:playlist:pl0000', LastName: 'Playlist 1' },
    env: { WEBVIEW2_BROWSER_EXECUTABLE_FOLDER: 'C:\\no-such-folder' },
  });
  await app.waitStatus(/WebView2 .*Install/);
  await app.placed();
  await app.press('Search');
  await app.type('meadow');
  await sleep(900); // longer than typing has to pause
  // Below the failure and the search's own note, loading rows would show their covers down this column.
  const [plain, ...column] = await app.pixels([3, 200], ...Array.from({ length: 8 }, (_, i) => [30, 192 + i * 10]));
  assert.ok(column.every(c => String(c) === String(plain)), 'no loading rows');

  await app.bandPress('Play Playlist 1');
  await until(async () => (await app.tree()).name === 'Aux', 'the flyout to go back to the playlists');
  await app.press('Search');
  assert.equal((await app.waitFor(ID.searchBox)).value ?? '', '');
});
