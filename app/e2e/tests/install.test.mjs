// e2e: the real Aux debug build run as an installed copy, its install and Start menu folders in a
// temp folder (AUX_INSTALL_DIR, AUX_START_MENU). The widget is otherwise the only way in, so
// without the Start menu entry a user who quits has no way to find Aux and start it again.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { copyFileSync, existsSync, mkdirSync, mkdtempSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { EXE, until } from '../lib/app.mjs';
import { suite } from '../lib/suite.mjs';

const t = suite();

const shortcutTarget = link => execFileSync('powershell', ['-NoProfile', '-Command',
  `(New-Object -ComObject WScript.Shell).CreateShortcut('${link}').TargetPath`]).toString().trim();

test('the installed copy puts "Aux" in the Start menu, pointing at itself', async () => {
  const dir = mkdtempSync(join(tmpdir(), 'aux-install-'));
  const install = join(dir, 'install');
  const menu = join(dir, 'Start Menu', 'Programs');
  const exe = join(install, 'auxplayer.exe');
  mkdirSync(install);
  copyFileSync(EXE, exe);
  try {
    // The update feed is an empty folder: no update is found, and GitHub is never asked.
    await t.start({ exe, env: { AUX_INSTALL_DIR: install, AUX_START_MENU: menu, AUX_UPDATE_FEED: join(dir, 'feed') } });
    const link = join(menu, 'Aux.lnk');
    await until(() => existsSync(link), 'Aux.lnk in the Start menu');
    assert.equal(shortcutTarget(link).toLowerCase(), exe.toLowerCase(), 'the shortcut starts the installed copy');
  } finally {
    await t.app?.stop();
    t.app = null;
    rmSync(dir, { recursive: true, force: true });
  }
});
