// Served by fake-spotify.mjs in place of https://sdk.scdn.co/spotify-player.js. It offers the
// parts of the Web Playback SDK that Aux's engine page uses, with the same events and arguments,
// and keeps the device's state on the fake server (Spotify Connect's role). No audio is played.
(() => {
  'use strict';
  const BASE = 'https://sdk.scdn.co/e2e';
  const post = (path, body) => fetch(BASE + path, { method: 'POST', body: JSON.stringify(body) }).then(r => r.json());

  class Player {
    constructor(options) {
      this._options = options;
      this._listeners = {};
      this._volume = typeof options.volume === 'number' ? options.volume : 1;
      this._id = 'e2e-device-' + Math.random().toString(16).slice(2, 10);
      this._state = null;
    }
    addListener(event, f) { (this._listeners[event] = this._listeners[event] || []).push(f); return true; }
    on(event, f) { return this.addListener(event, f); }
    removeListener(event) { delete this._listeners[event]; return true; }
    _emit(event, data) { for (const f of this._listeners[event] || []) f(data); }
    async connect() {
      const token = await new Promise(resolve => this._options.getOAuthToken(resolve));
      const r = await post('/register', { device: this._id, name: this._options.name, token, volume: this._volume });
      if (r.error === 'authentication') { this._emit('authentication_error', { message: 'Invalid token scopes.' }); return false; }
      if (r.error === 'account') { this._emit('account_error', { message: 'This functionality is restricted to premium users only' }); return false; }
      this._events = new EventSource(BASE + '/events?device=' + this._id);
      this._events.addEventListener('not_ready', () => this._emit('not_ready', { device_id: this._id }));
      this._events.addEventListener('page', e => window.chrome.webview.postMessage(e.data));
      this._events.addEventListener('fail', async e => {
        // The real player runs in a frame of Spotify's own, and asks for licences there.
        const frame = document.createElement('iframe');
        frame.src = BASE + '/frame';
        await new Promise(r => { addEventListener('message', r, { once: true }); document.body.appendChild(frame); });
        frame.remove();
        this._emit('playback_error', { message: 'Playback error' });
        if (JSON.parse(e.data).skips) this._op('next');
      });
      this._events.onmessage = e => { this._state = JSON.parse(e.data); this._emit('player_state_changed', this._state); };
      this._emit('ready', { device_id: this._id });
      return true;
    }
    disconnect() {
      if (this._events) this._events.close();
      post('/op', { device: this._id, op: 'disconnect' }).catch(() => {});
    }
    _op(op, arg) { return post('/op', { device: this._id, op, arg }).then(() => undefined); }
    getCurrentState() { return Promise.resolve(this._state); }
    getVolume() { return Promise.resolve(this._volume); }
    setVolume(v) { this._volume = v; return this._op('volume', v); }
    setName() { return Promise.resolve(); }
    togglePlay() { return this._op('toggle'); }
    pause() { return this._state && !this._state.paused ? this._op('toggle') : Promise.resolve(); }
    resume() { return this._state && this._state.paused ? this._op('toggle') : Promise.resolve(); }
    seek(ms) { return this._op('seek', ms); }
    previousTrack() { return this._op('prev'); }
    nextTrack() { return this._op('next'); }
    activateElement() { return Promise.resolve(); }
  }

  window.Spotify = { Player };
  // The real script calls this once it has loaded.
  setTimeout(() => { if (typeof window.onSpotifyWebPlaybackSDKReady === 'function') window.onSpotifyWebPlaybackSDKReady(); }, 0);
})();
