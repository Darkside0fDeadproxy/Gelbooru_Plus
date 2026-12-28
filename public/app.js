const mainEl = document.getElementById('app-main');
const searchForm = document.getElementById('search-form');
const searchInput = document.getElementById('search-input');
const ratingFilter = document.getElementById('rating-filter');
const limitSelect = document.getElementById('setting-limit');
const infiniteCheckbox = document.getElementById('setting-infinite');
const resSelect = document.getElementById('setting-resolution');
const alwaysOriginalCheckbox = document.getElementById('setting-always-original');
const badgeNewTotal = document.getElementById('badge-new-total');

let API_BASE = '';

const state = {
  view: 'posts',
  tags: '',
  pid: 0,
  limit: Number(localStorage.getItem('gb_limit') || 40),
  infinite: localStorage.getItem('gb_infinite') !== 'false',
  resolution: localStorage.getItem('gb_resolution') || 'sample',
  alwaysOriginal: localStorage.getItem('gb_always_original') === 'true',
  sharpEnabled: true,
  hasApiKey: false,
  accountUserId: '',
  pollMinutes: 15,
  posts: [],
  totalCount: 0,
  loading: false,
  hasMore: true,
  currentPostId: null,
  activePost: null,
  accCursors: [null]
};

limitSelect.value = String(state.limit);
infiniteCheckbox.checked = state.infinite;
resSelect.value = state.resolution;
alwaysOriginalCheckbox.checked = state.alwaysOriginal;
resSelect.disabled = state.alwaysOriginal;

async function resolveApiBase() {
  if (window.__TAURI__?.core?.invoke) {
    try {
      API_BASE = await window.__TAURI__.core.invoke('get_api_base');
      return;
    } catch {}
  }
  API_BASE = 'http://127.0.0.1:8000';
}

function apiFetch(path, opts) {
  return fetch(`${API_BASE}${path}`, opts);
}

function esc(str) {
  return String(str || '').replace(/[&<>"']/g, m => ({
    '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;'
  }[m]));
}

function proxyUrl(url, scale = null) {
  if (!url) return '';
  let q = `${API_BASE}/api/proxy?url=${encodeURIComponent(url)}`;
  if (scale && scale >= 10 && scale < 100) q += `&scale=${scale}`;
  return q;
}

function tagColorClass(type) {
  switch (Number(type)) {
    case 1: return 'text-[#aa0000] font-semibold'; // Artist
    case 3: return 'text-[#aa00aa]';               // Copyright
    case 4: return 'text-[#00aa00]';               // Character
    case 5: return 'text-[#ee8800]';               // Metadata
    default: return 'text-[#006ffa]';              // General
  }
}

limitSelect.addEventListener('change', () => {
  state.limit = Number(limitSelect.value);
  localStorage.setItem('gb_limit', String(state.limit));
  if (state.view === 'posts') loadPosts(true);
});

infiniteCheckbox.addEventListener('change', () => {
  state.infinite = infiniteCheckbox.checked;
  localStorage.setItem('gb_infinite', String(state.infinite));
  if (state.view === 'posts') loadPosts(true);
});

resSelect.addEventListener('change', () => {
  state.resolution = resSelect.value;
  localStorage.setItem('gb_resolution', state.resolution);
  if (state.view === 'post' && state.currentPostId) loadPostDetail(state.currentPostId);
});

alwaysOriginalCheckbox.addEventListener('change', () => {
  state.alwaysOriginal = alwaysOriginalCheckbox.checked;
  localStorage.setItem('gb_always_original', String(state.alwaysOriginal));
  resSelect.disabled = state.alwaysOriginal;
  if (state.view === 'post' && state.currentPostId) loadPostDetail(state.currentPostId);
});

searchForm.addEventListener('submit', (e) => {
  e.preventDefault();
  const rawTags = searchInput.value.trim();
  const rating = ratingFilter.value;
  const combined = [rawTags, rating].filter(Boolean).join(' ');
  navigate('posts', { tags: combined, pid: 0 });
});

async function initSystemInfo() {
  try {
    const info = await apiFetch('/api/system/info').then(r => r.json());
    state.sharpEnabled = Boolean(info.sharp_enabled);
    state.hasApiKey = Boolean(info.has_api_key);
    state.accountUserId = info.user_id || '';
    state.pollMinutes = Number(info.poll_minutes || 15);
  } catch {}
}

async function refreshNewBadge() {
  try {
    const data = await apiFetch('/api/following').then(r => r.json());
    if (data.total_new > 0) {
      badgeNewTotal.textContent = data.total_new;
      badgeNewTotal.classList.remove('hidden');
    } else {
      badgeNewTotal.classList.add('hidden');
    }
  } catch {}
}

function navigate(view, opts = {}, fromPop = false) {
  state.view = view;
  if (opts.tags !== undefined) {
    state.tags = opts.tags;
    searchInput.value = opts.tags;
  }
  if (opts.pid !== undefined) state.pid = opts.pid;
  if (opts.postId !== undefined) state.currentPostId = opts.postId;

  if (!fromPop) {
    try { history.pushState({ view, opts: { ...opts } }, ''); } catch {}
  }

  window.scrollTo({ top: 0, behavior: 'instant' });
  if (view === 'posts') loadPosts(true);
  else if (view === 'post') loadPostDetail(state.currentPostId);
  else if (view === 'following') loadFollowingView();
  else if (view === 'favorites') loadFavoritesView(opts);
}

window.addEventListener('popstate', (e) => {
  const modal = document.getElementById('settings-modal');
  if (modal && !modal.classList.contains('hidden')) {
    closeSettingsModal();
    return;
  }
  if (e.state && e.state.view) {
    navigate(e.state.view, e.state.opts || {}, true);
  } else {
    navigate('posts', { tags: state.tags, pid: 0 }, true);
  }
});

// ================= SETTINGS MODAL =================
window.openSettingsModal = async function () {
  await initSystemInfo();
  const modal = document.getElementById('settings-modal');
  const keyInput = document.getElementById('cfg-api-key');
  const uidInput = document.getElementById('cfg-user-id');
  const pollInput = document.getElementById('cfg-poll-minutes');
  keyInput.value = '';
  keyInput.placeholder = state.hasApiKey
    ? 'Saved (leave blank to keep current key)'
    : 'Your GELBOORU_API_KEY';
  uidInput.value = state.accountUserId || '';
  pollInput.value = String(state.pollMinutes || 15);

  if (!document.getElementById('btn-test-notif')) {
    const btn = document.createElement('button');
    btn.id = 'btn-test-notif';
    btn.type = 'button';
    btn.textContent = 'Test Notification';
    btn.className = 'mr-auto px-3 py-1.5 bg-[#e8f1ff] text-[#0058c7] border border-[#bcd6ff] rounded text-xs font-semibold cursor-pointer';
    btn.onclick = testNotification;
    const footer = modal.querySelector('.flex.justify-end');
    if (footer) footer.prepend(btn);
  }
  if (!document.getElementById('backup-section')) {
    const box = document.createElement('div');
    box.id = 'backup-section';
    box.className = 'border-t border-slate-200 pt-3 space-y-2';
    box.innerHTML = `
      <div class="text-xs font-semibold text-slate-600">Backup &amp; Merge (Following + Favorites)</div>
      <div class="flex flex-wrap gap-2">
        <button type="button" onclick="exportBackup()"
          class="flex-1 px-3 py-1.5 bg-slate-100 hover:bg-slate-200 border border-slate-300 rounded text-xs font-semibold cursor-pointer">
          Export Backup (.json)
        </button>
        <button type="button" onclick="document.getElementById('backup-file-input').click()"
          class="flex-1 px-3 py-1.5 bg-[#e8f1ff] hover:bg-[#d5e6ff] text-[#0058c7] border border-[#bcd6ff] rounded text-xs font-semibold cursor-pointer">
          Import &amp; Merge (.json / .db)
        </button>
        <input id="backup-file-input" type="file" accept=".json,.db,application/json,application/octet-stream"
          class="hidden" onchange="importBackupFile(this)" />
      </div>
    `;
    const footer = modal.querySelector('.flex.justify-end');
    if (footer) footer.before(box);
  }
  modal.classList.remove('hidden');
};

window.closeSettingsModal = function () {
  document.getElementById('settings-modal')?.classList.add('hidden');
};

window.testNotification = async function () {
  await apiFetch('/api/system/test-notification', { method: 'POST' });
};

window.exportBackup = async function () {
  if (window.__TAURI__?.core?.invoke) {
    try {
      await window.__TAURI__.core.invoke('export_backup');
      return;
    } catch {}
  }
  window.open(`${API_BASE}/api/backup/export`, '_blank');
};

window.importBackupFile = async function (input) {
  const file = input.files?.[0];
  input.value = '';
  if (!file) return;
  try {
    const buf = await file.arrayBuffer();
    const res = await apiFetch('/api/backup/import', {
      method: 'POST',
      headers: { 'Content-Type': 'application/octet-stream' },
      body: buf
    });
    const raw = await res.text();
    let data = {};
    try { data = raw ? JSON.parse(raw) : {}; } catch {}
    if (!res.ok) throw new Error(data.error || raw || `HTTP ${res.status}`);
    alert(`Merge complete!\n• New artists added: ${data.added_artists}\n• New favorites added: ${data.added_favorites}`);
    refreshNewBadge();
    if (state.view === 'following') loadFollowingView();
    else if (state.view === 'favorites') loadFavoritesView({ tab: 'local' });
  } catch (err) {
    alert(`Import failed: ${err.message}`);
  }
};

window.saveSettingsModal = async function () {
  const apiKey = document.getElementById('cfg-api-key').value.trim();
  const userId = document.getElementById('cfg-user-id').value.trim();
  const pollMinutes = Math.max(1, Number(document.getElementById('cfg-poll-minutes').value || 15));

  const payload = { user_id: userId, poll_minutes: pollMinutes };
  if (apiKey || !state.hasApiKey) payload.api_key = apiKey;

  const res = await apiFetch('/api/system/settings', {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify(payload)
  });
  if (res.ok) {
    await initSystemInfo();
    closeSettingsModal();
    alert('Settings saved!');
  } else {
    alert('Failed to save settings.');
  }
};

// ================= POSTS VIEW (GRID + INFINITE SCROLL) =================
let observer = null;

async function loadPosts(reset = false) {
  if (state.loading) return;
  if (reset) {
    state.posts = [];
    state.hasMore = true;
    mainEl.innerHTML = `
      <div class="flex flex-wrap items-center justify-between gap-2 mb-3 text-xs text-slate-600">
        <div id="posts-meta">Loading posts...</div>
        <div class="flex flex-wrap items-center gap-2">
          <span>Jump to Page:</span>
          <input id="jump-page" type="number" min="1" value="${state.pid + 1}" class="w-14 border border-slate-300 rounded px-1.5 py-0.5 text-center" />
          <button onclick="jumpToPage()" class="bg-[#006ffa] text-white px-2 py-0.5 rounded cursor-pointer">Go</button>
          <button id="btn-toggle-select" onclick="toggleSelectMode()" class="border border-[#006ffa] text-[#006ffa] px-2 py-0.5 rounded cursor-pointer">Select</button>
          ${(() => { const t = state.tags.split(/\s+/).find(x => x && !x.startsWith('rating:')); return t ? `<button data-tag="${esc(t)}" onclick="downloadArtistAll(this.dataset.tag)" class="bg-[#006ffa] text-white px-2 py-0.5 rounded cursor-pointer">&darr; Download All</button>` : ''; })()}
        </div>
      </div>
      <div id="posts-container" class="space-y-4"></div>
      <div id="infinite-sentinel" class="py-6 text-center text-sm text-slate-500"></div>
      <div id="manual-pagination" class="hidden py-4 flex justify-center gap-2"></div>
    `;
  }

  state.loading = true;
  const sentinel = document.getElementById('infinite-sentinel');
  if (sentinel) sentinel.textContent = 'Loading images...';

  try {
    const res = await apiFetch(`/api/posts?tags=${encodeURIComponent(state.tags)}&limit=${state.limit}&pid=${state.pid}`);
    const data = await res.json();
    if (!res.ok) throw new Error(data.error || 'Failed to load posts');

    const batch = data.posts || [];
    state.totalCount = data.count || 0;

    if (reset) {
      document.getElementById('posts-meta').innerHTML =
        `Showing <b>${state.limit}</b> posts/page • Total results: <b>${state.totalCount.toLocaleString()}</b>`;
    }

    const container = document.getElementById('posts-container');
    if (batch.length === 0 && state.posts.length === 0) {
      container.innerHTML = `<div class="p-8 text-center text-slate-500 border border-dashed rounded">No posts found.</div>`;
      state.hasMore = false;
    } else if (batch.length > 0) {
      state.posts.push(...batch);
      if (!reset || state.pid > 0) {
        const divider = document.createElement('div');
        divider.className = 'flex items-center gap-2 text-xs text-slate-400 pt-2';
        divider.innerHTML = `<div class="h-px bg-slate-200 flex-1"></div><span>Page ${state.pid + 1} (${batch.length} posts)</span><div class="h-px bg-slate-200 flex-1"></div>`;
        container.appendChild(divider);
      }

      const grid = document.createElement('div');
      grid.className = 'grid grid-cols-3 sm:grid-cols-4 md:grid-cols-5 lg:grid-cols-6 gap-2';
      grid.innerHTML = batch.map(p => {
        const thumb = proxyUrl(p.preview_url || p.sample_url || p.file_url);
        const isVideo = /\.(mp4|webm)$/i.test(p.file_url || '');
        cachePostItem(p);
        return `
          <div data-card-id="${p.id}" onclick="handleCardClick(${p.id})"
               class="group relative aspect-square bg-slate-100 border border-slate-200 rounded overflow-hidden cursor-pointer hover:border-[#006ffa]">
            <img src="${thumb}" loading="lazy" class="w-full h-full object-cover group-hover:scale-105 transition-transform" />
            ${isVideo ? '<span class="absolute top-1 left-1 bg-black/70 text-white text-[10px] px-1 rounded">VIDEO</span>' : ''}
            ${p.is_favorited ? '<span class="absolute top-1 right-1 text-red-500 drop-shadow text-xs">♥</span>' : ''}
          </div>
        `;
      }).join('');
      container.appendChild(grid);
      if (batch.length < state.limit) state.hasMore = false;
    } else {
      state.hasMore = false;
    }

    setupPaginationUI();
  } catch (err) {
    if (sentinel) sentinel.textContent = `Failed to load: ${err.message}`;
  } finally {
    state.loading = false;
  }
}

window.jumpToPage = function () {
  const val = Math.max(1, Number(document.getElementById('jump-page').value || 1));
  state.pid = val - 1;
  loadPosts(true);
};

function setupPaginationUI() {
  const sentinel = document.getElementById('infinite-sentinel');
  const manualPag = document.getElementById('manual-pagination');
  if (observer) observer.disconnect();

  if (state.infinite) {
    manualPag.classList.add('hidden');
    if (!state.hasMore) {
      sentinel.textContent = 'Reached the end of results.';
      return;
    }
    sentinel.textContent = 'Scroll down to load next page...';
    observer = new IntersectionObserver((entries) => {
      if (entries[0].isIntersecting && !state.loading && state.hasMore) {
        state.pid += 1;
        loadPosts(false);
      }
    }, { rootMargin: '300px' });
    observer.observe(sentinel);
  } else {
    sentinel.textContent = '';
    manualPag.classList.remove('hidden');
    manualPag.innerHTML = `
      <button ${state.pid <= 0 ? 'disabled' : ''} onclick="changePage(${state.pid - 1})"
        class="px-3 py-1 border rounded text-sm disabled:opacity-40 cursor-pointer hover:bg-slate-100">&laquo; Previous</button>
      <span class="px-3 py-1 text-sm font-semibold text-[#006ffa]">Page ${state.pid + 1}</span>
      <button ${!state.hasMore ? 'disabled' : ''} onclick="changePage(${state.pid + 1})"
        class="px-3 py-1 border rounded text-sm disabled:opacity-40 cursor-pointer hover:bg-slate-100">Next &raquo;</button>
    `;
  }
}

window.changePage = function (newPid) {
  state.pid = Math.max(0, newPid);
  loadPosts(true);
};

// ================= POST DETAIL VIEW =================
async function loadPostDetail(postId) {
  mainEl.innerHTML = `<div class="p-8 text-center text-slate-500">Loading illustration #${postId}...</div>`;
  try {
    const res = await apiFetch(`/api/posts/${postId}`);
    const data = await res.json();
    if (!res.ok) throw new Error(data.error || 'Post not found');

    const p = data.post;
    state.activePost = p;
    state.activeArtists = (data.artists || []).map(a => a.name);
    const isVideo = /\.(mp4|webm)$/i.test(p.file_url || '');
    const isGif = /\.gif$/i.test(p.file_url || '');

    const idx = state.posts.findIndex(item => Number(item.id) === Number(postId));
    const prevId = idx > 0 ? state.posts[idx - 1].id : null;
    const nextId = idx >= 0 && idx < state.posts.length - 1 ? state.posts[idx + 1].id : null;

    const origW = Number(p.width || 0);
    const origH = Number(p.height || 0);
    const fullSrc = proxyUrl(p.file_url);

    let activeSrc = fullSrc;
    let resLabel = `Original 100% (${origW}x${origH})`;
    let isCurrentlyOriginal = true;

    if (!isVideo && !isGif) {
      if (state.alwaysOriginal || state.resolution === '100') {
        activeSrc = fullSrc;
      } else if (state.resolution === 'sample') {
        activeSrc = proxyUrl(p.sample_url || p.file_url);
        const sameAsOrig = !p.sample_url || p.sample_url === p.file_url;
        isCurrentlyOriginal = sameAsOrig;
        resLabel = sameAsOrig
          ? `Original (${origW}x${origH})`
          : `Sample Mode • Original: ${origW}x${origH}`;
      } else {
        const pct = Number(state.resolution);
        activeSrc = proxyUrl(p.file_url, pct);
        const sw = Math.max(1, Math.round(origW * (pct / 100)));
        const sh = Math.max(1, Math.round(origH * (pct / 100)));
        resLabel = `Resolution ${pct}% (${sw}x${sh} of ${origW}x${origH})`;
        isCurrentlyOriginal = false;
      }
    }

    const followButtonsHtml = data.artists.length > 0
      ? data.artists.map(a => `
          <button data-tag="${esc(a.name)}" data-followed="${a.is_followed}"
            onclick="toggleFollow(this.dataset.tag, this)"
            class="${a.is_followed ? 'bg-[#006ffa] text-white' : 'text-[#006ffa] hover:underline'} px-2 py-0.5 rounded font-semibold cursor-pointer">
            ${a.is_followed ? `✓ Following ${esc(a.name)}` : `+ Follow ${esc(a.name)}`}
          </button>
        `).join(' ')
      : `<button onclick="manualFollowPrompt()" class="text-[#006ffa] hover:underline cursor-pointer">+ Follow Tag</button>`;

    mainEl.innerHTML = `
      <div class="grid grid-cols-1 lg:grid-cols-12 gap-4">
        <div class="lg:col-span-9 space-y-3">
          <div class="bg-[#e8f1ff] border border-[#bcd6ff] text-[#0058c7] px-3 py-2 text-xs sm:text-sm flex flex-wrap justify-between items-center gap-2 rounded">
            <div class="flex flex-wrap items-center gap-2">
              <span id="res-status-label" class="font-medium">${esc(resLabel)}</span>
              ${!isVideo && !isCurrentlyOriginal ? `
                <button id="btn-load-orig" data-full="${esc(fullSrc)}" onclick="loadOriginalNow(this.dataset.full)"
                  class="bg-[#006ffa] text-white px-2 py-0.5 rounded text-xs font-semibold hover:bg-[#0058c7] cursor-pointer">
                  Load 100% Original
                </button>
              ` : ''}
            </div>
            <button onclick="navigate('posts')" class="text-xs underline cursor-pointer">&larr; Back to list</button>
          </div>

          <div class="bg-slate-50 border border-slate-200 rounded flex justify-center p-1">
            ${isVideo
              ? `<video src="${fullSrc}" controls autoplay loop playsinline class="max-h-[82vh] w-auto rounded"></video>`
              : `<img id="detail-image" src="${activeSrc}" data-full="${esc(fullSrc)}" data-orig="${isCurrentlyOriginal}"
                      onclick="handleImageClick(this)"
                      class="max-h-[82vh] w-auto object-contain cursor-zoom-in rounded" />`
            }
          </div>

          <div class="bg-[#e8f1ff] border border-[#bcd6ff] px-3 py-2 flex justify-between text-sm text-[#006ffa] rounded">
            <button ${!prevId ? 'disabled' : ''} onclick="navigate('post', { postId: ${prevId} })"
              class="disabled:opacity-30 hover:underline cursor-pointer">Previous</button>
            <button ${!nextId ? 'disabled' : ''} onclick="navigate('post', { postId: ${nextId} })"
              class="disabled:opacity-30 hover:underline cursor-pointer">Next</button>
          </div>

          <div class="flex flex-wrap items-center gap-2 text-sm border-b border-slate-200 pb-3">
            <a href="https://gelbooru.com/index.php?page=post&s=view&id=${p.id}" target="_blank" class="text-[#006ffa] hover:underline">Open on Gelbooru</a>
            <span class="text-slate-300">|</span>
            <button id="btn-favorite" onclick="toggleFavorite()"
              class="${data.is_favorited ? 'bg-red-500 text-white px-2.5 py-0.5 rounded font-semibold' : 'text-[#006ffa] hover:underline'} cursor-pointer">
              ${data.is_favorited ? '♥ Favorited' : 'Favorite'}
            </button>
            <span class="text-slate-300">|</span>
            ${followButtonsHtml}
            <span class="text-slate-300">|</span>
            <button onclick="downloadCurrentPost()" class="text-[#006ffa] font-semibold hover:underline cursor-pointer">
              &darr; Download
            </button>
          </div>

          <div id="fav-organizer" class="${data.is_favorited ? '' : 'hidden'} bg-[#f4f8ff] border border-[#cfe2ff] rounded p-3 text-sm space-y-2">
            <div class="font-semibold text-[#0058c7]">Organize Local Favorite:</div>
            <div class="flex flex-wrap gap-2">
              <input id="fav-collection" type="text" placeholder="Collection name (e.g. Wallpaper)"
                value="${esc(data.favorite_info?.collection_name || 'Uncategorized')}"
                class="bg-white border border-slate-300 rounded px-2 py-1 text-sm" />
              <input id="fav-note" type="text" placeholder="Personal note (optional)"
                value="${esc(data.favorite_info?.note || '')}"
                class="flex-1 min-w-[200px] bg-white border border-slate-300 rounded px-2 py-1 text-sm" />
              <button onclick="saveFavoriteMeta()"
                class="bg-[#006ffa] text-white px-3 py-1 rounded font-semibold cursor-pointer">Save Info</button>
            </div>
          </div>

          <div class="text-sm space-y-1 pt-2">
            <h3 class="font-bold text-base">Statistics</h3>
            <div>Id: ${p.id}</div>
            <div>Posted: ${esc(p.created_at)}</div>
            <div>Size: ${origW}x${origH}</div>
            <div>Rating: ${esc(p.rating)}</div>
            <div>Score: ${p.score}</div>
            <div>Source: ${p.source ? `<a href="${esc(p.source)}" target="_blank" class="text-[#006ffa] hover:underline break-all">${esc(p.source)}</a>` : '-'}</div>
          </div>
        </div>

        <aside class="lg:col-span-3 space-y-2 border-t lg:border-t-0 lg:border-l border-slate-200 pt-3 lg:pt-0 lg:pl-4">
          <h3 class="font-bold text-sm text-slate-700">Tags</h3>
          <ul class="space-y-1 text-sm">
            ${data.tags.map(t => `
              <li class="flex items-center justify-between gap-1">
                <div class="truncate">
                  <button data-tag="${esc(t.name)}" onclick="navigate('posts', { tags: this.dataset.tag, pid: 0 })"
                    class="${tagColorClass(t.type)} hover:underline cursor-pointer text-left">
                    ${esc(t.name.replace(/_/g, ' '))}
                  </button>
                  <span class="text-slate-400 text-xs ml-1">${t.count || ''}</span>
                </div>
                ${t.type === 1 ? `
                  <button data-tag="${esc(t.name)}" onclick="toggleFollow(this.dataset.tag, this)" title="Follow Artist"
                    class="text-xs px-1.5 py-0.5 border border-[#006ffa] text-[#006ffa] rounded hover:bg-[#006ffa] hover:text-white cursor-pointer">+</button>
                ` : ''}
              </li>
            `).join('')}
          </ul>
        </aside>
      </div>
    `;
  } catch (err) {
    mainEl.innerHTML = `<div class="p-6 text-red-600">Error: ${esc(err.message)}</div>`;
  }
}

window.loadOriginalNow = function (fullSrc) {
  const img = document.getElementById('detail-image');
  if (!img) return;
  img.src = fullSrc;
  img.dataset.orig = 'true';
  img.classList.remove('max-h-[82vh]');
  img.classList.replace('cursor-zoom-in', 'cursor-zoom-out');
  const label = document.getElementById('res-status-label');
  if (label && state.activePost) {
    label.textContent = `Original 100% (${state.activePost.width}x${state.activePost.height})`;
  }
  document.getElementById('btn-load-orig')?.remove();
};

window.handleImageClick = function (img) {
  if (img.dataset.orig !== 'true') {
    loadOriginalNow(img.dataset.full);
  } else if (img.classList.contains('max-h-[82vh]')) {
    img.classList.remove('max-h-[82vh]');
    img.classList.replace('cursor-zoom-in', 'cursor-zoom-out');
  } else {
    img.classList.add('max-h-[82vh]');
    img.classList.replace('cursor-zoom-out', 'cursor-zoom-in');
  }
};

window.toggleFollow = async function (tagName, btn) {
  const isFollowed = btn.dataset.followed === 'true';
  if (isFollowed) {
    await apiFetch(`/api/following/${encodeURIComponent(tagName)}`, { method: 'DELETE' });
    btn.dataset.followed = 'false';
    btn.className = 'text-[#006ffa] hover:underline px-2 py-0.5 rounded font-semibold cursor-pointer';
    btn.textContent = `+ Follow ${tagName}`;
  } else {
    await apiFetch('/api/following', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ tag_name: tagName })
    });
    btn.dataset.followed = 'true';
    btn.className = 'bg-[#006ffa] text-white px-2 py-0.5 rounded font-semibold cursor-pointer';
    btn.textContent = `✓ Following ${tagName}`;
  }
  refreshNewBadge();
};

window.manualFollowPrompt = async function () {
  const tag = prompt('Enter Gelbooru artist tag (use underscores, e.g. wlop):');
  if (!tag) return;
  await apiFetch('/api/following', {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ tag_name: tag.trim() })
  });
  refreshNewBadge();
  if (state.view === 'following') loadFollowingView();
};

window.toggleFavorite = async function () {
  const post = state.activePost;
  if (!post) return;
  const btn = document.getElementById('btn-favorite');
  const org = document.getElementById('fav-organizer');
  const isFav = btn.textContent.includes('Favorited');
  if (isFav) {
    await apiFetch(`/api/favorites/${post.id}`, { method: 'DELETE' });
    btn.className = 'text-[#006ffa] hover:underline cursor-pointer';
    btn.textContent = 'Favorite';
    org.classList.add('hidden');
  } else {
    await apiFetch('/api/favorites', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ post })
    });
    btn.className = 'bg-red-500 text-white px-2.5 py-0.5 rounded font-semibold cursor-pointer';
    btn.textContent = '♥ Favorited';
    org.classList.remove('hidden');
  }
};

window.saveFavoriteMeta = async function () {
  const post = state.activePost;
  if (!post) return;
  const collection_name = document.getElementById('fav-collection').value;
  const note = document.getElementById('fav-note').value;
  await apiFetch('/api/favorites', {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ post, collection_name, note })
  });
  alert('Favorite info saved!');
};

// ================= FOLLOWING ARTISTS (PIXIV-STYLE) =================
async function loadFollowingView() {
  mainEl.innerHTML = `<div class="p-8 text-center text-slate-500">Loading Following list...</div>`;
  const data = await apiFetch('/api/following').then(r => r.json());
  refreshNewBadge();

  mainEl.innerHTML = `
    <div class="flex flex-wrap items-center justify-between gap-2 mb-4 pb-2 border-b border-slate-200">
      <div>
        <h1 class="text-xl font-bold text-[#006ffa]">Following Artists</h1>
        <p class="text-xs text-slate-500">Pixiv-style preview layout with Gelbooru accents</p>
      </div>
      <div class="flex gap-2">
        <button onclick="manualFollowPrompt()"
          class="border border-[#006ffa] text-[#006ffa] hover:bg-[#e8f1ff] px-3 py-1.5 rounded text-sm font-semibold cursor-pointer">
          + Add Artist
        </button>
        <button id="btn-check-updates" onclick="checkFollowingUpdates()"
          class="bg-[#006ffa] hover:bg-[#0058c7] text-white px-3 py-1.5 rounded text-sm font-semibold cursor-pointer">
          Check Updates
        </button>
      </div>
    </div>

    <div class="space-y-4">
      ${data.artists.length === 0 ? `
        <div class="p-8 text-center text-slate-500 border border-dashed rounded">
          No followed artists yet. Open an illustration and click <b>+ Follow</b>!
        </div>
      ` : data.artists.map(a => `
        <div class="bg-white border border-slate-200 rounded-lg overflow-hidden shadow-xs hover:border-[#006ffa] transition">
          <div class="grid grid-cols-3 sm:grid-cols-5 gap-0.5 bg-slate-100">
            ${[0, 1, 2, 3, 4].map(i => {
              const prev = a.previews[i];
              if (!prev) return `<div class="aspect-square bg-slate-100 hidden sm:block"></div>`;
              return `
                <div data-tag="${esc(a.tag_name)}" onclick="openArtistPost(this.dataset.tag, ${prev.id})"
                     class="aspect-square overflow-hidden cursor-pointer relative group ${i >= 3 ? 'hidden sm:block' : ''}">
                  <img src="${proxyUrl(prev.preview_url)}" loading="lazy"
                       class="w-full h-full object-cover group-hover:scale-105 transition-transform" />
                </div>
              `;
            }).join('')}
          </div>

          <div class="px-3 py-2.5 flex flex-wrap items-center justify-between gap-2 bg-white">
            <div class="flex flex-wrap items-center gap-2">
              <button data-tag="${esc(a.tag_name)}" onclick="openArtistGallery(this.dataset.tag)"
                class="text-base font-bold text-[#aa0000] hover:underline cursor-pointer">
                ${esc(a.tag_name.replace(/_/g, ' '))}
              </button>
              ${a.new_count > 0 ? `
                <span class="bg-[#006ffa] text-white text-xs font-semibold px-2 py-0.5 rounded-full">
                  ${a.new_count} new illustrations since last seen
                </span>
              ` : `
                <span class="text-xs text-slate-400">Up to date</span>
              `}
            </div>

            <div class="flex items-center gap-2">
              ${a.new_count > 0 ? `
                <button data-tag="${esc(a.tag_name)}" onclick="markArtistSeen(this.dataset.tag)"
                  class="text-xs text-[#006ffa] hover:underline cursor-pointer">Mark seen</button>
              ` : ''}
              <button data-tag="${esc(a.tag_name)}" onclick="downloadArtistAll(this.dataset.tag)"
               class="border border-[#006ffa] text-[#006ffa] hover:bg-[#e8f1ff] text-xs font-semibold px-2.5 py-1 rounded-full cursor-pointer">
               &darr; Download All
              </button>
              <button data-tag="${esc(a.tag_name)}" onclick="unfollowFromList(this.dataset.tag)"
                class="bg-[#006ffa] hover:bg-red-500 text-white text-xs font-semibold px-4 py-1.5 rounded-full cursor-pointer transition">
                Following
              </button>
            </div>
          </div>
        </div>
      `).join('')}
    </div>
  `;
}

window.openArtistGallery = async function (tagName) {
  await apiFetch(`/api/following/${encodeURIComponent(tagName)}/seen`, { method: 'POST' });
  refreshNewBadge();
  navigate('posts', { tags: tagName, pid: 0 });
};

window.openArtistPost = async function (tagName, postId) {
  await apiFetch(`/api/following/${encodeURIComponent(tagName)}/seen`, { method: 'POST' });
  refreshNewBadge();
  navigate('post', { postId });
};

window.markArtistSeen = async function (tagName) {
  await apiFetch(`/api/following/${encodeURIComponent(tagName)}/seen`, { method: 'POST' });
  loadFollowingView();
};

window.unfollowFromList = async function (tagName) {
  if (!confirm(`Unfollow ${tagName}?`)) return;
  await apiFetch(`/api/following/${encodeURIComponent(tagName)}`, { method: 'DELETE' });
  loadFollowingView();
};

window.checkFollowingUpdates = async function () {
  const btn = document.getElementById('btn-check-updates');
  btn.textContent = 'Checking...';
  btn.disabled = true;
  await apiFetch('/api/following/check-updates', { method: 'POST' });
  loadFollowingView();
};

// ================= FAVORITES (ORGANIZED LOCAL + ACCOUNT SYNC) =================
async function loadFavoritesView(filters = {}) {
  const tab = filters.tab || 'local';
  const q = filters.q || '';
  const artist = filters.artist || '';
  const collection = filters.collection || '';
  const sort = filters.sort || 'favorited_desc';

  const targetUserId = filters.targetUserId ?? state.accountUserId ?? '';
  const accPage = filters.accPage ?? 0;
  const beforeId = state.accCursors[accPage] || null;

  const tabsHtml = `
    <div class="flex flex-wrap items-center justify-between gap-2 mb-4 pb-3 border-b border-slate-200">
      <div class="flex items-center gap-2">
        <button onclick="loadFavoritesView({ tab: 'local' })"
          class="px-3 py-1.5 rounded text-sm font-semibold cursor-pointer ${tab === 'local' ? 'bg-[#006ffa] text-white' : 'bg-slate-100 text-slate-700 hover:bg-slate-200'}">
          Organized Local
        </button>
        <button data-uid="${esc(targetUserId)}" onclick="state.accCursors=[null]; loadFavoritesView({ tab: 'account', targetUserId: this.dataset.uid, accPage: 0 })"
          class="px-3 py-1.5 rounded text-sm font-semibold cursor-pointer ${tab === 'account' ? 'bg-[#006ffa] text-white' : 'bg-slate-100 text-slate-700 hover:bg-slate-200'}">
          Gelbooru Account (${targetUserId ? `#${esc(targetUserId)}` : 'Set ID'})
        </button>
      </div>

      <button id="btn-import-favs" data-uid="${esc(targetUserId)}" onclick="importAccountFavorites(this.dataset.uid)"
        class="bg-[#e8f1ff] hover:bg-[#d5e6ff] text-[#0058c7] border border-[#bcd6ff] px-3 py-1.5 rounded text-xs font-semibold cursor-pointer">
        &darr; Import All Account Favorites to Local
      </button>
    </div>
  `;

  if (tab === 'account') {
    mainEl.innerHTML = `${tabsHtml}<div class="p-8 text-center text-slate-500">Loading favorites from Gelbooru account...</div>`;
    const qUrl = `/api/account/favorites?target_user_id=${encodeURIComponent(targetUserId)}&limit=${state.limit}${beforeId ? `&before_id=${beforeId}` : ''}`;
    const data = await apiFetch(qUrl).then(r => r.json());

    if (data.error) {
      mainEl.innerHTML = `${tabsHtml}<div class="p-6 text-red-600 border border-red-200 bg-red-50 rounded">${esc(data.error)}</div>`;
      return;
    }

    const posts = data.posts || [];
    state.posts = posts;
    const minId = posts.length > 0 ? Math.min(...posts.map(p => Number(p.id))) : null;
    if (minId) state.accCursors[accPage + 1] = minId;

    mainEl.innerHTML = `
      ${tabsHtml}
      <div class="flex flex-wrap items-center justify-between gap-2 mb-3 text-sm">
        <div class="flex items-center gap-2">
          <span class="text-slate-600">Account User ID:</span>
          <input id="acc-user-id-input" type="text" value="${esc(targetUserId)}" placeholder="e.g. 1158175"
            class="border border-slate-300 rounded px-2 py-1 w-32 text-sm" />
          <button onclick="switchAccountFavoritesId()" class="bg-[#006ffa] text-white px-3 py-1 rounded text-xs font-semibold cursor-pointer">
            Load Account
          </button>
        </div>
        <div class="text-xs text-slate-500">
          Page ${accPage + 1} • Total account favorites: <b>${(data.count || posts.length).toLocaleString()}</b>
        </div>
      </div>

      ${posts.length === 0 ? `
        <div class="p-8 text-center text-slate-500 border border-dashed rounded">No favorites found on this page.</div>
      ` : `
        <div class="grid grid-cols-3 sm:grid-cols-4 md:grid-cols-5 lg:grid-cols-6 gap-2">
          ${posts.map(p => `
            <div onclick="navigate('post', { postId: ${p.id} })"
                 class="aspect-square bg-slate-100 border border-slate-200 rounded overflow-hidden cursor-pointer relative hover:border-[#006ffa]">
              <img src="${proxyUrl(p.preview_url || p.sample_url || p.file_url)}" loading="lazy" class="w-full h-full object-cover" />
              ${p.is_favorited ? '<span title="Saved Locally" class="absolute top-1 right-1 bg-white/85 text-red-500 rounded-full px-1 text-[10px] font-bold">♥ Local</span>' : ''}
            </div>
          `).join('')}
        </div>
        <div class="py-4 flex justify-center gap-2">
          <button ${accPage <= 0 ? 'disabled' : ''} data-uid="${esc(targetUserId)}"
            onclick="loadFavoritesView({ tab: 'account', targetUserId: this.dataset.uid, accPage: ${accPage - 1} })"
            class="px-3 py-1 border rounded text-sm disabled:opacity-40 cursor-pointer hover:bg-slate-100">&laquo; Previous</button>
          <span class="px-3 py-1 text-sm font-semibold text-[#006ffa]">Page ${accPage + 1}</span>
          <button ${posts.length < state.limit ? 'disabled' : ''} data-uid="${esc(targetUserId)}"
            onclick="loadFavoritesView({ tab: 'account', targetUserId: this.dataset.uid, accPage: ${accPage + 1} })"
            class="px-3 py-1 border rounded text-sm disabled:opacity-40 cursor-pointer hover:bg-slate-100">Next &raquo;</button>
        </div>
      `}
    `;
    return;
  }

  const params = new URLSearchParams({ q, artist, collection, sort });
  const data = await apiFetch(`/api/favorites?${params}`).then(r => r.json());

  mainEl.innerHTML = `
    ${tabsHtml}
    <div class="mb-4 pb-3 border-b border-slate-200 space-y-3">
      <div class="flex flex-wrap items-center justify-between gap-2">
        <h1 class="text-lg font-bold text-[#006ffa]">Organized Local Favorites (${data.favorites.length})</h1>
      </div>

      <div class="flex flex-wrap gap-2 text-sm">
        <input id="fav-search" type="text" value="${esc(q)}" placeholder="Search tags, artist, character, note..."
          class="flex-1 min-w-[200px] border border-slate-300 rounded px-2.5 py-1.5" />

        <select id="fav-artist-filter" class="border border-slate-300 rounded px-2 py-1.5">
          <option value="">All Artists</option>
          ${data.facets.artists.map(([name, cnt]) => `
            <option value="${esc(name)}" ${artist === name ? 'selected' : ''}>${esc(name)} (${cnt})</option>
          `).join('')}
        </select>

        <select id="fav-col-filter" class="border border-slate-300 rounded px-2 py-1.5">
          <option value="">All Collections</option>
          ${data.facets.collections.map(([name, cnt]) => `
            <option value="${esc(name)}" ${collection === name ? 'selected' : ''}>${esc(name)} (${cnt})</option>
          `).join('')}
        </select>

        <select id="fav-sort" class="border border-slate-300 rounded px-2 py-1.5">
          <option value="favorited_desc" ${sort === 'favorited_desc' ? 'selected' : ''}>Sort: Recently Favorited</option>
          <option value="favorited_asc" ${sort === 'favorited_asc' ? 'selected' : ''}>Sort: Oldest Favorited</option>
          <option value="posted_desc" ${sort === 'posted_desc' ? 'selected' : ''}>Sort: Latest on Gelbooru</option>
          <option value="artist_asc" ${sort === 'artist_asc' ? 'selected' : ''}>Group by Artist (A-Z)</option>
        </select>

        <button onclick="applyFavFilters()" class="bg-[#006ffa] text-white px-3 py-1.5 rounded font-semibold cursor-pointer">Filter</button>
      </div>
    </div>

    ${data.favorites.length === 0 ? `
      <div class="p-8 text-center text-slate-500 border border-dashed rounded">
        No local favorites found. Open <b>Gelbooru Account</b> or click <b>&darr; Import All Account Favorites to Local</b>!
      </div>
    ` : `
      <div class="grid grid-cols-2 sm:grid-cols-4 md:grid-cols-5 lg:grid-cols-6 gap-2.5">
        ${data.favorites.map(f => `
          <div class="border border-slate-200 rounded overflow-hidden bg-white hover:border-[#006ffa] flex flex-col">
            <div onclick="navigate('post', { postId: ${f.post_id} })" class="aspect-square bg-slate-100 cursor-pointer overflow-hidden">
              <img src="${proxyUrl(f.preview_url || f.sample_url)}" loading="lazy" class="w-full h-full object-cover" />
            </div>
            <div class="p-1.5 text-xs space-y-0.5">
              <div class="font-semibold text-[#aa0000] truncate">${esc(f.artist_tags || 'unknown_artist')}</div>
              <div class="text-slate-500 truncate">${esc(f.collection_name)}</div>
              ${f.note ? `<div class="text-slate-400 italic truncate">"${esc(f.note)}"</div>` : ''}
            </div>
          </div>
        `).join('')}
      </div>
    `}
  `;
}

window.switchAccountFavoritesId = function () {
  const val = document.getElementById('acc-user-id-input')?.value.trim();
  state.accCursors = [null];
  loadFavoritesView({ tab: 'account', targetUserId: val, accPage: 0 });
};

window.importAccountFavorites = async function (defaultId) {
  const inputId = document.getElementById('acc-user-id-input')?.value.trim() || defaultId;
  const targetId = inputId || prompt('Enter your Gelbooru User ID:');
  if (!targetId) return;

  const btn = document.getElementById('btn-import-favs');
  if (btn) {
    btn.disabled = true;
    btn.textContent = 'Importing... please wait';
  }

  try {
    const res = await apiFetch('/api/account/import-favorites', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ target_user_id: targetId })
    });
    const data = await res.json();
    if (!res.ok) throw new Error(data.error || 'Import failed');
    alert(`Import complete!\n• New favorites saved: ${data.imported}\n• Already existed: ${data.skipped}`);
    loadFavoritesView({ tab: 'local' });
  } catch (err) {
    alert(`Import failed: ${err.message}`);
    if (btn) {
      btn.disabled = false;
      btn.textContent = '↓ Import All Account Favorites to Local';
    }
  }
};

window.applyFavFilters = function () {
  loadFavoritesView({
    tab: 'local',
    q: document.getElementById('fav-search').value,
    artist: document.getElementById('fav-artist-filter').value,
    collection: document.getElementById('fav-col-filter').value,
    sort: document.getElementById('fav-sort').value
  });
};

resolveApiBase().then(async () => {
  try { history.replaceState({ view: 'posts', opts: { tags: '', pid: 0 } }, ''); } catch {}
  await initSystemInfo();
  refreshNewBadge();
  loadPosts(true);
});

// ================= DOWNLOAD MANAGER & MULTI-SELECT =================
const dlState = { selectMode: false, selected: {}, lookup: {}, timer: null };

function cachePostItem(p) {
  const id = Number(p.id || p.post_id);
  const tagHint = (state.tags || '').split(/\s+/).find(t => t && !t.startsWith('rating:')) || '';
  dlState.lookup[id] = {
    id,
    file_url: p.file_url || '',
    sample_url: p.sample_url || '',
    artist: (p.artist_tags || '').split(/\s+/)[0] || tagHint
  };
}

window.toggleSelectMode = function () {
  dlState.selectMode = !dlState.selectMode;
  if (!dlState.selectMode) dlState.selected = {};
  const btn = document.getElementById('btn-toggle-select');
  if (btn) {
    btn.textContent = dlState.selectMode ? 'Cancel Select' : 'Select';
    btn.className = dlState.selectMode
      ? 'bg-red-500 text-white px-2 py-0.5 rounded cursor-pointer'
      : 'border border-[#006ffa] text-[#006ffa] px-2 py-0.5 rounded cursor-pointer';
  }
  syncSelectionVisuals();
};

window.handleCardClick = function (id) {
  if (!dlState.selectMode) return navigate('post', { postId: id });
  if (dlState.selected[id]) delete dlState.selected[id];
  else if (dlState.lookup[id]) dlState.selected[id] = dlState.lookup[id];
  syncSelectionVisuals();
};

function selectAllVisible() {
  Object.values(dlState.lookup).forEach(item => { dlState.selected[item.id] = item; });
  syncSelectionVisuals();
}

function syncSelectionVisuals() {
  document.querySelectorAll('[data-card-id]').forEach(el => {
    const id = Number(el.dataset.cardId);
    const chosen = Boolean(dlState.selected[id]);
    el.classList.toggle('ring-2', chosen);
    el.classList.toggle('ring-[#006ffa]', chosen);
    el.querySelector('.sel-badge')?.remove();
    if (chosen) {
      const b = document.createElement('span');
      b.className = 'sel-badge absolute bottom-1 right-1 bg-[#006ffa] text-white text-xs font-bold w-5 h-5 rounded-full flex items-center justify-center shadow';
      b.textContent = '✓';
      el.appendChild(b);
    }
  });
  let bar = document.getElementById('select-action-bar');
  const count = Object.keys(dlState.selected).length;
  if (!dlState.selectMode) { bar?.remove(); return; }
  if (!bar) {
    bar = document.createElement('div');
    bar.id = 'select-action-bar';
    bar.className = 'fixed bottom-3 left-1/2 -translate-x-1/2 z-50 bg-slate-900 text-white px-3 py-2 rounded-full shadow-lg flex items-center gap-2 text-xs';
    document.body.appendChild(bar);
  }
  bar.innerHTML = `
    <span class="font-semibold">${count} selected</span>
    <button onclick="selectAllVisible()" class="bg-white/20 px-2 py-1 rounded-full cursor-pointer">All</button>
    <button ${count === 0 ? 'disabled' : ''} onclick="downloadSelectedItems()" class="bg-[#006ffa] disabled:opacity-40 px-3 py-1 rounded-full font-semibold cursor-pointer">&darr; Download</button>
    <button onclick="toggleSelectMode()" class="text-slate-300 px-1.5 cursor-pointer">&times;</button>
  `;
}

window.downloadCurrentPost = async function () {
  const p = state.activePost;
  if (!p) return;
  const item = {
    id: Number(p.id),
    file_url: p.file_url || '',
    sample_url: p.sample_url || '',
    artist: (state.activeArtists && state.activeArtists[0]) || ''
  };
  await startDownloadReq('/api/download/items', { items: [item], label: `Post #${p.id}` });
};

window.downloadSelectedItems = async function () {
  const items = Object.values(dlState.selected);
  if (items.length === 0) return;
  await startDownloadReq('/api/download/items', { items, label: `Selected (${items.length})` });
  if (dlState.selectMode) toggleSelectMode();
};

window.downloadArtistAll = async function (tagName) {
  if (!tagName) return;
  if (!confirm(`Download all illustrations for "${tagName}" (original quality, 4x parallel)?`)) return;
  await startDownloadReq('/api/download/artist', { tag_name: tagName });
};

async function startDownloadReq(path, body) {
  try {
    const res = await apiFetch(path, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify(body)
    });
    const data = await res.json();
    if (!res.ok) throw new Error(data.error || 'Failed to start download');
    startDownloadPolling();
  } catch (err) {
    alert(err.message);
  }
}

function startDownloadPolling() {
  if (dlState.timer) clearInterval(dlState.timer);
  const tick = async () => {
    try {
      const s = await apiFetch('/api/download/status').then(r => r.json());
      renderDownloadPill(s);
      if (!s.active) { clearInterval(dlState.timer); dlState.timer = null; }
    } catch {}
  };
  tick();
  dlState.timer = setInterval(tick, 600);
}

function renderDownloadPill(s) {
  let pill = document.getElementById('download-progress-pill');
  if (!s.active && !s.done) { pill?.remove(); return; }
  if (!pill) {
    pill = document.createElement('div');
    pill.id = 'download-progress-pill';
    pill.className = 'fixed bottom-16 right-3 left-3 sm:left-auto sm:w-80 z-50 bg-white border border-[#bcd6ff] shadow-xl rounded-lg p-3 text-xs space-y-1.5';
    document.body.appendChild(pill);
  }
  const doneCount = s.completed + s.skipped + s.failed;
  const pct = s.total > 0 ? Math.min(100, Math.round((doneCount / s.total) * 100)) : 0;
  pill.innerHTML = `
    <div class="flex items-center justify-between gap-2">
      <span class="font-bold text-[#0058c7] truncate">${esc(s.label || 'Downloading...')}</span>
      ${s.active
        ? `<button onclick="apiFetch('/api/download/cancel',{method:'POST'})" class="text-red-500 font-semibold cursor-pointer">Cancel</button>`
        : `<button onclick="apiFetch('/api/download/dismiss',{method:'POST'}).then(()=>document.getElementById('download-progress-pill')?.remove())" class="text-slate-400 font-bold text-sm cursor-pointer">&times;</button>`
      }
    </div>
    <div class="w-full h-2 bg-slate-200 rounded-full overflow-hidden">
      <div class="h-full bg-[#006ffa] transition-all" style="width:${pct}%"></div>
    </div>
    <div class="text-slate-600 flex justify-between">
      <span>Saved: <b>${s.completed}</b> • Skip: ${s.skipped} • Fail: ${s.failed}</span>
      <span>${s.total > 0 ? `${doneCount}/${s.total}` : '...'}</span>
    </div>
    ${s.last_error ? `<div class="text-red-500 truncate">${esc(s.last_error)}</div>` : ''}
  `;
}
