// Per-file setup for the e2e tests: one driver, one fake Spotify and (when asked) one headless
// Chromium, shared by the file's tests; a clean test profile before and after each test, and
// (when asked) a new stand-in taskbar on the test desktop. After each test, nothing of it may
// show on the user's own desktop or have taken the focus there.

import { after, afterEach, beforeEach } from 'node:test';
import assert from 'node:assert/strict';
import { join } from 'node:path';
import { APP_DIR, CLIENT_ID, Driver, launch, resetProfile } from './app.mjs';
import { SCOPE, chromiumRules, library, startFakeSpotify } from './fake-spotify.mjs';

export function suite({ browser: wantBrowser = false, taskbar = false } = {}) {
  const ctx = { driver: null, fake: null, browser: null, app: null, taskbar: null };
  // Started by the first test that runs: when a name filter skips every test in a file, Node
  // still runs its before() hooks but not its after() hooks, and the server would keep it alive.
  const init = async () => {
    ctx.driver = await Driver.start();
    ctx.fake = await startFakeSpotify({ certDir: join(APP_DIR, '..', '.tmp', 'e2e', 'cert'), clientId: CLIENT_ID });
    if (wantBrowser) {
      const { chromium } = await import('playwright-core');
      ctx.browser = await chromium.launch({ args: ['--host-resolver-rules=' + chromiumRules(ctx.fake.port)] });
    }
  };
  beforeEach(async () => {
    if (!ctx.driver) await init();
    await resetProfile(ctx.driver);
    const s = ctx.fake.state;
    s.lib = library();
    s.liked = [];
    s.albums = [];
    s.losesShuffle = 0;
    s.user.product = 'premium';
    s.authorize = 'allow';
    s.scope = SCOPE;
    s.after = [];
    s.afterNamesPlaylist = true;
    s.browserUser = null;
    s.faults.length = 0;
    s.holds.length = 0;
    s.requests.length = 0;
    s.play = null;
    s.pendingShuffle = undefined;
    s.devices.clear();
    if (taskbar) ctx.taskbar = await ctx.driver.cmd('taskbar');
  });
  afterEach(async () => {
    const app = ctx.app;
    ctx.app = null;
    try {
      const seen = await ctx.driver.cmd('screen');
      assert.ok(!seen.focus && seen.windows === 0, `a test copy of Aux reached the user's desktop (focus: ${seen.focus}, windows: ${seen.windows})`);
    } finally {
      try { await app?.stop(); } finally {
        await resetProfile(ctx.driver);
        if (taskbar) await ctx.driver.cmd('notaskbar');
      }
    }
  });
  after(async () => {
    await ctx.browser?.close();
    await ctx.fake?.close();
    ctx.driver?.stop();
  });
  /// Starts Aux for this test; it is stopped after the test.
  ctx.start = async (opts = {}) => (ctx.app = await launch({ driver: ctx.driver, fake: ctx.fake, ...opts }));
  /// Quits the running copy (to start it again).
  ctx.restart = async (opts = {}) => { await ctx.app.stop(); return ctx.start(opts); };
  return ctx;
}
