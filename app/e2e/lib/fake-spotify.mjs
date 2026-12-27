// A local stand-in for the Spotify services Aux talks to: accounts.spotify.com (PKCE sign-in),
// api.spotify.com (Web API), sdk.scdn.co (the Web Playback SDK script) and i.scdn.co (covers).
// It is one HTTPS server; the browsers reach it through Chromium's --host-resolver-rules, so Aux's
// own page and code run unchanged. Spotify Connect is modelled just enough for the player: the
// fake SDK (fake-sdk.js) registers a device, receives state over Server-Sent Events and sends its
// commands here.

import { createHash, randomBytes, X509Certificate } from 'node:crypto';
import { execFileSync } from 'node:child_process';
import { existsSync, mkdirSync, readFileSync } from 'node:fs';
import { createServer } from 'node:https';
import { join } from 'node:path';
import { crc32, deflateSync } from 'node:zlib';

export const HOSTS = ['accounts.spotify.com', 'api.spotify.com', 'sdk.scdn.co', 'i.scdn.co', 'spclient.wg.spotify.com'];
export const REDIRECT = 'http://127.0.0.1:8989/login';
const SDK_SOURCE = readFileSync(new URL('./fake-sdk.js', import.meta.url), 'utf8');

const b64url = buf => Buffer.from(buf).toString('base64url');
const token = () => b64url(randomBytes(24));

/// A self-signed certificate for the four hosts, made with OpenSSL (Git for Windows ships it).
function certificate(dir) {
  mkdirSync(dir, { recursive: true });
  const key = join(dir, 'key.pem'), cert = join(dir, 'cert.pem');
  if (!existsSync(cert)) {
    const openssl = findOpenssl();
    execFileSync(openssl, ['req', '-x509', '-newkey', 'ec', '-pkeyopt', 'ec_paramgen_curve:prime256v1', '-nodes',
      '-keyout', key, '-out', cert, '-days', '30', '-subj', '/CN=fake-spotify',
      '-addext', 'subjectAltName=' + HOSTS.map(h => 'DNS:' + h).join(',')], { stdio: 'ignore' });
  }
  const pem = readFileSync(cert);
  const spki = new X509Certificate(pem).publicKey.export({ type: 'spki', format: 'der' });
  return { key: readFileSync(key), cert: pem, spkiHash: createHash('sha256').update(spki).digest('base64') };
}

function findOpenssl() {
  const candidates = ['openssl'];
  for (const root of [process.env.ProgramFiles, process.env['ProgramFiles(x86)'], process.env.LOCALAPPDATA && join(process.env.LOCALAPPDATA, 'Programs')]) {
    if (root) candidates.push(join(root, 'Git', 'usr', 'bin', 'openssl.exe'), join(root, 'Git', 'mingw64', 'bin', 'openssl.exe'));
  }
  for (const c of candidates) {
    try { execFileSync(c, ['version'], { stdio: 'ignore' }); return c; } catch { /* next */ }
  }
  throw new Error('OpenSSL was not found. Install Git for Windows or put openssl on PATH.');
}

/// A solid-colour PNG, for covers.
function png(size, [r, g, b]) {
  const chunk = (type, data) => {
    const len = Buffer.alloc(4); len.writeUInt32BE(data.length);
    const td = Buffer.concat([Buffer.from(type), data]);
    const crc = Buffer.alloc(4); crc.writeUInt32BE(crc32(td));
    return Buffer.concat([len, td, crc]);
  };
  const ihdr = Buffer.alloc(13);
  ihdr.writeUInt32BE(size, 0); ihdr.writeUInt32BE(size, 4); ihdr[8] = 8; ihdr[9] = 2;
  const row = Buffer.alloc(1 + size * 3);
  for (let x = 0; x < size; x++) row.set([r, g, b], 1 + x * 3);
  const raw = Buffer.concat(Array.from({ length: size }, () => row));
  return Buffer.concat([Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]),
    chunk('IHDR', ihdr), chunk('IDAT', deflateSync(raw)), chunk('IEND', Buffer.alloc(0))]);
}

/// Sample library: `count` playlists, each with `songs(i)` songs. The user owns the even ones.
export function library({ playlists = 3, songs = () => 5, names } = {}) {
  const lists = [], tracks = {};
  for (let i = 0; i < playlists; i++) {
    const id = 'pl' + String(i).padStart(4, '0');
    const n = songs(i);
    lists.push({ id, uri: 'spotify:playlist:' + id, name: names?.[i] ?? `Playlist ${i + 1}`, own: i % 2 === 0, total: n, version: 1 });
    tracks[id] = Array.from({ length: n }, (_, j) => ({
      name: `Song ${i + 1}.${j + 1}`, uri: `spotify:track:t${i}x${j}`, duration_ms: 200_000 + j * 1000,
      artists: [{ name: `Artist ${j + 1}` }], album: { name: `Album ${i + 1}`, images: [{ url: `https://i.scdn.co/image/c${i}`, width: 300, height: 300 }] },
    }));
  }
  return { lists, tracks };
}

/// `n` liked songs, newest first as Spotify lists them.
export const likedSongs = n => Array.from({ length: n }, (_, j) => ({
  name: `Liked ${j + 1}`, uri: `spotify:track:liked${j}`, duration_ms: 180_000 + j * 1000, artists: [{ name: `Singer ${j + 1}` }],
  album: { name: 'Various', images: [{ url: 'https://i.scdn.co/image/c7', width: 300, height: 300 }] },
}));

/// Albums search finds songs on: each name is an album of `songs` songs, "<name> 1" and so on.
export const albums = (names, songs = 3) => names.map((name, i) => {
  const uri = `spotify:album:al${i}`, images = [{ url: `https://i.scdn.co/image/c${i + 4}`, width: 300, height: 300 }];
  return { uri, name, tracks: Array.from({ length: songs }, (_, j) => ({ name: `${name} ${j + 1}`, uri: `spotify:track:al${i}x${j}`,
    duration_ms: 190_000 + j * 1000, artists: [{ name: `Band ${i + 1}` }], album: { uri, name, images } })) };
});

/// What a sign-in from before Aux could add songs or list the liked ones allows (0.2.5 and older).
export const OLD_SCOPE = 'streaming user-read-email user-read-private user-read-playback-state user-modify-playback-state playlist-read-private playlist-read-collaborative';
export const SCOPE = OLD_SCOPE + ' playlist-modify-public playlist-modify-private user-library-read';

export async function startFakeSpotify({ certDir, clientId }) {
  const { key, cert, spkiHash } = certificate(certDir);
  const s = {
    clientId,
    user: { id: 'e2e-user', display_name: 'E2E Listener', product: 'premium' },
    lib: library(),
    /// The user's Liked Songs, which isn't one of their playlists.
    liked: [],
    /// The rest of Spotify, for search: see albums().
    albums: [],
    /// How many of the next lists to start lose shuffle, as the real one did now and then (seen 2026-12-26).
    losesShuffle: 0,
    codes: new Map(),
    access: new Set(),
    refresh: new Map(),
    /// Each access or refresh token's scope, and the one issueRefresh() gives.
    scopes: new Map(),
    scope: SCOPE,
    /// The account the browser is signed in to, when it isn't `user`, and whose each token is.
    browserUser: null,
    users: new Map(),
    /// Songs Spotify goes on to once a playlist ends (the fake stops there without any), and
    /// whether it still names the playlist as what is playing then, as it does at first.
    after: [],
    afterNamesPlaylist: true,
    authorize: 'allow',
    faults: [],
    holds: [],
    lags: [],
    requests: [],
    devices: new Map(),
    play: null,
  };

  const fake = {
    port: 0,
    spkiHash,
    state: s,
    /// Requests seen, newest last: { method, host, path, query, body, at }.
    get requests() { return s.requests; },
    find(method, path) { return s.requests.filter(r => r.method === method && r.path === path); },
    /// The next matching request gets this answer instead (once, or `times`).
    fail(method, path, status, { body, headers, times = 1 } = {}) { s.faults.push({ method, path, status, body, headers, times }); },
    /// Holds the next matching request until the returned function is called: its answer, worked
    /// out at once, or with `arrives` the request itself, as if it were still on its way.
    /// With `offset`, only the page that starts there.
    hold(method, path, { arrives = false, offset } = {}) {
      let release;
      s.holds.push({ method, path, arrives, offset, until: new Promise(r => { release = r; }) });
      return release;
    },
    /// How long the player takes to make each of the next shuffle and repeat changes, in ms.
    lag(...ms) { s.lags.push(...ms); },
    /// Something other than a playlist of the library starts on Aux's device, from a phone say:
    /// `context` is what Spotify names as its source (null for none).
    playElsewhere(context, song) { Object.assign(s.play, { context, extra: song, pos: 0, at: Date.now(), paused: false }); push(); },
    /// Spotify loses the player for a moment: the SDK says its device is gone.
    dropDevice() { for (const d of s.devices.values()) for (const c of d.streams) c.write('event: not_ready\ndata: {}\n\n'); },
    /// Spotify's player can't play the song it is on: in the frame it runs in, the licence for it is
    /// refused. It says so, and goes on to the next one if it `skips`, as the real one does.
    failSong({ skips = true } = {}) { for (const d of s.devices.values()) for (const c of d.streams) c.write(`event: fail\ndata: ${JSON.stringify({ skips })}\n\n`); },
    /// Spotify's script, which runs in the player page, sends the app this message itself.
    sendAsPage(message) { for (const d of s.devices.values()) for (const c of d.streams) c.write(`event: page\ndata: ${JSON.stringify(message)}\n\n`); },
    /// A refresh token issued to the app now counts as revoked.
    revokeAll() { s.refresh.clear(); s.access.clear(); },
    /// A refresh token for the test to put in Credential Manager, as if signed in before.
    issueRefresh() { const t = token(); s.refresh.set(t, s.clientId); s.scopes.set(t, s.scope); return t; },
    get device() { return [...s.devices.values()].find(d => d.connected) || null; },
    get playback() { return s.play && { ...s.play, position: position() }; },
    async close() {
      for (const d of s.devices.values()) for (const c of d.streams) c.end();
      server.closeAllConnections?.();
      await new Promise(r => server.close(r));
    },
  };

  const songsOf = list => list === 'liked' ? s.liked : s.lib.tracks[list] ?? s.albums.find(a => a.uri === list)?.tracks;
  const likedUri = () => `spotify:user:${s.user.id}:collection`;
  const contextOf = list => list === 'liked' ? likedUri() : list.startsWith('spotify:') ? list : 'spotify:playlist:' + list;

  function position() {
    const p = s.play;
    if (!p) return 0;
    return Math.min(p.duration(), p.paused ? p.pos : p.pos + (Date.now() - p.at));
  }

  function current() {
    const p = s.play;
    return p && (p.extra ?? songsOf(p.list)[p.index]);
  }

  function sdkState() {
    const p = s.play, tr = current();
    if (!p || !tr) return null;
    return {
      paused: p.paused, position: position(), duration: tr.duration_ms, shuffle: p.shuffle,
      repeat_mode: ['off', 'context', 'track'].indexOf(p.repeat), timestamp: Date.now(),
      context: { uri: p.context !== undefined ? p.context : p.extra && !s.afterNamesPlaylist ? null : contextOf(p.list), metadata: {} },
      track_window: { current_track: { ...tr, id: tr.uri.split(':').pop(), type: 'track' }, previous_tracks: [], next_tracks: [] },
    };
  }

  function push() {
    const st = sdkState();
    for (const d of s.devices.values()) {
      if (d.id !== s.play?.device) continue;
      for (const c of d.streams) c.write(`data: ${JSON.stringify(st)}\n\n`);
    }
  }

  function setPos(ms) { const p = s.play; p.pos = Math.max(0, Math.min(ms, p.duration())); p.at = Date.now(); }

  function startPlayback(device, list, index) {
    const tracks = songsOf(list);
    s.play = { device, list, index: Math.max(0, Math.min(index, tracks.length - 1)), pos: 0, at: Date.now(), paused: false,
      shuffle: s.losesShuffle-- > 0 ? false : s.play?.shuffle ?? s.pendingShuffle ?? false, repeat: s.play?.repeat ?? 'off', duration: () => current()?.duration_ms ?? 0 };
    push();
  }

  function skip(step) {
    const p = s.play, n = songsOf(p.list).length;
    let i = p.index + step;
    while (songsOf(p.list)[i]?.uri === '') i += step; // a song that is gone isn't played
    if (p.extra && step < 0) { p.extra = null; i = p.index; }
    else if (p.extra || (i >= n && p.repeat === 'off' && s.after.length)) {
      const at = p.extra ? s.after.indexOf(p.extra) + 1 : 0;
      p.extra = s.after[at % s.after.length]; p.pos = 0; p.at = Date.now(); p.paused = false;
      push();
      return;
    }
    if (i >= n) { if (p.repeat === 'off') { p.paused = true; setPos(0); push(); return; } i = 0; }
    if (i < 0) i = 0;
    p.index = i; p.pos = 0; p.at = Date.now(); p.paused = false;
    push();
  }

  const send = async (res, status, body, headers = {}) => {
    if (res.held) await res.held;
    const isJson = body !== undefined && typeof body !== 'string' && !Buffer.isBuffer(body);
    res.writeHead(status, { 'Access-Control-Allow-Origin': '*', ...(isJson ? { 'Content-Type': 'application/json' } : {}), ...headers });
    res.end(isJson ? JSON.stringify(body) : body);
  };
  const apiError = (res, status, message) => send(res, status, { error: { status, message } });

  function page(items, offset, limit, base) {
    const slice = items.slice(offset, offset + limit);
    const next = offset + limit < items.length ? `https://api.spotify.com/v1/${base}?offset=${offset + limit}&limit=${limit}` : null;
    return { items: slice, total: items.length, limit, offset, next };
  }

  async function handle(req, res, body) {
    const url = new URL(req.url, 'https://' + req.headers.host);
    const host = (req.headers.host || '').split(':')[0];
    const q = Object.fromEntries(url.searchParams);
    s.requests.push({ method: req.method, host, path: url.pathname, query: q, body, headers: req.headers, at: Date.now() });

    if (req.method === 'OPTIONS') {
      return send(res, 204, '', { 'Access-Control-Allow-Methods': 'GET, POST, PUT, DELETE', 'Access-Control-Allow-Headers': 'Authorization, Content-Type', 'Access-Control-Max-Age': '600' });
    }
    const hold = s.holds.findIndex(h => h.method === req.method && h.path === url.pathname && (h.offset === undefined || h.offset === Number(q.offset || 0)));
    if (hold >= 0) {
      const h = s.holds.splice(hold, 1)[0];
      if (h.arrives) await h.until; else res.held = h.until;
    }
    const fault = s.faults.find(f => f.method === req.method && f.path === url.pathname && f.times > 0);
    if (fault) {
      fault.times--;
      return send(res, fault.status, fault.body ?? { error: { status: fault.status, message: 'Injected failure' } }, fault.headers);
    }

    if (host === 'accounts.spotify.com') return accounts(req, res, url, q, body);
    if (host === 'api.spotify.com') return api(req, res, url, q, body);
    if (host === 'sdk.scdn.co') return sdk(req, res, url, q, body);
    if (host === 'spclient.wg.spotify.com') return apiError(res, 403, 'No licence');
    if (host === 'i.scdn.co') {
      const i = Number(url.pathname.split('/c').pop()) || 0;
      return send(res, 200, png(64, [40 + (i * 53) % 200, 80 + (i * 31) % 160, 160]), { 'Content-Type': 'image/png' });
    }
    send(res, 404, 'unknown host');
  }

  function accounts(req, res, url, q, body) {
    if (req.method === 'GET' && url.pathname === '/authorize') {
      // Spotify's answer to a client ID or redirect it doesn't know is an error page, not a redirect.
      if (q.client_id !== s.clientId) return send(res, 400, 'INVALID_CLIENT: Invalid client', { 'Content-Type': 'text/plain' });
      if (q.redirect_uri !== REDIRECT) return send(res, 400, 'INVALID_CLIENT: Invalid redirect URI', { 'Content-Type': 'text/plain' });
      if (q.response_type !== 'code' || q.code_challenge_method !== 'S256' || !q.code_challenge || !q.state) {
        return send(res, 400, 'Bad authorize request', { 'Content-Type': 'text/plain' });
      }
      const back = new URL(REDIRECT);
      back.searchParams.set('state', q.state);
      if (s.authorize === 'deny') back.searchParams.set('error', 'access_denied');
      else {
        const code = token();
        s.codes.set(code, { challenge: q.code_challenge, client: q.client_id, redirect: q.redirect_uri, scope: q.scope || '' });
        back.searchParams.set('code', code);
      }
      return send(res, 302, '', { Location: back.toString() });
    }
    if (req.method === 'POST' && url.pathname === '/api/token') {
      const f = Object.fromEntries(new URLSearchParams(body));
      const fail = (error, error_description) => send(res, 400, { error, error_description });
      if (f.client_id !== s.clientId) return fail('invalid_client', 'Invalid client');
      if (f.grant_type === 'authorization_code') {
        const c = s.codes.get(f.code);
        s.codes.delete(f.code);
        if (!c) return fail('invalid_grant', 'Invalid authorization code');
        if (f.redirect_uri !== c.redirect) return fail('invalid_grant', 'Invalid redirect URI');
        if (b64url(createHash('sha256').update(f.code_verifier || '').digest()) !== c.challenge) return fail('invalid_grant', 'code_verifier was incorrect');
        const access = token(), refresh = token();
        s.access.add(access); s.refresh.set(refresh, f.client_id);
        s.scopes.set(access, c.scope); s.scopes.set(refresh, c.scope);
        if (s.browserUser) { s.users.set(access, s.browserUser); s.users.set(refresh, s.browserUser); }
        return send(res, 200, { access_token: access, token_type: 'Bearer', expires_in: 3600, refresh_token: refresh, scope: c.scope });
      }
      if (f.grant_type === 'refresh_token') {
        if (s.refresh.get(f.refresh_token) !== f.client_id) return fail('invalid_grant', 'Refresh token revoked');
        const access = token();
        const scope = s.scopes.get(f.refresh_token) || '';
        s.access.add(access); s.scopes.set(access, scope);
        if (s.users.has(f.refresh_token)) s.users.set(access, s.users.get(f.refresh_token));
        return send(res, 200, { access_token: access, token_type: 'Bearer', expires_in: 3600, scope });
      }
      return fail('unsupported_grant_type', 'grant_type must be authorization_code or refresh_token');
    }
    send(res, 404, 'not found');
  }

  function authorized(req) {
    const m = /^Bearer (.+)$/.exec(req.headers.authorization || '');
    return m && s.access.has(m[1]);
  }

  const scopeOf = req => s.scopes.get(/^Bearer (.+)$/.exec(req.headers.authorization)[1]) || '';

  function api(req, res, url, q, body) {
    if (!authorized(req)) return apiError(res, 401, 'Invalid access token');
    const p = url.pathname.replace(/^\/v1\//, '');
    const offset = Number(q.offset) || 0, limit = Math.min(Number(q.limit) || 20, 100);
    const json = () => { try { return body ? JSON.parse(body) : {}; } catch { return {}; } };
    const deviceOk = id => id && s.devices.get(id)?.connected;

    if (req.method === 'GET' && p === 'me') return send(res, 200, { ...(s.users.get(/^Bearer (.+)$/.exec(req.headers.authorization)[1]) ?? s.user), email: 'listener@example.com', country: 'GB' });
    if (req.method === 'GET' && p === 'me/playlists') {
      const items = s.lib.lists.map(l => ({ id: l.id, uri: l.uri, name: l.name, owner: { id: l.own ? s.user.id : 'someone-else' },
        images: [{ url: `https://i.scdn.co/image/c${Number(l.id.slice(2))}`, width: 300, height: 300 }],
        items: l.total === null ? undefined : { total: l.total, href: '' }, snapshot_id: `${l.id}-v${l.version}` }));
      return send(res, 200, page(items, offset, Math.min(limit, 50), 'me/playlists'));
    }
    if (req.method === 'GET' && p === 'me/tracks') {
      if (!scopeOf(req).includes('user-library-read')) return apiError(res, 403, 'Insufficient client scope');
      if (Number(q.limit) > 50) return apiError(res, 400, 'Invalid limit');
      return send(res, 200, page(s.liked.map(t => ({ added_at: '2026-01-01T00:00:00Z', track: t })), offset, limit, 'me/tracks'));
    }
    let m = /^playlists\/([^/]+)\/(items|tracks)$/.exec(p);
    if (req.method === 'GET' && m) {
      const list = s.lib.lists.find(l => l.id === m[1]);
      if (!list) return apiError(res, 404, 'Not found');
      // Since 2026 Spotify only gives a playlist's songs to its owner or collaborators.
      if (!list.own) return apiError(res, 403, 'Forbidden');
      if (m[2] === 'tracks') return apiError(res, 410, 'Use /items');
      const items = s.lib.tracks[list.id].map(t => ({ added_at: '2026-01-01T00:00:00Z', item: t }));
      return send(res, 200, page(items, offset, limit, `playlists/${list.id}/items`));
    }
    if (req.method === 'POST' && m && m[2] === 'items') {
      const list = s.lib.lists.find(l => l.id === m[1]);
      if (!scopeOf(req).includes('playlist-modify-private')) return apiError(res, 403, 'Insufficient client scope');
      if (!list?.own) return apiError(res, 403, 'Forbidden');
      // Like Spotify, it adds a song again if asked to.
      for (const uri of json().uris) {
        s.lib.tracks[list.id].push(s.after.find(t => t.uri === uri) ?? { name: uri, uri, duration_ms: 1000, artists: [], album: { images: [] } });
      }
      list.total = s.lib.tracks[list.id].length; list.version++;
      return send(res, 201, { snapshot_id: `${list.id}-v${list.version}` });
    }
    if (req.method === 'GET' && p === 'search') {
      // Development Mode apps get at most 10 (seen 2026-12-26).
      if (!q.q || q.type !== 'track' || limit > 10) return apiError(res, 400, 'Invalid search');
      const words = q.q.toLowerCase();
      const found = s.albums.flatMap(a => a.tracks).filter(t => (t.name + ' ' + t.artists[0].name).toLowerCase().includes(words));
      return send(res, 200, { tracks: page(found, offset, limit, 'search') });
    }
    if (req.method === 'PUT' && p === 'me/player/play') {
      if (!deviceOk(q.device_id)) return apiError(res, 404, 'Device not found');
      const b = json(), id = b.context_uri === likedUri() ? 'liked' : (b.context_uri || '').replace('spotify:playlist:', '');
      const tracks = songsOf(id);
      if (!tracks) return apiError(res, 400, 'Invalid context uri');
      // Without an offset the real one starts at the first song, shuffle or not (seen 2026-12-26).
      let index = 0;
      if (b.offset?.uri) index = Math.max(0, tracks.findIndex(t => t.uri === b.offset.uri));
      else if (b.offset?.position >= 0) index = b.offset.position;
      startPlayback(q.device_id, id, index);
      return send(res, 204, '');
    }
    if (req.method === 'PUT' && p === 'me/player') {
      const b = json(), dev = b.device_ids?.[0];
      if (!deviceOk(dev)) return apiError(res, 404, 'Device not found');
      if (!s.play) return apiError(res, 404, 'No active device found');
      s.play.device = dev;
      if (b.play) { setPos(position()); s.play.paused = false; }
      push();
      return send(res, 204, '');
    }
    if (req.method === 'PUT' && (p === 'me/player/shuffle' || p === 'me/player/repeat')) {
      if (!s.play && !deviceOk(q.device_id)) return apiError(res, 404, 'No active device found');
      if (p.endsWith('shuffle')) {
        if (!s.play) { s.pendingShuffle = q.state === 'true'; return send(res, 204, ''); }
      } else {
        if (!['off', 'context', 'track'].includes(q.state)) return apiError(res, 400, 'Invalid state');
        if (!s.play) return apiError(res, 404, 'No active device found');
      }
      // As the real one does (seen 2026-12-23): it answers before the player has made the change,
      // and the change sets both, the other one as it was when this arrived.
      const both = { shuffle: s.play.shuffle, repeat: s.play.repeat };
      if (p.endsWith('shuffle')) both.shuffle = q.state === 'true'; else both.repeat = q.state;
      setTimeout(() => { if (s.play) { Object.assign(s.play, both); push(); } }, s.lags.shift() ?? 40);
      return send(res, 200, '');
    }
    apiError(res, 404, 'Service not found');
  }

  function sdk(req, res, url, q, body) {
    if (req.method === 'GET' && url.pathname === '/spotify-player.js') {
      return send(res, 200, SDK_SOURCE, { 'Content-Type': 'text/javascript' });
    }
    if (req.method === 'GET' && url.pathname === '/e2e/frame') {
      return send(res, 200, `<script>fetch('https://spclient.wg.spotify.com/widevine-license/v1/audio/license?song=secret', { method: 'POST' })
        .finally(() => parent.postMessage('refused', '*'))</script>`, { 'Content-Type': 'text/html' });
    }
    if (req.method === 'POST' && url.pathname === '/e2e/register') {
      const b = JSON.parse(body || '{}');
      if (!s.access.has(b.token)) return send(res, 200, { error: 'authentication' });
      if (s.user.product !== 'premium') return send(res, 200, { error: 'account' });
      s.devices.set(b.device, { id: b.device, name: b.name, volume: b.volume, connected: true, streams: [] });
      return send(res, 200, { ok: true });
    }
    if (req.method === 'GET' && url.pathname === '/e2e/events') {
      const d = s.devices.get(q.device);
      if (!d) return send(res, 404, 'no device');
      res.writeHead(200, { 'Access-Control-Allow-Origin': '*', 'Content-Type': 'text/event-stream', 'Cache-Control': 'no-store' });
      res.write(': connected\n\n');
      d.streams.push(res);
      res.on('close', () => { d.streams = d.streams.filter(x => x !== res); });
      return;
    }
    if (req.method === 'POST' && url.pathname === '/e2e/op') {
      const b = JSON.parse(body || '{}');
      const d = s.devices.get(b.device);
      if (!d) return send(res, 404, { error: 'no device' });
      const here = s.play && s.play.device === d.id;
      switch (b.op) {
        case 'toggle': if (here) { setPos(position()); s.play.paused = !s.play.paused; push(); } break;
        case 'next': if (here) skip(1); break;
        case 'prev': if (here) { if (position() > 3000) { setPos(0); push(); } else skip(-1); } break;
        case 'seek': if (here) { setPos(Number(b.arg) || 0); push(); } break;
        case 'volume': d.volume = Number(b.arg); break;
        case 'disconnect': d.connected = false; for (const c of d.streams) c.end(); break;
      }
      return send(res, 200, { ok: true });
    }
    send(res, 404, 'not found');
  }

  const server = createServer({ key, cert }, (req, res) => {
    const chunks = [];
    req.on('data', c => chunks.push(c));
    req.on('end', () => handle(req, res, Buffer.concat(chunks).toString('utf8')).catch(e => { send(res, 500, String(e)); }));
  });
  await new Promise(r => server.listen(0, '127.0.0.1', r));
  fake.port = server.address().port;
  return fake;
}

/// Chromium switches that send the four hosts to the fake and nothing anywhere else.
export function chromiumRules(port) {
  return HOSTS.map(h => `MAP ${h} 127.0.0.1:${port}`).concat(['MAP * ~NOTFOUND', 'EXCLUDE 127.0.0.1', 'EXCLUDE localhost', 'EXCLUDE aux.localhost']).join(',');
}
