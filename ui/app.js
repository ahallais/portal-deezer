"use strict";
// Kept to what an Android 9 WebView understands: no optional chaining, no `??`.

const invoke = window.__TAURI__.core.invoke;
const $ = (id) => document.getElementById(id);
const native = window.DeezPortalNative; // only in the Android app

function h(tag, attrs, ...children) {
  const el = document.createElement(tag);
  for (const k in attrs || {}) {
    const v = attrs[k];
    if (v == null || v === false) continue;
    if (k === "class") el.className = v;
    else if (k.startsWith("on")) el.addEventListener(k.slice(2), v);
    else el.setAttribute(k, v === true ? "" : v);
  }
  for (const c of [].concat(...children)) {
    if (c != null && c !== false) el.append(c);
  }
  return el;
}
function fill(el, ...nodes) {
  el.textContent = "";
  el.append(...[].concat(...nodes).filter((n) => n != null && n !== false));
}
function svg(path, stroke) {
  const s = document.createElementNS("http://www.w3.org/2000/svg", "svg");
  s.setAttribute("viewBox", "0 0 24 24");
  const p = document.createElementNS("http://www.w3.org/2000/svg", "path");
  p.setAttribute("d", path);
  if (stroke) {
    p.setAttribute("fill", "none");
    p.setAttribute("stroke", "currentColor");
    p.setAttribute("stroke-width", "2");
  }
  s.append(p);
  return s;
}
const ICON = {
  play: "M7 4l13 8-13 8z",
  pause: "M6 4h4v16H6zM14 4h4v16h-4z",
  heart: "M12 21C5 15 2 12 2 8a5 5 0 0 1 10-1.5A5 5 0 0 1 22 8c0 4-3 7-10 13z",
  more: "M5 10a2 2 0 1 0 0 4 2 2 0 0 0 0-4zm7 0a2 2 0 1 0 0 4 2 2 0 0 0 0-4zm7 0a2 2 0 1 0 0 4 2 2 0 0 0 0-4z",
  shuffle: "M3 6h4l10 12h4M3 18h4l3-3.6M14 9.600L17 6h4M18.5 3.500L21 6l-2.5 2.500M18.5 15.500L21 18l-2.5 2.5",
  back: "M15 4l-8 8 8 8",
  note: "M9 3v11.200A3.5 3.5 0 1 0 11 17.500V7h7V3z",
  person: "M12 12a5 5 0 1 0 0-10 5 5 0 0 0 0 10zm0 2c-5 0-9 2.5-9 6v2h18v-2c0-3.5-4-6-9-6z",
  close: "M5 5l14 14M19 5L5 19",
};

function time(s) {
  s = Math.max(0, Math.floor(s || 0));
  const m = Math.floor(s / 60);
  const sec = String(s % 60).padStart(2, "0");
  return m >= 60 ? Math.floor(m / 60) + ":" + String(m % 60).padStart(2, "0") + ":" + sec : m + ":" + sec;
}
function plural(n, word) {
  return n + " " + word + (n === 1 ? "" : "s");
}
// Deezer's picture server makes any size on request.
function picture(type, hash, size) {
  return hash ? "https://cdn-images.dzcdn.net/images/" + type + "/" + hash + "/" + size + "x" + size + "-000000-80-0-0.jpg" : "";
}
function img(type, hash, size, round) {
  const src = picture(type, hash, size);
  if (!src) return h("span", { class: "ph" }, svg(round ? ICON.person : ICON.note));
  const el = h("img", { loading: "lazy", decoding: "async", alt: "", src });
  el.addEventListener("error", () => el.replaceWith(h("span", { class: "ph" }, svg(round ? ICON.person : ICON.note))));
  return el;
}

let toastTimer;
function toast(msg) {
  const t = $("toast");
  t.textContent = msg;
  t.hidden = false;
  clearTimeout(toastTimer);
  toastTimer = setTimeout(() => (t.hidden = true), 4000);
}
function store(key, value) {
  try {
    if (value === undefined) return JSON.parse(localStorage.getItem(key));
    localStorage.setItem(key, JSON.stringify(value));
  } catch (e) {
    return null;
  }
}

// ------------------------------------------------------------------ session

let account = null;
let mediaBase = "";
let favorites = new Set();

// Any call may find that Deezer no longer accepts the session.
async function call(cmd, args) {
  try {
    return await invoke(cmd, args);
  } catch (e) {
    const msg = String(e);
    if (msg === "session-expired" || msg === "signed-out") {
      showLogin(msg === "session-expired" ? "Your Deezer session has expired. Sign in again." : "");
    }
    throw msg;
  }
}

function showLogin(message) {
  player.stop();
  $("app").hidden = true;
  $("now").hidden = true;
  $("login").hidden = false;
  $("login-web").hidden = !native;
  $("login-error").textContent = message || "";
  $("login-error").hidden = !message;
}

async function start() {
  let st;
  try {
    st = await invoke("status");
  } catch (e) {
    // No network at start: the session is probably fine, say so and offer to retry.
    $("login").hidden = true;
    $("app").hidden = false;
    $("app").classList.add("idle");
    fill($("page"), h("div", { class: "empty" }, h("p", {}, String(e)), h("p", {}, h("button", { onclick: start }, "Try again"))));
    return;
  }
  mediaBase = st.media_base;
  if (!st.account || st.account.expired) {
    showLogin(st.account ? "Your Deezer session has expired. Sign in again." : "");
    return;
  }
  account = st.account;
  $("login").hidden = true;
  $("app").hidden = false;
  $("nav-name").textContent = account.name || "Account";
  setAvatar($("nav-avatar"), account);
  // Another profile must not inherit this one's queue or cached pages.
  if (store("user") !== account.id) {
    for (const k of ["queue", "library"]) localStorage.removeItem(k);
    store("user", account.id);
    player.stop();
  }
  cache.clear();
  player.restore();
  call("favorite_ids").then((ids) => {
    favorites = new Set(ids);
    refreshHearts();
  }, () => {});
  route();
}

function setAvatar(el, who) {
  const src = picture("user", who.picture, 200);
  el.style.backgroundImage = src ? "url(" + src + ")" : "";
  el.textContent = src ? "" : (who.name || "?").slice(0, 1).toUpperCase();
}

async function signIn(fn) {
  $("login-error").hidden = true;
  try {
    await fn();
    $("arl").value = "";
    location.hash = "#/home";
    await start();
  } catch (e) {
    $("login-error").textContent = String(e);
    $("login-error").hidden = false;
  }
}
$("arl-form").addEventListener("submit", (e) => {
  e.preventDefault();
  const arl = $("arl").value.trim();
  if (arl) signIn(() => invoke("sign_in", { arl }));
});
$("login-file").addEventListener("click", () => {
  if (native) native.askStorage(); // no effect once granted
  signIn(() => invoke("import_arl"));
});
$("login-web").addEventListener("click", () => native.login());
// Called by the Android side when Deezer's sign-in page has produced a session.
window.onWebLogin = (arl) => signIn(() => invoke("sign_in", { arl }));

// ------------------------------------------------------------------- player

const audio = $("audio");
const player = {
  queue: [],
  index: -1,
  shuffle: false,
  repeat: "off", // off | all | one
  flow: false, // endless: refilled from Deezer's Flow when it runs low
  format: "",
  heard: 0, // seconds of the current track actually played
  started: 0,
  lastTime: 0,
  failures: 0,
  loadId: 0,
  refilling: false,

  current() {
    return this.queue[this.index] || null;
  },

  // Replaces the queue with `tracks` and plays the one at `at`.
  playList(tracks, at, opts) {
    tracks = tracks.filter((t) => t.playable !== false);
    if (!tracks.length) return toast("Nothing to play here");
    opts = opts || {};
    this.flow = !!opts.flow;
    if (opts.shuffle !== undefined) this.shuffle = opts.shuffle;
    let first = tracks[at || 0] || tracks[0];
    if (opts.shuffle && at == null) first = tracks[Math.floor(Math.random() * tracks.length)];
    this.queue = tracks.slice();
    if (this.shuffle) {
      const rest = this.queue.filter((t) => t !== first);
      for (let i = rest.length - 1; i > 0; i--) {
        const j = Math.floor(Math.random() * (i + 1));
        const x = rest[i];
        rest[i] = rest[j];
        rest[j] = x;
      }
      this.queue = [first].concat(rest);
    }
    this.failures = 0;
    this.load(this.queue.indexOf(first), true);
  },

  addNext(track) {
    if (!this.queue.length) return this.playList([track], 0);
    this.queue.splice(this.index + 1, 0, track);
    this.changed();
    toast("Plays next");
  },
  addLast(track) {
    if (!this.queue.length) return this.playList([track], 0);
    this.queue.push(track);
    this.changed();
    toast("Added to the queue");
  },
  remove(i) {
    if (i === this.index) return;
    this.queue.splice(i, 1);
    if (i < this.index) this.index--;
    this.changed();
  },
  clearNext() {
    this.queue = this.queue.slice(0, this.index + 1);
    this.flow = false;
    this.changed();
  },

  report() {
    const t = this.current();
    // Like Deezer's own player: a listen counts from 30 seconds.
    if (t && this.heard >= 30) {
      invoke("listened", { id: t.id, seconds: Math.round(this.heard), started: this.started }).catch(() => {});
    }
    this.heard = 0;
  },

  async load(i, play, position) {
    this.report();
    const track = this.queue[i];
    if (!track) return;
    this.index = i;
    this.format = "";
    this.started = Math.floor(Date.now() / 1000);
    this.lastTime = position || 0;
    const id = ++this.loadId;
    audio.pause();
    this.changed();
    try {
      // Resolved first so that a refused track gives a reason, not a silent player.
      this.format = await call("prepare", { id: track.id });
    } catch (e) {
      if (id !== this.loadId) return;
      toast(track.title + ": " + e);
      return this.failed(play);
    }
    if (id !== this.loadId) return;
    audio.src = mediaBase + "/track/" + track.id;
    if (position) audio.currentTime = position;
    this.changed();
    if (play) audio.play().catch(() => {});
    if (this.flow && this.queue.length - this.index <= 3) this.refill();
  },

  failed(play) {
    // Skip a track that cannot be played, but do not run through a whole list of them.
    if (++this.failures < 4 && this.index + 1 < this.queue.length) this.load(this.index + 1, play);
    else render.player();
  },

  async refill() {
    if (this.refilling) return;
    this.refilling = true;
    try {
      const have = new Set(this.queue.map((t) => t.id));
      const more = (await call("flow")).tracks.filter((t) => !have.has(t.id));
      if (this.flow) {
        this.queue = this.queue.concat(more);
        this.changed();
      }
    } catch (e) {}
    this.refilling = false;
  },

  toggle() {
    if (!this.current()) return;
    if (!audio.src) return this.load(this.index, true, this.lastTime);
    if (audio.paused) audio.play().catch(() => {});
    else audio.pause();
  },
  next(auto) {
    if (auto && this.repeat === "one") return this.load(this.index, true);
    if (this.index + 1 < this.queue.length) return this.load(this.index + 1, true);
    if (this.repeat === "all" && this.queue.length) return this.load(0, true);
    if (!auto) toast("End of the queue");
    else render.player();
  },
  prev() {
    if (audio.currentTime > 4 || this.index === 0) {
      audio.currentTime = 0;
      return;
    }
    this.load(this.index - 1, true);
  },
  seek(fraction) {
    const d = audio.duration || (this.current() || {}).duration || 0;
    if (d && audio.src) audio.currentTime = fraction * d;
  },
  stop() {
    this.loadId++;
    audio.pause();
    audio.removeAttribute("src");
    this.queue = [];
    this.index = -1;
    render.player();
  },

  changed() {
    this.save();
    render.player();
    render.queue();
    markCurrent();
  },
  save() {
    store("queue", {
      // A long queue is cut around the current track: localStorage is small.
      queue: this.queue.slice(Math.max(0, this.index - 50), this.index + 300),
      index: Math.min(this.index, 50),
      shuffle: this.shuffle,
      repeat: this.repeat,
      flow: this.flow,
      position: Math.floor(audio.currentTime || this.lastTime || 0),
    });
  },
  // The queue of the last run comes back paused, at the position it was left.
  restore() {
    if (this.queue.length) return render.player();
    const s = store("queue");
    if (s && s.queue && s.queue[s.index]) {
      this.queue = s.queue;
      this.index = s.index;
      this.shuffle = !!s.shuffle;
      this.repeat = s.repeat || "off";
      this.flow = !!s.flow;
      this.lastTime = s.position || 0;
    }
    render.player();
    render.queue();
  },
};

audio.addEventListener("ended", () => player.next(true));
audio.addEventListener("playing", () => {
  player.failures = 0;
  if (native) native.playing(true);
  render.player();
});
audio.addEventListener("pause", () => {
  if (native) native.playing(false);
  player.save();
  render.player();
});
audio.addEventListener("error", () => {
  if (!audio.src) return;
  const t = player.current();
  toast((t ? t.title + ": " : "") + "cannot be played");
  player.failed(true);
});
let lastSave = 0;
audio.addEventListener("timeupdate", () => {
  const now = audio.currentTime;
  const step = now - player.lastTime;
  if (step > 0 && step < 2) player.heard += step; // seeking does not count as listening
  player.lastTime = now;
  render.progress();
  if (Math.abs(now - lastSave) > 10) {
    lastSave = now;
    player.save();
  }
});

// ------------------------------------------------------------------ drawing

let seeking = false;
function setRange(el, fraction) {
  el.value = Math.round(fraction * 1000);
  el.style.setProperty("--p", fraction * 100 + "%");
}
for (const id of ["bar-seek", "now-seek"]) {
  const el = $(id);
  el.addEventListener("input", () => {
    seeking = true;
    const f = el.value / 1000;
    el.style.setProperty("--p", f * 100 + "%");
    const d = audio.duration || (player.current() || {}).duration || 0;
    $("bar-pos").textContent = $("now-pos").textContent = time(f * d);
  });
  el.addEventListener("change", () => {
    seeking = false;
    player.seek(el.value / 1000);
  });
}

const render = {
  player() {
    const t = player.current();
    $("bar").hidden = !t;
    $("app").classList.toggle("idle", !t);
    if (!t) {
      $("now").hidden = true;
      return;
    }
    const playing = !audio.paused && !!audio.src;
    for (const id of ["bar-play", "now-play"]) fill($(id), svg(playing ? ICON.pause : ICON.play));
    $("bar-title").textContent = $("now-title").textContent = t.title;
    $("bar-artist").textContent = $("now-artist").textContent = t.artist;
    $("now-album").textContent = t.album;
    const small = picture("cover", t.cover, 250);
    const big = picture("cover", t.cover, 1000);
    if ($("bar-cover").getAttribute("src") !== small) $("bar-cover").setAttribute("src", small);
    if ($("now-cover").getAttribute("src") !== big) $("now-cover").setAttribute("src", big);
    const fav = favorites.has(t.id);
    $("bar-heart").classList.toggle("on", fav);
    $("now-heart").classList.toggle("on", fav);
    $("now-shuffle").classList.toggle("on", player.shuffle);
    $("now-repeat").classList.toggle("on", player.repeat !== "off");
    $("now-repeat-one").hidden = player.repeat !== "one";
    $("now-format").textContent = { FLAC: "FLAC · lossless", MP3_320: "MP3 · 320 kbit/s", MP3_128: "MP3 · 128 kbit/s" }[player.format] || player.format;
    this.progress();
  },
  progress() {
    if (seeking) return;
    const t = player.current();
    if (!t) return;
    const d = audio.duration && isFinite(audio.duration) ? audio.duration : t.duration;
    const pos = audio.src ? audio.currentTime : player.lastTime;
    const f = d ? Math.min(1, pos / d) : 0;
    setRange($("bar-seek"), f);
    setRange($("now-seek"), f);
    $("bar-pos").textContent = $("now-pos").textContent = time(pos);
    $("bar-dur").textContent = $("now-dur").textContent = time(d);
  },
  queue() {
    if ($("now").hidden) return;
    const from = player.index;
    const rows = player.queue.slice(from, from + 100).map((t, k) => {
      const i = from + k;
      return h("div", { class: "track" + (k === 0 ? " current" : ""), onclick: () => k && player.load(i, true) },
        img("cover", t.cover, 100),
        h("div", { class: "t-main" }, h("span", { class: "t-title" }, t.title), h("span", { class: "t-sub" }, t.artist)),
        h("span", { class: "t-dur" }, time(t.duration)),
        k > 0 && h("button", { class: "icon", "aria-label": "Remove", onclick: (e) => { e.stopPropagation(); player.remove(i); } }, svg(ICON.close, true)));
    });
    $("queue-title").textContent = player.flow ? "Flow" : "Up next · " + plural(player.queue.length - from - 1, "track");
    $("queue-clear").hidden = player.queue.length - from < 2;
    fill($("queue"), rows);
  },
};

$("bar-play").addEventListener("click", () => player.toggle());
$("now-play").addEventListener("click", () => player.toggle());
$("bar-next").addEventListener("click", () => player.next());
$("now-next").addEventListener("click", () => player.next());
$("bar-prev").addEventListener("click", () => player.prev());
$("now-prev").addEventListener("click", () => player.prev());
$("bar-heart").addEventListener("click", () => toggleFavorite(player.current()));
$("now-heart").addEventListener("click", () => toggleFavorite(player.current()));
$("queue-clear").addEventListener("click", () => player.clearNext());
$("now-shuffle").addEventListener("click", () => {
  player.shuffle = !player.shuffle;
  if (player.shuffle && !player.flow) {
    const rest = player.queue.splice(player.index + 1);
    rest.sort(() => Math.random() - 0.5);
    player.queue = player.queue.concat(rest);
  }
  player.changed();
});
$("now-repeat").addEventListener("click", () => {
  player.repeat = { off: "all", all: "one", one: "off" }[player.repeat];
  player.changed();
});
function openNow(open) {
  $("now").hidden = !open;
  if (open) render.queue();
}
// The system back button closes the full-screen player before it leaves the page.
$("bar-open").addEventListener("click", () => { history.pushState({ now: true }, ""); openNow(true); });
$("bar-queue").addEventListener("click", () => { history.pushState({ now: true }, ""); openNow(true); });
$("now-close").addEventListener("click", () => history.back());
$("now-artist").addEventListener("click", () => leaveNow("#/artist/" + player.current().artist_id));
$("now-album").addEventListener("click", () => leaveNow("#/album/" + player.current().album_id));
function leaveNow(hash) {
  openNow(false);
  history.replaceState(null, "", hash);
  route();
}

async function toggleFavorite(t) {
  if (!t) return;
  const on = !favorites.has(t.id);
  if (on) favorites.add(t.id);
  else favorites.delete(t.id);
  refreshHearts();
  try {
    await call("set_favorite", { id: t.id, on });
    cache.delete("favorites");
    toast(on ? "Added to your favorites" : "Removed from your favorites");
  } catch (e) {
    if (on) favorites.delete(t.id);
    else favorites.add(t.id);
    refreshHearts();
    toast(String(e));
  }
}
function refreshHearts() {
  for (const el of document.querySelectorAll(".track[data-id] .heart")) {
    el.classList.toggle("on", favorites.has(el.closest(".track").dataset.id));
  }
  render.player();
}
function markCurrent() {
  const t = player.current();
  for (const el of document.querySelectorAll("#page .track[data-id]")) {
    el.classList.toggle("current", !!t && el.dataset.id === t.id);
  }
}

// Track menu
function sheet(t) {
  $("sheet-cover").setAttribute("src", picture("cover", t.cover, 250));
  $("sheet-title").textContent = t.title;
  $("sheet-artist").textContent = t.artist;
  const act = (label, fn) => h("button", { onclick: () => { $("sheet").hidden = true; fn(); } }, label);
  fill($("sheet-actions"),
    act("Play next", () => player.addNext(t)),
    act("Add to the queue", () => player.addLast(t)),
    act(favorites.has(t.id) ? "Remove from favorites" : "Add to favorites", () => toggleFavorite(t)),
    t.album_id && act("Go to the album", () => (location.hash = "#/album/" + t.album_id)),
    t.artist_id && act("Go to the artist", () => (location.hash = "#/artist/" + t.artist_id)));
  $("sheet").hidden = false;
}
$("sheet").addEventListener("click", (e) => {
  if (e.target === $("sheet")) $("sheet").hidden = true;
});

// A list of tracks; long ones are drawn in batches as the page is scrolled.
function trackList(tracks, opts) {
  opts = opts || {};
  const box = h("div", { class: "tracks" });
  const cur = player.current();
  let drawn = 0;
  const row = (t, i) =>
    h("div", {
      class: "track" + (t.playable === false ? " off" : "") + (cur && cur.id === t.id ? " current" : ""),
      "data-id": t.id,
      onclick: () => (opts.onplay ? opts.onplay(i) : player.playList(tracks, i, { shuffle: false })),
    },
      opts.numbered ? h("span", { class: "t-num" }, String(i + 1)) : img("cover", t.cover, 100),
      h("div", { class: "t-main" },
        h("span", { class: "t-title" }, t.title, t.explicit && h("span", { class: "e" }, "E")),
        h("span", { class: "t-sub" }, t.artist)),
      !opts.numbered && h("span", { class: "t-album" }, t.album),
      h("span", { class: "t-dur" }, time(t.duration)),
      h("button", { class: "icon heart" + (favorites.has(t.id) ? " on" : ""), "aria-label": "Favorite",
        onclick: (e) => { e.stopPropagation(); toggleFavorite(t); } }, svg(ICON.heart)),
      h("button", { class: "icon", "aria-label": "More", onclick: (e) => { e.stopPropagation(); sheet(t); } }, svg(ICON.more)));
  const more = () => {
    const end = Math.min(tracks.length, drawn + 80);
    for (; drawn < end; drawn++) box.append(row(tracks[drawn], drawn));
    if (drawn < tracks.length) {
      const mark = h("div", { style: "height:1px" });
      box.append(mark);
      const io = new IntersectionObserver((en) => {
        if (!en[0].isIntersecting) return;
        io.disconnect();
        mark.remove();
        more();
      }, { root: $("page"), rootMargin: "600px" });
      io.observe(mark);
    }
  };
  more();
  return box;
}

function cards(items, kind, strip) {
  return h("div", { class: "cards" + (strip ? " strip" : "") }, items.map((x) => {
    if (kind === "artist") {
      return h("button", { class: "card artist", onclick: () => (location.hash = "#/artist/" + x.id) },
        img("artist", x.picture, 500, true), h("b", {}, x.name), x.fans ? h("span", {}, x.fans.toLocaleString() + " fans") : null);
    }
    if (kind === "album") {
      return h("button", { class: "card", onclick: () => (location.hash = "#/album/" + x.id) },
        img("cover", x.cover, 500), h("b", {}, x.title), h("span", {}, [x.artist, x.year].filter(Boolean).join(" · ")));
    }
    return h("button", { class: "card", onclick: () => (location.hash = "#/playlist/" + x.id) },
      img(x.picture_type || "playlist", x.picture, 500), h("b", {}, x.title),
      h("span", {}, [x.owner, x.count ? plural(x.count, "track") : ""].filter(Boolean).join(" · ")));
  }));
}
function block(title, node) {
  return h("section", { class: "block" }, h("h2", {}, title), node);
}
function playButtons(tracks) {
  return h("div", { class: "actions" },
    h("button", { class: "primary", onclick: () => player.playList(tracks, 0, { shuffle: false }) }, svg(ICON.play), "Play"),
    h("button", { onclick: () => player.playList(tracks, null, { shuffle: true }) }, svg(ICON.shuffle, true), "Shuffle"));
}
function backButton() {
  return h("button", { class: "icon", "aria-label": "Back", onclick: () => history.back() }, svg(ICON.back, true));
}

// -------------------------------------------------------------------- pages

const cache = new Map(); // what a page showed last, shown again at once and then refreshed
async function load(key, cmd, args) {
  const v = await call(cmd, args);
  cache.set(key, v);
  return v;
}

async function startFlow() {
  try {
    const f = await call("flow");
    player.playList(f.tracks, 0, { flow: true, shuffle: false });
  } catch (e) {
    toast(String(e));
  }
}

const pages = {
  async home(draw) {
    const paint = (lib, charts) => draw(
      h("div", { class: "page-head" }, h("h1", {}, greeting() + (account.name ? ", " + account.name : ""))),
      h("div", { class: "shortcuts" },
        h("button", { class: "shortcut flow", onclick: startFlow }, "Flow", h("small", {}, "An endless mix made for you")),
        h("button", { class: "shortcut fav", onclick: () => (location.hash = "#/favorites") }, "Favorites", h("small", {}, "The tracks you love")),
        charts && charts.tracks.length ? h("button", { class: "shortcut charts", onclick: () => player.playList(charts.tracks, 0, { shuffle: false }) },
          "Top " + charts.tracks.length, h("small", {}, "The most played tracks right now")) : null),
      lib && lib.playlists.length ? block("Your playlists", cards(lib.playlists, "playlist", true)) : null,
      lib && lib.albums.length ? block("Your albums", cards(lib.albums, "album", true)) : null,
      lib && lib.artists.length ? block("Your artists", cards(lib.artists, "artist", true)) : null,
      charts && charts.playlists.length ? block("Popular playlists", cards(charts.playlists.slice(0, 20), "playlist", true)) : null,
      charts && charts.albums.length ? block("Popular albums", cards(charts.albums, "album", true)) : null,
      !lib && !charts ? h("div", { class: "loading" }, "Loading…") : null);
    let lib = cache.get("library") || store("library");
    let charts = cache.get("charts");
    paint(lib, charts);
    const a = load("library", "library").then((v) => { lib = v; store("library", v); paint(lib, charts); });
    const b = load("charts", "charts").then((v) => { charts = v; paint(lib, charts); }, () => {});
    await a;
    await b;
  },

  async favorites(draw) {
    const paint = (f) => draw(
      h("div", { class: "hero" },
        h("div", { class: "ph", style: "background:linear-gradient(135deg,#2b6de0,#1c3f8f);color:#fff" }, svg(ICON.heart)),
        h("div", { class: "hero-text" }, h("h1", {}, "Favorites"), h("p", { class: "muted" }, plural(f.tracks.length, "track")),
          f.tracks.length ? playButtons(f.tracks) : null)),
      f.tracks.length ? trackList(f.tracks) : h("div", { class: "empty" }, "Tap the heart on a track to keep it here."));
    if (cache.has("favorites")) paint(cache.get("favorites"));
    else draw(h("div", { class: "loading" }, "Loading…"));
    paint(await load("favorites", "favorites"));
  },

  async library(draw) {
    const paint = (lib) => draw(
      h("div", { class: "page-head" }, h("h1", {}, "Library")),
      block("Playlists", lib.playlists.length ? cards(lib.playlists, "playlist") : h("p", { class: "muted" }, "No playlist yet.")),
      block("Albums", lib.albums.length ? cards(lib.albums, "album") : h("p", { class: "muted" }, "No album yet.")),
      block("Artists", lib.artists.length ? cards(lib.artists, "artist") : h("p", { class: "muted" }, "No artist yet.")));
    const had = cache.get("library") || store("library");
    if (had) paint(had);
    else draw(h("div", { class: "loading" }, "Loading…"));
    const lib = await load("library", "library");
    store("library", lib);
    paint(lib);
  },

  async search(draw, query) {
    query = decodeURIComponent(query || "");
    const input = h("input", { type: "search", placeholder: "Artists, tracks, albums, playlists", value: query,
      autocapitalize: "none", autocomplete: "off", enterkeyhint: "search" });
    const results = h("div", {});
    const go = (e) => {
      e.preventDefault();
      const q = input.value.trim();
      input.blur();
      if (q) location.hash = "#/search/" + encodeURIComponent(q);
    };
    draw(h("div", { class: "page-head" }, h("h1", {}, "Search")),
      h("form", { class: "searchbox", onsubmit: go }, input, h("button", { class: "primary", type: "submit" }, "Search")), results);
    if (!query) return input.focus();
    const paint = (r) => fill(results,
      !r.tracks.length && !r.albums.length && !r.artists.length && !r.playlists.length ? h("div", { class: "empty" }, "Nothing found for “" + query + "”.") : null,
      r.artists.length ? block("Artists", cards(r.artists.slice(0, 12), "artist", true)) : null,
      r.tracks.length ? block("Tracks", trackList(r.tracks.slice(0, 20), { onplay: (i) => player.playList(r.tracks, i, { shuffle: false }) })) : null,
      r.albums.length ? block("Albums", cards(r.albums, "album", true)) : null,
      r.playlists.length ? block("Playlists", cards(r.playlists, "playlist", true)) : null);
    const key = "search:" + query;
    if (cache.has(key)) return paint(cache.get(key));
    fill(results, h("div", { class: "loading" }, "Searching…"));
    paint(await load(key, "search", { query }));
  },

  async playlist(draw, id) {
    const paint = (p) => draw(
      h("div", { class: "hero" }, img(p.picture_type || "playlist", p.picture, 500),
        h("div", { class: "hero-text" }, h("div", { class: "row" }, backButton(), h("span", { class: "muted" }, "Playlist")),
          h("h1", {}, p.title || ""), h("p", { class: "muted" }, [p.owner, plural(p.tracks.length, "track"), duration(p.tracks)].filter(Boolean).join(" · ")),
          p.tracks.length ? playButtons(p.tracks) : null)),
      p.tracks.length ? trackList(p.tracks) : h("div", { class: "empty" }, "This playlist is empty."));
    await detail(draw, paint, "playlist:" + id, "playlist", id);
  },

  async album(draw, id) {
    const paint = (a) => draw(
      h("div", { class: "hero" }, img("cover", a.cover, 500),
        h("div", { class: "hero-text" }, h("div", { class: "row" }, backButton(), h("span", { class: "muted" }, "Album")),
          h("h1", {}, a.title || ""),
          h("p", {}, a.artist_id ? h("button", { class: "link", onclick: () => (location.hash = "#/artist/" + a.artist_id) }, a.artist) : a.artist),
          h("p", { class: "muted" }, [a.year, plural(a.tracks.length, "track"), duration(a.tracks), a.label].filter(Boolean).join(" · ")),
          a.tracks.length ? playButtons(a.tracks) : null)),
      trackList(a.tracks, { numbered: true }));
    await detail(draw, paint, "album:" + id, "album", id);
  },

  async artist(draw, id) {
    const paint = (a) => draw(
      h("div", { class: "hero round" }, img("artist", a.picture, 500, true),
        h("div", { class: "hero-text" }, h("div", { class: "row" }, backButton(), h("span", { class: "muted" }, "Artist")),
          h("h1", {}, a.name || ""), a.fans ? h("p", { class: "muted" }, a.fans.toLocaleString() + " fans") : null,
          a.top.length ? playButtons(a.top) : null)),
      a.top.length ? block("Most played", trackList(a.top.slice(0, 10), { onplay: (i) => player.playList(a.top, i, { shuffle: false }) })) : null,
      a.albums.length ? block("Albums", cards(a.albums, "album")) : null,
      a.related.length ? block("Similar artists", cards(a.related, "artist", true)) : null);
    await detail(draw, paint, "artist:" + id, "artist", id);
  },

  async account(draw) {
    const quality = (q, label, note, allowed) =>
      h("button", { class: account.quality === q ? "on" : "", disabled: !allowed, onclick: async () => {
        await invoke("set_quality", { quality: q });
        account.quality = q;
        toast("Applies from the next track");
        route();
      } }, label, h("small", {}, note));
    const who = h("span", { class: "avatar big" });
    setAvatar(who, account);
    const profiles = h("div", { class: "profiles" });
    draw(h("div", { class: "account" },
      h("div", { class: "page-head" }, h("h1", {}, "Account")),
      h("div", { class: "who" }, who, h("div", {}, h("h2", {}, account.name), h("p", { class: "muted" }, account.offer))),
      account.family ? block("Who is listening?", profiles) : null,
      block("Sound quality", h("div", { class: "choice" },
        quality("normal", "Normal", "MP3 · 128 kbit/s", true),
        quality("high", "High", "MP3 · 320 kbit/s", account.can_hq),
        quality("lossless", "Lossless", "FLAC · needs a good network", account.can_lossless))),
      block("Privacy", h("div", { class: "facts" },
        h("div", {}, h("b", {}, "Your session key"), h("span", {}, "Kept on this device and sent to Deezer only, in the requests this app makes for you. Your password is never seen by the app.")),
        h("div", {}, h("b", {}, "Analytics"), h("span", {}, "None. No advertising, no tracking, no crash reports. Listens are reported to Deezer, as its own player does, so your history and recommendations stay right and artists are paid.")),
        h("div", {}, h("b", {}, "Sign-in page"), h("span", {}, "Deezer's own page, with its advertising, analytics and survey services blocked.")))),
      h("button", { class: "danger", onclick: async () => {
        await invoke("sign_out");
        for (const k of ["queue", "library", "user"]) localStorage.removeItem(k);
        account = null;
        showLogin("");
      } }, "Sign out"),
      h("p", { class: "muted small", style: "margin-top:24px" }, "DeezPortal is not affiliated with or endorsed by Deezer.")));
    if (!account.family) return;
    const list = await call("profiles");
    fill(profiles, list.map((p) => {
      const av = h("span", { class: "avatar" });
      setAvatar(av, p);
      return h("button", { class: "profile" + (p.current ? " on" : ""), onclick: async () => {
        if (p.current) return;
        try {
          await call("switch_profile", { id: p.id });
          location.hash = "#/home";
          await start();
          toast("Now listening as " + p.name);
        } catch (e) {
          toast(String(e));
        }
      } }, av, h("b", {}, p.name), h("small", {}, p.current ? "Listening now" : p.kid ? "Kid" : p.owner ? "Owner" : ""));
    }));
  },
};

async function detail(draw, paint, key, cmd, id) {
  if (cache.has(key)) return paint(cache.get(key));
  draw(h("div", { class: "page-head" }, backButton()), h("div", { class: "loading" }, "Loading…"));
  paint(await load(key, cmd, { id }));
}
function duration(tracks) {
  const s = tracks.reduce((n, t) => n + (t.duration || 0), 0);
  if (!s) return "";
  const m = Math.round(s / 60);
  return m >= 60 ? Math.floor(m / 60) + " h " + String(m % 60).padStart(2, "0") : m + " min";
}
function greeting() {
  const hr = new Date().getHours();
  return hr < 5 ? "Good night" : hr < 12 ? "Good morning" : hr < 18 ? "Good afternoon" : "Good evening";
}

// ------------------------------------------------------------------ routing

const scrolls = {};
let shown = "";
let routeId = 0;
async function route() {
  if (!account) return;
  $("sheet").hidden = true;
  const parts = (location.hash.replace(/^#\/?/, "") || "home").split("/");
  const name = pages[parts[0]] ? parts[0] : "home";
  const arg = parts.slice(1).join("/");
  const key = name + "/" + arg;
  const page = $("page");
  if (shown) scrolls[shown] = page.scrollTop;
  const fresh = key !== shown;
  shown = key;
  const id = ++routeId;
  for (const b of document.querySelectorAll("#tabs button")) b.classList.toggle("on", b.dataset.tab === name);
  let first = fresh;
  const draw = (...nodes) => {
    if (id !== routeId) return;
    const top = first ? scrolls[key] || 0 : page.scrollTop;
    fill(page, nodes);
    page.scrollTop = top;
    first = false;
  };
  try {
    await pages[name](draw, arg);
  } catch (e) {
    if (id !== routeId || !account) return;
    // Keep what a cached page already shows; only an empty page gets the message.
    if (page.querySelector(".loading") || !page.children.length) {
      fill(page, h("div", { class: "empty" }, h("p", {}, String(e)), h("p", {}, h("button", { onclick: route }, "Try again"))));
    } else toast(String(e));
  }
}
window.addEventListener("hashchange", route);
window.addEventListener("popstate", (e) => openNow(!!(e.state && e.state.now)));
for (const b of document.querySelectorAll("#tabs button")) {
  b.addEventListener("click", () => {
    const target = "#/" + b.dataset.tab;
    if (location.hash === target) $("page").scrollTop = 0;
    else location.hash = target;
  });
}
window.addEventListener("beforeunload", () => player.save());
document.addEventListener("visibilitychange", () => document.hidden && player.save());

start();
